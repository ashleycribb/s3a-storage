use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::{
    DeletionBitmap, HyperTileHeader, TelemetryRecord, TileType, FILE_HEADER_SIZE,
    HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE,
};
use s3a_engine::{seal_archive_v2, Compactor, MmapReader, QuerySieve, SealOptionsV2, TileWriter};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "s3a_pr2_del_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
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

fn rec(sensor_id: u32, ts: u64, value: f64) -> TelemetryRecord {
    TelemetryRecord {
        sensor_id,
        metric_id: 1,
        timestamp: ts,
        value,
        flags: 0,
    }
}

#[test]
fn soft_delete_via_bitmap_hides_rows_immediately_and_persists_across_reopen() {
    let dir = TempDir::new("soft_delete");
    let path = dir.file("soft.s3a");

    let recs = [
        rec(1, 100, 10.0),
        rec(2, 200, 20.0),
        rec(3, 300, 30.0),
        rec(4, 400, 40.0),
    ];

    let data_tile_id = {
        let mut w = TileWriter::create(&path).unwrap();
        let tid = w
            .write_hyper_tile(
                TileType::TELEMETRY,
                &recs,
                Some(&[100, 200, 300, 400]),
                None,
            )
            .unwrap();
        let bm = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 4, &[1, 3]).unwrap();
        w.write_deletion_bitmap(&bm).unwrap();
        tid
    };

    let r = MmapReader::open(&path).unwrap();
    r.verify_checksums().unwrap();

    // Underlying telemetry tile still holds all 4 records on disk (logical tombstone only).
    let (h, p) = r.get_tile(0).unwrap();
    assert_eq!(h.tile_id, data_tile_id);
    assert_eq!(h.record_count, 4);
    assert_eq!(
        bytemuck::cast_slice::<u8, TelemetryRecord>(p).len(),
        4,
        "physical data tile must not be rewritten on soft delete"
    );

    // QuerySieve skips deleted ordinals 1 and 3.
    let sieve = QuerySieve::new(&r);
    let mut visible = sieve
        .try_query_telemetry_with_coords(0, u64::MAX, None, None)
        .unwrap();
    visible.sort_by_key(|(t, _)| t.sensor_id);
    let sensors: Vec<u32> = visible.iter().map(|(t, _)| t.sensor_id).collect();
    assert_eq!(sensors, vec![1, 3]);
}

#[test]
fn multiple_bitmaps_union_deterministically_and_reject_oob_ordinals() {
    let dir = TempDir::new("union");
    let path = dir.file("union.s3a");

    // Out-of-range ordinal must fail closed, never clamp.
    assert!(DeletionBitmap::from_ordinals(1, TileType::TELEMETRY, 4, &[4]).is_err());

    let recs = [
        rec(10, 100, 1.0),
        rec(20, 200, 2.0),
        rec(30, 300, 3.0),
        rec(40, 400, 4.0),
    ];

    let tid = {
        let mut w = TileWriter::create(&path).unwrap();
        let tid = w
            .write_hyper_tile(
                TileType::TELEMETRY,
                &recs,
                Some(&[100, 200, 300, 400]),
                None,
            )
            .unwrap();
        let bm1 = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 4, &[1, 3]).unwrap();
        w.write_deletion_bitmap(&bm1).unwrap();
        // Second bitmap re-deletes 3 (idempotent) and adds 0.
        let bm2 = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 4, &[0, 3]).unwrap();
        w.write_deletion_bitmap(&bm2).unwrap();
        tid
    };

    let r = MmapReader::open(&path).unwrap();
    let merged = r.read_deletion_bitmap(tid).unwrap().unwrap();
    assert_eq!(merged.deleted_count(), 3);
    assert!(merged.is_deleted(0));
    assert!(merged.is_deleted(1));
    assert!(!merged.is_deleted(2));
    assert!(merged.is_deleted(3));

    let sieve = QuerySieve::new(&r);
    let visible = sieve
        .try_query_telemetry_with_coords(0, u64::MAX, None, None)
        .unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].0.sensor_id, 30);
}

