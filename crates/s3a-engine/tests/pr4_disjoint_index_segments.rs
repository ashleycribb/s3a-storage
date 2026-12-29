use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::{
    AuxIndexEntry, AuxIndexSegment, DeletionBitmap, HyperTileHeader, TelemetryRecord, TileType,
    FILE_HEADER_SIZE, HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE,
};
use s3a_engine::{seal_archive_v2, Compactor, MmapReader, SealOptionsV2, TileWriter};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "s3a_pr4_idx_{}_{}_{}",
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

fn rec(sensor_id: u32, ts: u64) -> TelemetryRecord {
    TelemetryRecord {
        sensor_id,
        metric_id: 1,
        timestamp: ts,
        value: ts as f64,
        flags: 0,
    }
}

fn write_telemetry(w: &mut TileWriter, recs: &[TelemetryRecord]) -> u64 {
    let ts: Vec<u64> = recs.iter().map(|r| r.timestamp).collect();
    w.write_hyper_tile(TileType::TELEMETRY, recs, Some(&ts), None)
        .unwrap()
}

fn entry(key: u64, tile_id: u64, row_ordinal: u32) -> AuxIndexEntry {
    AuxIndexEntry {
        key,
        tile_id,
        row_ordinal,
        _reserved: 0,
    }
}

#[test]
fn segment_codec_roundtrip_lookup_and_fail_closed() {
    let seg =
        AuxIndexSegment::new(2, 5, vec![entry(7, 2, 0), entry(7, 5, 1), entry(9, 3, 0)]).unwrap();
    let raw = seg.encode().unwrap();
    let decoded = AuxIndexSegment::decode(&raw).unwrap();
    assert_eq!(decoded, seg);
    assert_eq!(decoded.lookup(7).len(), 2);
    assert_eq!(decoded.lookup(9).len(), 1);
    assert!(decoded.lookup(8).is_empty());
    assert!(decoded.covers(2) && decoded.covers(5) && !decoded.covers(6));
    assert!(decoded.overlaps_range(5, 9));
    assert!(!decoded.overlaps_range(6, 9));

    // Invalid range, out-of-range posting, unsorted postings.
    assert!(AuxIndexSegment::new(5, 2, vec![]).is_err());
    assert!(AuxIndexSegment::new(2, 5, vec![entry(7, 6, 0)]).is_err());
    assert!(AuxIndexSegment::new(2, 5, vec![entry(9, 2, 0), entry(7, 2, 1)]).is_err());
    assert!(AuxIndexSegment::new(2, 5, vec![entry(7, 2, 0), entry(7, 2, 0)]).is_err());

    // Truncated, trailing, unknown flags, unknown version.
    assert!(AuxIndexSegment::decode(&raw[..raw.len() - 1]).is_err());
    let mut trailing = raw.clone();
    trailing.push(0);
    assert!(AuxIndexSegment::decode(&trailing).is_err());
    let mut bad_flags = raw.clone();
    bad_flags[6] = 1;
    assert!(AuxIndexSegment::decode(&bad_flags).is_err());
    let mut bad_version = raw;
    bad_version[4] = 99;
    assert!(AuxIndexSegment::decode(&bad_version).is_err());
}

#[test]
fn open_succeeds_without_decoding_corrupt_segment_but_query_fails_closed() {
    let dir = TempDir::new("corrupt");
    let path = dir.file("corrupt.s3a");
    {
        let mut w = TileWriter::create(&path).unwrap();
        let tid = write_telemetry(&mut w, &[rec(7, 100), rec(8, 200)]);
        let seg = AuxIndexSegment::new(tid, tid, vec![entry(7, tid, 0), entry(8, tid, 1)]).unwrap();
        w.write_aux_index_segment(&seg).unwrap();
    }
    // Flip a byte in the segment payload (tile index 1): CRC32C now mismatches.
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let off = (FILE_HEADER_SIZE + HYPER_TILE_SIZE + HYPER_TILE_HEADER_SIZE + 40) as u64;
        f.seek(SeekFrom::Start(off)).unwrap();
        let mut b = [0u8; 1];
        f.read_exact(&mut b).unwrap();
        b[0] ^= 0xFF;
        f.seek(SeekFrom::Start(off)).unwrap();
        f.write_all(&b).unwrap();
        f.sync_all().unwrap();
    }
    // Open must not eagerly decode the segment payload.
    let r = MmapReader::open(&path).unwrap();
    assert_eq!(r.tile_count(), 2);
    // Querying must fail closed, never fall back to a full scan.
    assert!(r.query_telemetry_indexed(7).is_err());
}

