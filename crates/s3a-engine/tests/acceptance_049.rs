//! Acceptance tests for 049: lock concurrent writers before changing files and reject stale generations.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::thread;

use fs2::FileExt;
use s3a_core::{HyperTileHeader, TelemetryRecord, TileType};
use s3a_engine::{
    unique_compact_temp_path, CommitConflict, ConcurrentTileWriter, MmapReader, QuerySieve,
    TileWriter,
};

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

fn telemetry_records(sensor_id: u32, base_ts: u64, count: usize) -> Vec<TelemetryRecord> {
    (0..count)
        .map(|i| TelemetryRecord {
            timestamp: base_ts + i as u64,
            sensor_id,
            metric_id: 1,
            value: 10.0 + i as f64,
            flags: 0,
        })
        .collect()
}

fn timestamps_of(recs: &[TelemetryRecord]) -> Vec<u64> {
    recs.iter().map(|r| r.timestamp).collect()
}

#[test]
fn second_create_preserves_locked_archive() {
    if let Ok(child_path) = std::env::var("S3A_049_CHILD_CREATE") {
        let err = match ConcurrentTileWriter::create(&child_path) {
            Ok(_) => panic!("child ConcurrentTileWriter::create unexpectedly succeeded"),
            Err(e) => e,
        };
        assert_eq!(
            err.kind(),
            io::ErrorKind::WouldBlock,
            "child expected WouldBlock, got {:?}: {}",
            err.kind(),
            err
        );
        return;
    }

    let guard = TempDirGuard::new("acc049_create");
    let path = guard.path.join("locked.s3a");

    let writer1 = ConcurrentTileWriter::create(&path).expect("first create");
    let recs = telemetry_records(101, 1_700_000_000, 5);
    writer1
        .write_hyper_tile(
            TileType::TELEMETRY,
            &recs,
            Some(&timestamps_of(&recs)),
            None,
        )
        .expect("write initial tile");
    let before_bytes = writer1.read_all_bytes().expect("read_all_bytes");

    // In-process competing create must return WouldBlock and leave bytes intact.
    let err = match ConcurrentTileWriter::create(&path) {
        Ok(_) => panic!("second in-process create must fail with WouldBlock"),
        Err(e) => e,
    };
    assert_eq!(
        err.kind(),
        io::ErrorKind::WouldBlock,
        "expected WouldBlock, got {:?}: {}",
        err.kind(),
        err
    );
    assert_eq!(
        writer1.read_all_bytes().expect("read_all_bytes after"),
        before_bytes,
        "locked archive bytes changed after in-process create"
    );

    // Child-process competing create must also return WouldBlock and leave bytes intact.
    let exe = std::env::current_exe().expect("current_exe");
    let out = Command::new(exe)
        .args(["--exact", "second_create_preserves_locked_archive"])
        .env("S3A_049_CHILD_CREATE", &path)
        .output()
        .expect("spawn child");
    assert!(
        out.status.success(),
        "child create check failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        writer1
            .read_all_bytes()
            .expect("read_all_bytes after child"),
        before_bytes,
        "locked archive bytes changed after child create"
    );

    drop(writer1);
    assert_eq!(
        std::fs::read(&path).expect("read disk after drop"),
        before_bytes,
        "on-disk archive changed"
    );
}