#[test]
fn corrupt_deletion_bitmap_fails_closed() {
    let dir = TempDir::new("corrupt");
    let path_crc = dir.file("corrupt_crc.s3a");
    let path_flags = dir.file("corrupt_flags.s3a");

    let recs = [rec(1, 100, 1.0), rec(2, 200, 2.0)];

    // 1. Bad CRC32C on deletion bitmap tile
    {
        let mut w = TileWriter::create(&path_crc).unwrap();
        let tid = w
            .write_hyper_tile(TileType::TELEMETRY, &recs, Some(&[100, 200]), None)
            .unwrap();
        let bm = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 2, &[0]).unwrap();
        w.write_deletion_bitmap(&bm).unwrap();
    }
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path_crc)
            .unwrap();
        // Bitmap tile is tile index 1; flip a byte in its payload.
        let off = (FILE_HEADER_SIZE + HYPER_TILE_SIZE + HYPER_TILE_HEADER_SIZE) as u64;
        f.seek(SeekFrom::Start(off)).unwrap();
        let mut b = [0u8; 1];
        f.read_exact(&mut b).unwrap();
        b[0] ^= 0xFF;
        f.seek(SeekFrom::Start(off)).unwrap();
        f.write_all(&b).unwrap();
        f.sync_all().unwrap();
    }
    {
        let r = MmapReader::open(&path_crc).unwrap();
        assert!(r.read_deletion_bitmaps().is_err());
        let sieve = QuerySieve::new(&r);
        assert!(
            sieve
                .try_query_telemetry_with_coords(0, u64::MAX, None, None)
                .is_err(),
            "corrupt deletion bitmap CRC must fail closed instead of returning deleted rows"
        );
    }

    // 2. Valid outer CRC32C but unknown flags in bitmap payload
    {
        let mut w = TileWriter::create(&path_flags).unwrap();
        let tid = w
            .write_hyper_tile(TileType::TELEMETRY, &recs, Some(&[100, 200]), None)
            .unwrap();
        let bm = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 2, &[0]).unwrap();
        let mut bad_payload = bm.encode().unwrap();
        // Offset 6..8 is flags; set unknown flag bit 1.
        bad_payload[6] = 1;
        let mut hdr = HyperTileHeader::new(0, TileType::DELETION_BITMAP);
        hdr.record_count = 1;
        hdr.payload_bytes = bad_payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(&bad_payload);
        w.write_raw_hyper_tile(&hdr, &bad_payload).unwrap();
    }
    {
        let r = MmapReader::open(&path_flags).unwrap();
        assert!(r.read_deletion_bitmaps().is_err());
        let sieve = QuerySieve::new(&r);
        assert!(
            sieve
                .try_query_telemetry_with_coords(0, u64::MAX, None, None)
                .is_err(),
            "unknown deletion bitmap flags must fail closed"
        );
    }
}

#[test]
fn sealed_archive_refuses_deletion_bitmap_write() {
    let dir = TempDir::new("sealed");
    let raw = dir.file("raw.s3a");
    let sealed = dir.file("sealed.s3a");

    let tid = {
        let mut w = TileWriter::create(&raw).unwrap();
        w.write_hyper_tile(
            TileType::TELEMETRY,
            &[rec(1, 100, 1.0), rec(2, 200, 2.0)],
            Some(&[100, 200]),
            None,
        )
        .unwrap()
    };
    seal_archive_v2(&raw, &sealed, &SealOptionsV2::default()).unwrap();

    let bm = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 2, &[0]).unwrap();
    let mut w_sealed = TileWriter::open_append(&sealed).unwrap();
    let err = w_sealed
        .write_deletion_bitmap(&bm)
        .expect_err("sealed archive must refuse deletion bitmap write");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    drop(w_sealed);

    let r = MmapReader::open(&sealed).unwrap();
    r.verify_checksums().unwrap();
}

