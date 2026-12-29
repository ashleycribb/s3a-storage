//! Acceptance tests for 048: block daemon and in-place compaction of sealed archives.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use s3a_core::{TileType, SEALED_ENDCAP_SIZE};
use s3a_engine::compactor_daemon::BackgroundCompactor;
use s3a_engine::ring_buffer::{BackpressurePolicy, L0RingBuffer};
use s3a_engine::{
    seal_archive_v1, seal_archive_v2, verify_sealed_archive, Compactor, MmapReader, QuerySieve,
    S3ACrudEngine, SealOptionsV2, TelemetryRecord, TileWriter, DEFAULT_SEAL_K, DEFAULT_SEAL_M,
};
use sha2::{Digest, Sha256};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("{}_{}_{}_{}", prefix, std::process::id(), ts, id));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn sha256_file(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).expect("read file for sha256");
    Sha256::digest(&bytes).to_vec()
}

fn write_telemetry_archive(path: &Path, sensor_id: u32, count: usize, manifest_slots: bool) {
    let mut writer = if manifest_slots {
        TileWriter::create_with_manifest_slots(path).expect("create_with_manifest_slots")
    } else {
        TileWriter::create(path).expect("create")
    };
    let recs: Vec<TelemetryRecord> = (0..count)
        .map(|i| TelemetryRecord {
            timestamp: 1_700_000_000 + i as u64,
            sensor_id,
            metric_id: 1,
            value: 10.0 + i as f64,
            flags: 0,
        })
        .collect();
    let ts: Vec<u64> = recs.iter().map(|r| r.timestamp).collect();
    writer
        .write_hyper_tile(TileType::TELEMETRY, &recs, Some(&ts), None)
        .expect("write_hyper_tile");
}

fn seal_v2_options() -> SealOptionsV2 {
    SealOptionsV2 {
        enable_parity: true,
        k: DEFAULT_SEAL_K,
        m: DEFAULT_SEAL_M,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: false,
        embed_spec: false,
        title: Some("Acceptance 048".to_string()),
        creator: Some("s3a-engine-test".to_string()),
        record_roots: false,
        about: false,
    }
}

fn assert_compaction_refused(err: &io::Error, expected_path: &Path) {
    assert_eq!(
        err.kind(),
        io::ErrorKind::PermissionDenied,
        "expected PermissionDenied, got {:?}: {}",
        err.kind(),
        err
    );
    let msg = err.to_string();
    assert!(
        msg.starts_with("Compaction refused:"),
        "expected message starting with 'Compaction refused:', got: {}",
        msg
    );
    assert!(
        msg.contains(&expected_path.display().to_string()),
        "error message '{}' must mention path '{}'",
        msg,
        expected_path.display()
    );
    let inner = err
        .get_ref()
        .expect("io::Error must wrap typed SealedArchiveCompactionRefused");
    assert!(
        format!("{:?}", inner).contains("SealedArchiveCompactionRefused"),
        "wrapped error must be SealedArchiveCompactionRefused, got {:?}",
        inner
    );
}