#[test]
fn open_append_locks_before_recovery() {
    if let Ok(child_path) = std::env::var("S3A_049_CHILD_HOLD_LOCK") {
        let ready_path = std::env::var("S3A_049_CHILD_READY").expect("ready path");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&child_path)
            .expect("child open");
        file.try_lock_exclusive().expect("child try_lock_exclusive");
        std::fs::write(&ready_path, b"LOCKED").expect("write ready sentinel");
        let mut buf = [0u8; 1];
        let _ = io::stdin().read(&mut buf);
        return;
    }

    let guard = TempDirGuard::new("acc049_open_append");
    let path = guard.path.join("tail.s3a");

    let writer = ConcurrentTileWriter::create(&path).expect("create");
    let recs = telemetry_records(201, 1_700_001_000, 4);
    writer
        .write_hyper_tile(
            TileType::TELEMETRY,
            &recs,
            Some(&timestamps_of(&recs)),
            None,
        )
        .expect("write");
    drop(writer);

    // Append a torn tail and create an orphan compaction temp file.
    {
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&[0xAA; 64]).unwrap();
        f.sync_all().unwrap();
    }
    let len_with_tail = std::fs::metadata(&path).unwrap().len();
    let orphan = unique_compact_temp_path(&path);
    std::fs::write(&orphan, b"orphan-temp").unwrap();

    let ready_path = guard.path.join("child_locked.flag");
    let exe = std::env::current_exe().expect("current_exe");
    let mut child = Command::new(exe)
        .args(["--exact", "open_append_locks_before_recovery"])
        .env("S3A_049_CHILD_HOLD_LOCK", &path)
        .env("S3A_049_CHILD_READY", &ready_path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn child");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !ready_path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "child did not lock file in time"
        );
        thread::sleep(std::time::Duration::from_millis(10));
    }

    let err = match ConcurrentTileWriter::open_append(&path) {
        Ok(_) => panic!("open_append on locked file must fail"),
        Err(e) => e,
    };
    assert_eq!(
        err.kind(),
        io::ErrorKind::WouldBlock,
        "expected WouldBlock, got {:?}: {}",
        err.kind(),
        err
    );
    assert!(
        orphan.exists(),
        "open_append removed orphan temp before acquiring lock"
    );

    drop(child.stdin.take());
    let status = child.wait().unwrap();
    assert!(status.success());

    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        len_with_tail,
        "open_append truncated torn tail before acquiring lock"
    );
}

#[test]
fn reopen_and_different_inputs() {
    let guard = TempDirGuard::new("acc049_reopen");
    let path_a = guard.path.join("a.s3a");
    let path_b = guard.path.join("b.s3a");

    for (p, sensor, count) in [(&path_a, 301u32, 3usize), (&path_b, 302u32, 5usize)] {
        let w1 = ConcurrentTileWriter::create(p).expect("create");
        let r1 = telemetry_records(sensor, 1_700_002_000, count);
        w1.write_hyper_tile(TileType::TELEMETRY, &r1, Some(&timestamps_of(&r1)), None)
            .expect("write 1");
        drop(w1);

        let w2 = ConcurrentTileWriter::open_append(p).expect("reopen");
        let r2 = telemetry_records(sensor, 1_700_003_000, count + 1);
        w2.write_hyper_tile(TileType::TELEMETRY, &r2, Some(&timestamps_of(&r2)), None)
            .expect("write 2");
        drop(w2);
    }

    let ra = MmapReader::open(&path_a).unwrap();
    let sa = QuerySieve::new(&ra);
    assert_eq!(sa.query_telemetry(0, u64::MAX, Some(301), None).len(), 7);
    assert_eq!(sa.query_telemetry(0, u64::MAX, Some(302), None).len(), 0);

    let rb = MmapReader::open(&path_b).unwrap();
    let sb = QuerySieve::new(&rb);
    assert_eq!(sb.query_telemetry(0, u64::MAX, Some(302), None).len(), 11);
    assert_eq!(sb.query_telemetry(0, u64::MAX, Some(301), None).len(), 0);
}