#[test]
fn compaction_materializes_deletions_cleans_bitmaps_and_remaps_copy_through() {
    const UNKNOWN_PASSTHROUGH: u32 = 64_101;
    let dir = TempDir::new("compact");
    let raw = dir.file("raw.s3a");
    let compacted = dir.file("compacted.s3a");
    let sealed = dir.file("sealed.s3a");

    let recs = [rec(1, 100, 1.0), rec(2, 200, 2.0), rec(3, 300, 3.0)];
    let passthrough_payload = [0x5Au8; 64];

    {
        let mut w = TileWriter::create(&raw).unwrap();
        let tid_tel = w
            .write_hyper_tile(TileType::TELEMETRY, &recs, Some(&[100, 200, 300]), None)
            .unwrap();
        let bm_tel = DeletionBitmap::from_ordinals(tid_tel, TileType::TELEMETRY, 3, &[1]).unwrap();
        w.write_deletion_bitmap(&bm_tel).unwrap();

        let mut ph = HyperTileHeader::new(0, UNKNOWN_PASSTHROUGH);
        ph.record_count = 2;
        ph.payload_bytes = passthrough_payload.len() as u32;
        ph.data_crc32 = crc32c::crc32c(&passthrough_payload);
        let tid_copy = w.write_raw_hyper_tile(&ph, &passthrough_payload).unwrap();
        let bm_copy =
            DeletionBitmap::from_ordinals(tid_copy, UNKNOWN_PASSTHROUGH, 2, &[0]).unwrap();
        w.write_deletion_bitmap(&bm_copy).unwrap();
    }

    Compactor::compact(&[&raw], &compacted).unwrap();

    let rc = MmapReader::open(&compacted).unwrap();
    rc.verify_checksums().unwrap();

    // Telemetry tile now physically has only 2 surviving records (1 and 3); sensor 2 is gone.
    let sieve = QuerySieve::new(&rc);
    let mut visible = sieve
        .try_query_telemetry_with_coords(0, u64::MAX, None, None)
        .unwrap();
    visible.sort_by_key(|(t, _)| t.sensor_id);
    let sensors: Vec<u32> = visible.iter().map(|(t, _)| t.sensor_id).collect();
    assert_eq!(sensors, vec![1, 3]);

    // Telemetry deletion bitmap was cleaned up; only the remapped passthrough bitmap remains.
    let bitmaps = rc.read_deletion_bitmaps().unwrap();
    assert_eq!(bitmaps.len(), 1);
    let copy_tile_id = (0..rc.tile_count() as usize)
        .filter_map(|i| rc.get_tile(i))
        .find(|(h, _)| h.tile_type == UNKNOWN_PASSTHROUGH)
        .map(|(h, _)| h.tile_id)
        .unwrap();
    let remapped = bitmaps
        .get(&copy_tile_id)
        .expect("passthrough deletion bitmap must be remapped to new tile_id");
    assert!(remapped.is_deleted(0));
    assert!(!remapped.is_deleted(1));
    drop(rc);

    // Compacted archive without unknown tile can also be sealed and read cleanly.
    let raw_tel_only = dir.file("raw_tel.s3a");
    let compact_tel_only = dir.file("compact_tel.s3a");
    {
        let mut w = TileWriter::create(&raw_tel_only).unwrap();
        let tid = w
            .write_hyper_tile(TileType::TELEMETRY, &recs, Some(&[100, 200, 300]), None)
            .unwrap();
        let bm = DeletionBitmap::from_ordinals(tid, TileType::TELEMETRY, 3, &[0, 2]).unwrap();
        w.write_deletion_bitmap(&bm).unwrap();
    }
    Compactor::compact(&[&raw_tel_only], &compact_tel_only).unwrap();
    seal_archive_v2(&compact_tel_only, &sealed, &SealOptionsV2::default()).unwrap();
    let rs = MmapReader::open(&sealed).unwrap();
    rs.verify_checksums().unwrap();
    assert!(rs.read_deletion_bitmaps().unwrap().is_empty());
    let final_rows = QuerySieve::new(&rs)
        .try_query_telemetry_with_coords(0, u64::MAX, None, None)
        .unwrap();
    assert_eq!(final_rows.len(), 1);
    assert_eq!(final_rows[0].0.sensor_id, 2);
}