#[test]
fn daemon_never_replaces_sealed_v1_v2_and_na19() {
    let guard = TempDirGuard::new("acc048_daemon");

    // 1. Sealed v1 archive
    let v1_raw = guard.path.join("v1_raw.s3a");
    let v1_sealed = guard.path.join("v1_sealed.s3a");
    write_telemetry_archive(&v1_raw, 101, 4, false);
    seal_archive_v1(&v1_raw, &v1_sealed, DEFAULT_SEAL_K, DEFAULT_SEAL_M).unwrap();

    // 2. Sealed v2 archive
    let v2_raw = guard.path.join("v2_raw.s3a");
    let v2_sealed = guard.path.join("v2_sealed.s3a");
    write_telemetry_archive(&v2_raw, 102, 5, false);
    seal_archive_v2(&v2_raw, &v2_sealed, &seal_v2_options()).unwrap();

    // 3. NA-19 manifest-slot sealed archive (also strip endcap on a variant? No, keep both or strip endcap on na19_slot_only)
    let na19_raw = guard.path.join("na19_raw.s3a");
    let na19_sealed = guard.path.join("na19_sealed.s3a");
    write_telemetry_archive(&na19_raw, 103, 6, true);
    seal_archive_v2(&na19_raw, &na19_sealed, &seal_v2_options()).unwrap();
    // Strip the v2 endcap so ONLY the NA-19 MANIFEST_FLAG_SEALED slot marks it sealed.
    let na19_bytes = std::fs::read(&na19_sealed).unwrap();
    let na19_slot_only = guard.path.join("na19_slot_only.s3a");
    std::fs::write(
        &na19_slot_only,
        &na19_bytes[..na19_bytes.len() - SEALED_ENDCAP_SIZE],
    )
    .unwrap();

    // 4. Damaged-end-cap archive (valid magic, corrupted CRC32 in last 4 bytes)
    let damaged_cap = guard.path.join("damaged_cap.s3a");
    let mut dmg_bytes = std::fs::read(&v2_sealed).unwrap();
    let len = dmg_bytes.len();
    dmg_bytes[len - 1] ^= 0xFF;
    std::fs::write(&damaged_cap, &dmg_bytes).unwrap();

    for sealed_path in [&v1_sealed, &v2_sealed, &na19_sealed, &na19_slot_only, &damaged_cap] {
        let before_hash = sha256_file(sealed_path);
        let rb = Arc::new(L0RingBuffer::new(64, BackpressurePolicy::Error));
        let mut daemon = BackgroundCompactor::new(
            sealed_path,
            rb,
            100,
            Duration::from_secs(60),
            Some(Duration::from_millis(20)),
        );
        daemon.start().unwrap();
        thread::sleep(Duration::from_millis(120));
        daemon.stop();

        assert_eq!(
            daemon.stats().compaction_runs,
            0,
            "daemon must not compact sealed archive {}",
            sealed_path.display()
        );
        assert_eq!(
            sha256_file(sealed_path),
            before_hash,
            "sealed archive {} bytes changed",
            sealed_path.display()
        );
    }

    // 5. Two distinct unsealed archives DO compact and retain their own distinct records.
    let unsealed_a = guard.path.join("unsealed_a.s3a");
    let unsealed_b = guard.path.join("unsealed_b.s3a");
    write_telemetry_archive(&unsealed_a, 201, 3, false);
    write_telemetry_archive(&unsealed_b, 202, 7, false);

    for (path, expected_sensor, expected_count) in [(&unsealed_a, 201u32, 3usize), (&unsealed_b, 202u32, 7usize)] {
        let rb = Arc::new(L0RingBuffer::new(64, BackpressurePolicy::Error));
        let mut daemon = BackgroundCompactor::new(
            path,
            rb,
            100,
            Duration::from_secs(60),
            Some(Duration::from_millis(20)),
        );
        daemon.start().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && daemon.stats().compaction_runs == 0 {
            thread::sleep(Duration::from_millis(20));
        }
        daemon.stop();
        assert!(
            daemon.stats().compaction_runs >= 1,
            "unsealed archive {} should have compacted",
            path.display()
        );
        let reader = MmapReader::open(path).unwrap();
        let sieve = QuerySieve::new(&reader);
        let recs = sieve.query_telemetry(0, u64::MAX, Some(expected_sensor), None);
        assert_eq!(recs.len(), expected_count);
    }
}

#[test]
fn purge_and_compact_refuses_sealed() {
    let guard = TempDirGuard::new("acc048_purge");

    let v1_raw = guard.path.join("v1_raw.s3a");
    let v1_sealed = guard.path.join("v1_sealed.s3a");
    write_telemetry_archive(&v1_raw, 301, 4, false);
    seal_archive_v1(&v1_raw, &v1_sealed, DEFAULT_SEAL_K, DEFAULT_SEAL_M).unwrap();

    let v2_raw = guard.path.join("v2_raw.s3a");
    let v2_sealed = guard.path.join("v2_sealed.s3a");
    write_telemetry_archive(&v2_raw, 302, 5, false);
    seal_archive_v2(&v2_raw, &v2_sealed, &seal_v2_options()).unwrap();

    for sealed_path in [&v1_sealed, &v2_sealed] {
        let before_hash = sha256_file(sealed_path);
        let engine = S3ACrudEngine::open_or_create(sealed_path).unwrap();
        let err = engine
            .purge_and_compact_with_columnar_opt_in(&[])
            .expect_err("purge_and_compact must refuse sealed archive");
        drop(engine);

        assert_compaction_refused(&err, sealed_path);
        assert_eq!(sha256_file(sealed_path), before_hash);
        assert!(verify_sealed_archive(sealed_path, None).unwrap().is_sealed);
    }

    for entry in std::fs::read_dir(&guard.path).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        assert!(
            !name.contains(".compact."),
            "leftover compact temp file: {}",
            name
        );
    }
}