#[test]
fn parallel_clones_still_commit() {
    let guard = TempDirGuard::new("acc049_parallel");
    let path = guard.path.join("parallel.s3a");

    let writer = ConcurrentTileWriter::create(&path).expect("create");
    let threads = 4usize;
    let barrier = Arc::new(Barrier::new(threads));
    let mut handles = Vec::with_capacity(threads);

    for t in 0..threads {
        let w = writer.clone();
        let b = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            b.wait();
            let recs = telemetry_records(400 + t as u32, 1_700_004_000 + (t as u64) * 100, 3);
            w.write_hyper_tile(
                TileType::TELEMETRY,
                &recs,
                Some(&timestamps_of(&recs)),
                None,
            )
            .expect("parallel clone write")
        }));
    }

    let mut gens = Vec::new();
    for h in handles {
        gens.push(h.join().unwrap());
    }
    gens.sort_unstable();
    assert_eq!(writer.tile_count().unwrap(), threads as u32);
    assert_eq!(writer.generation().unwrap(), 1 + threads as u64);
    assert_eq!(gens, vec![1, 2, 3, 4]);
}

#[test]
fn stale_generation_commit_conflict() {
    let guard = TempDirGuard::new("acc049_cas");

    for (label, manifest_slots) in [("legacy", false), ("na19", true)] {
        let path = guard.path.join(format!("{}.s3a", label));
        if manifest_slots {
            TileWriter::create_with_manifest_slots(&path).unwrap();
        } else {
            TileWriter::create(&path).unwrap();
        }

        let writer = ConcurrentTileWriter::open_append(&path).unwrap();
        let recs = telemetry_records(501, 1_700_005_000, 2);

        // Matching generation still commits.
        writer
            .write_hyper_tile(
                TileType::TELEMETRY,
                &recs,
                Some(&timestamps_of(&recs)),
                None,
            )
            .expect("matching generation must commit");
        assert_eq!(writer.generation().unwrap(), 2);

        // Advance on-disk committed header generation to 3 without updating writer's expected generation (2).
        let actual_gen = writer.bump_on_disk_generation_for_test().unwrap();
        assert_eq!(actual_gen, 3);
        let before_bytes = writer.read_all_bytes().unwrap();

        // 1. write_hyper_tile
        let err1 = writer
            .write_hyper_tile(
                TileType::TELEMETRY,
                &recs,
                Some(&timestamps_of(&recs)),
                None,
            )
            .expect_err("stale write_hyper_tile must return CommitConflict");
        let c1 = err1
            .get_ref()
            .and_then(|e| e.downcast_ref::<CommitConflict>())
            .expect("downcast CommitConflict for write_hyper_tile");
        assert_eq!(
            *c1,
            CommitConflict {
                expected: 2,
                actual: 3
            }
        );
        assert_eq!(writer.read_all_bytes().unwrap(), before_bytes);

        // 2. write_raw_hyper_tile
        let mut raw_hdr = HyperTileHeader::new(99, TileType::TELEMETRY);
        raw_hdr.payload_bytes = 0;
        raw_hdr.data_crc32 = crc32c::crc32c(&[]);
        raw_hdr.header_crc32 = s3a_engine::compute_tile_header_crc32(&raw_hdr);
        let err2 = writer
            .write_raw_hyper_tile(&raw_hdr, &[])
            .expect_err("stale write_raw_hyper_tile must return CommitConflict");
        let c2 = err2
            .get_ref()
            .and_then(|e| e.downcast_ref::<CommitConflict>())
            .expect("downcast CommitConflict for write_raw_hyper_tile");
        assert_eq!(
            *c2,
            CommitConflict {
                expected: 2,
                actual: 3
            }
        );
        assert_eq!(writer.read_all_bytes().unwrap(), before_bytes);

        // 3. enable_addon
        let err3 = writer
            .enable_addon(s3a_core::ADDON_EDU)
            .expect_err("stale enable_addon must return CommitConflict");
        let c3 = err3
            .get_ref()
            .and_then(|e| e.downcast_ref::<CommitConflict>())
            .expect("downcast CommitConflict for enable_addon");
        assert_eq!(
            *c3,
            CommitConflict {
                expected: 2,
                actual: 3
            }
        );
        assert_eq!(writer.read_all_bytes().unwrap(), before_bytes);
    }
}