#[test]
fn query_merges_disjoint_segments_and_unindexed_tail_deterministically() {
    let dir = TempDir::new("merge");
    let path = dir.file("merge.s3a");
    let (t1, t2, t3, t4);
    {
        let mut w = TileWriter::create(&path).unwrap();
        t1 = write_telemetry(&mut w, &[rec(7, 100), rec(8, 110), rec(7, 120)]);
        t2 = write_telemetry(&mut w, &[rec(9, 200), rec(7, 210)]);
        // Segment A covers t1 only; t2 is an unindexed gap at this point.
        let seg_a = AuxIndexSegment::new(
            t1,
            t1,
            vec![entry(7, t1, 0), entry(7, t1, 2), entry(8, t1, 1)],
        )
        .unwrap();
        w.write_aux_index_segment(&seg_a).unwrap();
        t3 = write_telemetry(&mut w, &[rec(7, 300), rec(7, 310)]);
        let seg_b = AuxIndexSegment::new(t3, t3, vec![entry(7, t3, 0), entry(7, t3, 1)]).unwrap();
        w.write_aux_index_segment(&seg_b).unwrap();
        // Newly appended unindexed tail tile.
        t4 = write_telemetry(&mut w, &[rec(8, 400), rec(7, 410)]);
    }
    let r = MmapReader::open(&path).unwrap();
    r.verify_checksums().unwrap();
    let hits = r.query_telemetry_indexed(7).unwrap();
    let coords: Vec<(u64, u32)> = hits.iter().map(|h| (h.tile_id, h.row_ordinal)).collect();
    assert_eq!(
        coords,
        vec![(t1, 0), (t1, 2), (t2, 1), (t3, 0), (t3, 1), (t4, 1)]
    );
    assert!(hits.iter().all(|h| h.record.sensor_id == 7));
    let ts: Vec<u64> = hits.iter().map(|h| h.record.timestamp).collect();
    assert_eq!(ts, vec![100, 120, 210, 300, 310, 410]);
    // Sensor 8: indexed in segment A, plus tail scan; gap tile t2 has none.
    let hits8 = r.query_telemetry_indexed(8).unwrap();
    let coords8: Vec<(u64, u32)> = hits8.iter().map(|h| (h.tile_id, h.row_ordinal)).collect();
    assert_eq!(coords8, vec![(t1, 1), (t4, 0)]);
    assert!(r.query_telemetry_indexed(42).unwrap().is_empty());
}

#[test]
fn deleted_rows_excluded_from_indexed_and_tail_results() {
    let dir = TempDir::new("deleted");
    let path = dir.file("deleted.s3a");
    {
        let mut w = TileWriter::create(&path).unwrap();
        let t1 = write_telemetry(&mut w, &[rec(7, 100), rec(7, 110), rec(7, 120)]);
        let seg = AuxIndexSegment::new(
            t1,
            t1,
            vec![entry(7, t1, 0), entry(7, t1, 1), entry(7, t1, 2)],
        )
        .unwrap();
        w.write_aux_index_segment(&seg).unwrap();
        let bm = DeletionBitmap::from_ordinals(t1, TileType::TELEMETRY, 3, &[1]).unwrap();
        w.write_deletion_bitmap(&bm).unwrap();
        let t2 = write_telemetry(&mut w, &[rec(7, 200), rec(7, 210)]);
        let bm2 = DeletionBitmap::from_ordinals(t2, TileType::TELEMETRY, 2, &[0]).unwrap();
        w.write_deletion_bitmap(&bm2).unwrap();
    }
    let r = MmapReader::open(&path).unwrap();
    let hits = r.query_telemetry_indexed(7).unwrap();
    let ts: Vec<u64> = hits.iter().map(|h| h.record.timestamp).collect();
    assert_eq!(ts, vec![100, 120, 210]);
}

