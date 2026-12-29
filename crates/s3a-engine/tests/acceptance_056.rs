use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use s3a_core::{HyperTileHeader, TileType, HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE};
use s3a_engine::compactor_gates::fault_injection;
use s3a_engine::{seal_archive_v2, MmapReader, SealOptionsV2, TileWriter};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("s3a_056_{}_{}_{}", prefix, std::process::id(), id));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

static CRASH_TEST_LOCK: Mutex<()> = Mutex::new(());

struct CrashGuard {
    _lock: MutexGuard<'static, ()>,
}

impl CrashGuard {
    fn enable() -> Self {
        let lock = CRASH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        fault_injection::INJECT_CRASH_BEFORE_COMMIT.store(true, Ordering::SeqCst);
        Self { _lock: lock }
    }
}

impl Drop for CrashGuard {
    fn drop(&mut self) {
        fault_injection::INJECT_CRASH_BEFORE_COMMIT.store(false, Ordering::SeqCst);
    }
}

fn make_raw_tile(tile_type: u32, payload: &[u8]) -> HyperTileHeader {
    let mut h = HyperTileHeader::new(0, tile_type);
    h.record_count = 1;
    h.payload_bytes = payload.len() as u32;
    h.data_crc32 = crc32c::crc32c(payload);
    h
}

fn pattern_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i.wrapping_mul(29) % 251) as u8))
        .collect()
}

#[test]
fn batch_commits_all_tiles_in_single_generation_legacy_and_packed() {
    let _serial = CRASH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    const UNKNOWN_A: u32 = 62_001;
    const UNKNOWN_B: u32 = 62_002;
    const UNKNOWN_C: u32 = 62_003;

    let dir = TempDir::new("batch_ok");

    // 1. Legacy archive
    let legacy_path = dir.file("legacy.s3a");
    let p1 = pattern_bytes(64, 0x10);
    let p2 = pattern_bytes(96, 0x20);
    let p3 = pattern_bytes(128, 0x30);
    {
        let mut w = TileWriter::create(&legacy_path).unwrap();
        let gen_before = w.generation();
        let count_before = w.tile_count();

        let h1 = make_raw_tile(UNKNOWN_A, &p1);
        let h2 = make_raw_tile(UNKNOWN_B, &p2);
        let h3 = make_raw_tile(UNKNOWN_C, &p3);
        let ids = w
            .write_raw_hyper_tile_batch(&[(&h1, &p1), (&h2, &p2), (&h3, &p3)])
            .unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(w.generation(), gen_before + 1);
        assert_eq!(w.tile_count(), count_before + 3);
    }

    let r_leg = MmapReader::open(&legacy_path).unwrap();
    r_leg.verify_checksums().unwrap();
    assert_eq!(r_leg.tile_count(), 3);
    let (lh0, lp0_ref) = r_leg.get_tile(0).unwrap();
    let (lh1, lp1_ref) = r_leg.get_tile(1).unwrap();
    let (lh2, lp2_ref) = r_leg.get_tile(2).unwrap();
    let lp0 = lp0_ref.to_vec();
    let lp1 = lp1_ref.to_vec();
    let lp2 = lp2_ref.to_vec();
    assert_eq!(lp0.as_slice(), p1.as_slice());
    assert_eq!(lp1.as_slice(), p2.as_slice());
    assert_eq!(lp2.as_slice(), p3.as_slice());
    assert_eq!(lh0.tile_index, 0);
    assert_eq!(lh1.tile_index, 1);
    assert_eq!(lh2.tile_index, 2);
    assert!(lh0.sequence_number < lh1.sequence_number);
    assert!(lh1.sequence_number < lh2.sequence_number);
    drop(r_leg);

    // 2. Packed + manifest-slots archive with different inputs
    let packed_path = dir.file("packed_manifest.s3a");
    let q0 = pattern_bytes(32, 0x41);
    let q1 = pattern_bytes(64, 0x52);
    let q2 = pattern_bytes(112, 0x63);
    let q3 = pattern_bytes(160, 0x74);
    {
        let mut w = TileWriter::create_with_manifest_slots(&packed_path).unwrap();
        let h0 = make_raw_tile(UNKNOWN_A, &q0);
        w.write_packed_hyper_tile(&h0, &q0).unwrap();

        let gen_before = w.generation();
        let count_before = w.tile_count();

        let h1 = make_raw_tile(UNKNOWN_A, &q1);
        let h2 = make_raw_tile(UNKNOWN_B, &q2);
        let h3 = make_raw_tile(UNKNOWN_C, &q3);
        let ids = w
            .write_raw_hyper_tile_batch(&[(&h1, &q1), (&h2, &q2), (&h3, &q3)])
            .unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(w.generation(), gen_before + 1);
        assert_eq!(w.tile_count(), count_before + 3);
    }

    let r_pack = MmapReader::open(&packed_path).unwrap();
    r_pack.verify_checksums().unwrap();
    assert_eq!(r_pack.tile_count(), 4);
    let (_, pp0) = r_pack.get_tile(0).unwrap();
    let (ph1, pp1) = r_pack.get_tile(1).unwrap();
    let (ph2, pp2) = r_pack.get_tile(2).unwrap();
    let (ph3, pp3) = r_pack.get_tile(3).unwrap();
    assert_eq!(pp0, q0.as_slice());
    assert_eq!(pp1, q1.as_slice());
    assert_eq!(pp2, q2.as_slice());
    assert_eq!(pp3, q3.as_slice());
    assert_ne!(pp1, lp0.as_slice());
    assert_ne!(pp2, lp1.as_slice());
    assert_ne!(pp3, lp2.as_slice());
    assert_eq!(ph1.tile_index, 1);
    assert_eq!(ph2.tile_index, 2);
    assert_eq!(ph3.tile_index, 3);
    assert!(ph1.sequence_number < ph2.sequence_number);
    assert!(ph2.sequence_number < ph3.sequence_number);
}