#[test]
fn sealed_output_destination_refused_without_deletion() {
    let guard = TempDirGuard::new("acc048_out");

    let unsealed_in = guard.path.join("unsealed_in.s3a");
    write_telemetry_archive(&unsealed_in, 401, 3, false);

    let sealed_raw = guard.path.join("sealed_raw.s3a");
    let sealed_out = guard.path.join("sealed_out.s3a");
    write_telemetry_archive(&sealed_raw, 402, 4, false);
    seal_archive_v2(&sealed_raw, &sealed_out, &seal_v2_options()).unwrap();
    let sealed_hash = sha256_file(&sealed_out);

    // Case A: separate unsealed input -> existing sealed output
    let err1 = Compactor::compact(&[&unsealed_in], &sealed_out)
        .expect_err("Compactor::compact onto existing sealed output must refuse");
    assert_compaction_refused(&err1, &sealed_out);
    assert!(sealed_out.exists(), "pre-existing sealed output was deleted");
    assert_eq!(sha256_file(&sealed_out), sealed_hash);

    // Case B: same sealed file as both input and output
    let err2 = Compactor::compact(&[&sealed_out], &sealed_out)
        .expect_err("Compactor::compact with sealed input == output must refuse");
    assert_compaction_refused(&err2, &sealed_out);
    assert!(sealed_out.exists(), "sealed file was deleted");
    assert_eq!(sha256_file(&sealed_out), sealed_hash);
}

#[test]
fn manual_compact_sealed_to_separate_output_still_works() {
    let guard = TempDirGuard::new("acc048_manual");

    let raw_a = guard.path.join("raw_a.s3a");
    let sealed_a = guard.path.join("sealed_a.s3a");
    let out_a = guard.path.join("out_a.s3a");
    write_telemetry_archive(&raw_a, 501, 3, false);
    seal_archive_v2(&raw_a, &sealed_a, &seal_v2_options()).unwrap();
    let hash_a = sha256_file(&sealed_a);

    let raw_b = guard.path.join("raw_b.s3a");
    let sealed_b = guard.path.join("sealed_b.s3a");
    let out_b = guard.path.join("out_b.s3a");
    write_telemetry_archive(&raw_b, 502, 5, false);
    seal_archive_v2(&raw_b, &sealed_b, &seal_v2_options()).unwrap();
    let hash_b = sha256_file(&sealed_b);

    Compactor::compact(&[&sealed_a], &out_a).expect("compact sealed_a to separate out_a");
    Compactor::compact(&[&sealed_b], &out_b).expect("compact sealed_b to separate out_b");

    assert_eq!(sha256_file(&sealed_a), hash_a);
    assert_eq!(sha256_file(&sealed_b), hash_b);

    let reader_a = MmapReader::open(&out_a).unwrap();
    let sieve_a = QuerySieve::new(&reader_a);
    assert_eq!(sieve_a.query_telemetry(0, u64::MAX, Some(501), None).len(), 3);
    assert_eq!(sieve_a.query_telemetry(0, u64::MAX, Some(502), None).len(), 0);

    let reader_b = MmapReader::open(&out_b).unwrap();
    let sieve_b = QuerySieve::new(&reader_b);
    assert_eq!(sieve_b.query_telemetry(0, u64::MAX, Some(502), None).len(), 5);
    assert_eq!(sieve_b.query_telemetry(0, u64::MAX, Some(501), None).len(), 0);
}

#[test]
fn replacement_rechecks_seal() {
    let guard = TempDirGuard::new("acc048_recheck");
    let target = guard.path.join("race_target.s3a");

    // Write enough tiles so compaction takes long enough for the watcher to seal before atomic_replace.
    let mut writer = TileWriter::create(&target).unwrap();
    for tile_i in 0..120u64 {
        let recs: Vec<TelemetryRecord> = (0..10)
            .map(|j| TelemetryRecord {
                timestamp: 1_700_000_000 + tile_i * 10 + j,
                sensor_id: 601,
                metric_id: 1,
                value: j as f64,
                flags: 0,
            })
            .collect();
        let ts: Vec<u64> = recs.iter().map(|r| r.timestamp).collect();
        writer
            .write_hyper_tile(TileType::TELEMETRY, &recs, Some(&ts), None)
            .unwrap();
    }
    drop(writer);

    let dir_clone = guard.path.clone();
    let target_clone = target.clone();
    let watcher = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(entries) = std::fs::read_dir(&dir_clone) {
                let has_tmp = entries
                    .flatten()
                    .any(|e| e.file_name().to_string_lossy().contains(".compact."));
                if has_tmp {
                    let mut f = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&target_clone)
                        .unwrap();
                    s3a_engine::seal_archive_from_file(&mut f, DEFAULT_SEAL_K, DEFAULT_SEAL_M)
                        .unwrap();
                    return true;
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
        false
    });

    let engine = S3ACrudEngine::open_or_create(&target).unwrap();
    let res = engine.purge_and_compact_with_columnar_opt_in(&[]);
    drop(engine);

    let sealed_during_compact = watcher.join().unwrap();
    assert!(
        sealed_during_compact,
        "watcher did not observe compact temp file in time"
    );
    let err = res.expect_err("pre-atomic_replace recheck must refuse newly-sealed target");
    assert_compaction_refused(&err, &target);
    assert!(
        verify_sealed_archive(&target, None).unwrap().is_sealed,
        "newly sealed target must remain sealed"
    );
}