#[test]
fn overlapping_ranges_and_unknown_flags_fail_closed() {
    let dir = TempDir::new("overlap");
    let path = dir.file("overlap.s3a");
    {
        let mut w = TileWriter::create(&path).unwrap();
        let t1 = write_telemetry(&mut w, &[rec(7, 100)]);
        let t2 = write_telemetry(&mut w, &[rec(7, 200)]);
        let seg = AuxIndexSegment::new(t1, t2, vec![entry(7, t1, 0), entry(7, t2, 0)]).unwrap();
        w.write_aux_index_segment(&seg).unwrap();
        // Overlapping write through the API is refused.
        let overlap = AuxIndexSegment::new(t2, t2 + 5, vec![entry(7, t2, 0)]).unwrap();
        assert!(w.write_aux_index_segment(&overlap).is_err());
    }
    // Raw-write an overlapping segment bypassing the API: query must refuse.
    {
        let mut w = TileWriter::open_append(&path).unwrap();
        let seg = AuxIndexSegment::new(1, 2, vec![entry(7, 1, 0)]).unwrap();
        let payload = seg.encode().unwrap();
        let mut hdr = HyperTileHeader::new(0, TileType::AUX_INDEX_SEGMENT);
        hdr.record_count = 1;
        hdr.payload_bytes = payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&hdr, &payload).unwrap();
    }
    let r = MmapReader::open(&path).unwrap();
    assert!(r.query_telemetry_indexed(7).is_err());

    // Unknown flags with valid outer CRC.
    let path2 = dir.file("flags.s3a");
    {
        let mut w = TileWriter::create(&path2).unwrap();
        let t1 = write_telemetry(&mut w, &[rec(7, 100)]);
        let seg = AuxIndexSegment::new(t1, t1, vec![entry(7, t1, 0)]).unwrap();
        let mut payload = seg.encode().unwrap();
        payload[6] = 1;
        let mut hdr = HyperTileHeader::new(0, TileType::AUX_INDEX_SEGMENT);
        hdr.record_count = 1;
        hdr.payload_bytes = payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&hdr, &payload).unwrap();
    }
    let r2 = MmapReader::open(&path2).unwrap();
    assert!(r2.query_telemetry_indexed(7).is_err());
}

#[test]
fn sealed_archive_refuses_segment_write() {
    let dir = TempDir::new("sealed_write");
    let raw = dir.file("raw.s3a");
    let sealed = dir.file("sealed.s3a");
    let tid = {
        let mut w = TileWriter::create(&raw).unwrap();
        write_telemetry(&mut w, &[rec(7, 100)])
    };
    seal_archive_v2(&raw, &sealed, &SealOptionsV2::default()).unwrap();
    let seg = AuxIndexSegment::new(tid, tid, vec![entry(7, tid, 0)]).unwrap();
    let mut w = TileWriter::open_append(&sealed).unwrap();
    let err = w
        .write_aux_index_segment(&seg)
        .expect_err("sealed archive must refuse index segment write");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    drop(w);
    let r = MmapReader::open(&sealed).unwrap();
    r.verify_checksums().unwrap();
}

#[test]
fn compaction_drops_stale_segments_and_seal_preserves_valid_segments() {
    let dir = TempDir::new("compact");
    let raw = dir.file("raw.s3a");
    let compacted = dir.file("compacted.s3a");
    let sealed = dir.file("sealed.s3a");
    {
        let mut w = TileWriter::create(&raw).unwrap();
        let t1 = write_telemetry(&mut w, &[rec(7, 100), rec(8, 110)]);
        let seg = AuxIndexSegment::new(t1, t1, vec![entry(7, t1, 0), entry(8, t1, 1)]).unwrap();
        w.write_aux_index_segment(&seg).unwrap();
        write_telemetry(&mut w, &[rec(7, 200)]);
    }
    // Seal preserves the valid segment; indexed query still answers.
    seal_archive_v2(&raw, &sealed, &SealOptionsV2::default()).unwrap();
    let rs = MmapReader::open(&sealed).unwrap();
    rs.verify_checksums().unwrap();
    let seg_tiles = (0..rs.tile_count() as usize)
        .filter_map(|i| rs.get_tile(i))
        .filter(|(h, _)| h.tile_type == TileType::AUX_INDEX_SEGMENT)
        .count();
    assert_eq!(seg_tiles, 1, "seal must preserve valid index segment");
    let hits = rs.query_telemetry_indexed(7).unwrap();
    assert_eq!(hits.len(), 2);
    drop(rs);

    // Compaction rewrites/renumbers tiles: stale segment dropped, no wrong hits.
    Compactor::compact(&[&raw], &compacted).unwrap();
    let rc = MmapReader::open(&compacted).unwrap();
    rc.verify_checksums().unwrap();
    let seg_tiles = (0..rc.tile_count() as usize)
        .filter_map(|i| rc.get_tile(i))
        .filter(|(h, _)| h.tile_type == TileType::AUX_INDEX_SEGMENT)
        .count();
    assert_eq!(seg_tiles, 0, "compaction must drop stale index segments");
    let hits = rc.query_telemetry_indexed(7).unwrap();
    let ts: Vec<u64> = hits.iter().map(|h| h.record.timestamp).collect();
    assert_eq!(ts, vec![100, 200]);
}