#[test]
fn batch_validation_failure_is_all_or_nothing() {
    const UNKNOWN_OK: u32 = 62_011;

    let _serial = CRASH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = TempDir::new("all_or_nothing");
    let path = dir.file("archive.s3a");

    let base_p = pattern_bytes(32, 0x05);
    let p0 = pattern_bytes(64, 0x15);
    let p1 = pattern_bytes(64, 0x25);
    let p2_bad_addon = pattern_bytes(64, 0x35);
    let p_oversized = vec![0x99u8; (HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE) + 1];
    let p_after = pattern_bytes(48, 0x45);

    {
        let mut w = TileWriter::create(&path).unwrap();
        let h_base = make_raw_tile(UNKNOWN_OK, &base_p);
        w.write_raw_hyper_tile(&h_base, &base_p).unwrap();

        let gen_before = w.generation();
        let count_before = w.tile_count();

        // Tile 2 violates the addon-mask write gate (tile type 12 requires ADDON_EDU).
        let h0 = make_raw_tile(UNKNOWN_OK, &p0);
        let h1 = make_raw_tile(UNKNOWN_OK, &p1);
        let h2_bad = make_raw_tile(12, &p2_bad_addon);
        let err = w
            .write_raw_hyper_tile_batch(&[(&h0, &p0), (&h1, &p1), (&h2_bad, &p2_bad_addon)])
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(w.generation(), gen_before);
        assert_eq!(w.tile_count(), count_before);

        // Tile 2 exceeds max payload size.
        let h2_big = make_raw_tile(UNKNOWN_OK, &p_oversized);
        let err2 = w
            .write_raw_hyper_tile_batch(&[(&h0, &p0), (&h1, &p1), (&h2_big, &p_oversized)])
            .unwrap_err();
        assert_eq!(err2.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(w.generation(), gen_before);
        assert_eq!(w.tile_count(), count_before);

        // Subsequent valid write still gets contiguous tile_index=1 and sequence_number=2.
        let h_after = make_raw_tile(UNKNOWN_OK, &p_after);
        w.write_raw_hyper_tile(&h_after, &p_after).unwrap();
        assert_eq!(w.tile_count(), count_before + 1);
    }

    let r = MmapReader::open(&path).unwrap();
    r.verify_checksums().unwrap();
    assert_eq!(r.tile_count(), 2);
    let (rh0, rp0) = r.get_tile(0).unwrap();
    let (rh1, rp1) = r.get_tile(1).unwrap();
    assert_eq!(rp0, base_p.as_slice());
    assert_eq!(rp1, p_after.as_slice());
    assert_eq!(rh0.tile_index, 0);
    assert_eq!(rh1.tile_index, 1);
    assert_eq!(rh1.sequence_number, rh0.sequence_number + 1);
}

#[test]
fn batch_crash_before_commit_exposes_zero_tiles_and_recovers() {
    const UNKNOWN_CRASH: u32 = 62_021;

    let dir = TempDir::new("crash_recover");
    let path = dir.file("crash.s3a");

    let base_p = pattern_bytes(64, 0xA0);
    let b0 = pattern_bytes(64, 0xB0);
    let b1 = pattern_bytes(64, 0xB1);
    let b2 = pattern_bytes(64, 0xB2);
    let rec_p = pattern_bytes(64, 0xC0);

    let (gen_before, count_before) = {
        let mut w = TileWriter::create(&path).unwrap();
        let h_base = make_raw_tile(UNKNOWN_CRASH, &base_p);
        w.write_raw_hyper_tile(&h_base, &base_p).unwrap();

        let gen_before = w.generation();
        let count_before = w.tile_count();

        let _guard = CrashGuard::enable();
        let h0 = make_raw_tile(UNKNOWN_CRASH, &b0);
        let h1 = make_raw_tile(UNKNOWN_CRASH, &b1);
        let h2 = make_raw_tile(UNKNOWN_CRASH, &b2);
        let err = w
            .write_raw_hyper_tile_batch(&[(&h0, &b0), (&h1, &b1), (&h2, &b2)])
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(w.generation(), gen_before);
        assert_eq!(w.tile_count(), count_before);
        (gen_before, count_before)
    };

    // Fresh reader sees only the 1 baseline tile and unchanged generation.
    {
        let r = MmapReader::open(&path).unwrap();
        r.verify_checksums().unwrap();
        assert_eq!(r.tile_count(), count_before);
        assert_eq!(r.generation(), gen_before);
        let (_, p) = r.get_tile(0).unwrap();
        assert_eq!(p, base_p.as_slice());
    }

    // Reopen with open_append and commit a new tile cleanly.
    {
        let mut w = TileWriter::open_append(&path).unwrap();
        assert_eq!(w.tile_count(), count_before);
        assert_eq!(w.generation(), gen_before);
        let h_rec = make_raw_tile(UNKNOWN_CRASH, &rec_p);
        w.write_raw_hyper_tile(&h_rec, &rec_p).unwrap();
    }

    let r = MmapReader::open(&path).unwrap();
    r.verify_checksums().unwrap();
    assert_eq!(r.tile_count(), 2);
    let (_, p0) = r.get_tile(0).unwrap();
    let (_, p1) = r.get_tile(1).unwrap();
    assert_eq!(p0, base_p.as_slice());
    assert_eq!(p1, rec_p.as_slice());
}

#[test]
fn batch_refuses_sealed_archive_and_empty_batch_is_noop() {
    let dir = TempDir::new("sealed_empty");
    let raw_path = dir.file("raw.s3a");
    let sealed_path = dir.file("sealed.s3a");

    let p0 = pattern_bytes(32, 0xD0);
    let p1 = pattern_bytes(32, 0xD1);

    {
        let mut w = TileWriter::create(&raw_path).unwrap();
        let h0 = make_raw_tile(TileType::TELEMETRY, &p0);
        w.write_raw_hyper_tile(&h0, &p0).unwrap();

        let gen_before = w.generation();
        let count_before = w.tile_count();
        let ids = w.write_raw_hyper_tile_batch(&[]).unwrap();
        assert!(ids.is_empty());
        assert_eq!(w.generation(), gen_before);
        assert_eq!(w.tile_count(), count_before);
    }

    seal_archive_v2(&raw_path, &sealed_path, &SealOptionsV2::default()).unwrap();

    // Sealed archive must refuse both empty and non-empty batches.
    let mut w_sealed = TileWriter::open_append(&sealed_path).unwrap();
    let h1 = make_raw_tile(TileType::TELEMETRY, &p1);
    assert!(
        w_sealed.write_raw_hyper_tile_batch(&[]).is_err(),
        "empty batch on sealed archive must fail closed"
    );
    assert!(
        w_sealed.write_raw_hyper_tile_batch(&[(&h1, &p1)]).is_err(),
        "non-empty batch on sealed archive must fail closed"
    );
}
