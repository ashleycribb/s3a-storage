//! Acceptance tests for 052: remap marks to exact records during compaction.

use std::path::PathBuf;

use s3a_core::{
    EmbeddingRecord128, HyperTileHeader, MarkRecord, TelemetryRecord, TileType,
    HYPER_TILE_PAYLOAD_SIZE, MARK_CLEAR, MARK_LEGAL_HOLD, MARK_QUARANTINE, MARK_SET,
    MARK_TARGET_ALL_RECORDS,
};
use s3a_engine::lrs_store::LrsStore;
use s3a_engine::{compute_tile_header_crc32, Compactor, MmapReader, QuerySieve, TileWriter};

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

fn tel(ts: u64, sensor_id: u32, val: f64, flags: u64) -> TelemetryRecord {
    TelemetryRecord {
        timestamp: ts,
        sensor_id,
        metric_id: 1,
        value: val,
        flags,
    }
}

fn write_mark(writer: &mut TileWriter, m: MarkRecord) {
    writer
        .write_hyper_tile(TileType::MARKS, &[m], Some(&[m.timestamp]), None)
        .unwrap();
}

#[test]
fn marks_follow_sorted_records() {
    let guard = TempDirGuard::new("acc052_sorted");
    let in_path = guard.path.join("in.s3a");
    let out_path = guard.path.join("out.s3a");

    let mut writer = TileWriter::create(&in_path).unwrap();
    // Tile 0 (tile_id=1): higher timestamps (will sort AFTER tile 1's records)
    let r_a = [tel(2000, 10, 1.0, 0), tel(1500, 11, 2.0, 0)];
    let tid0 = writer
        .write_hyper_tile(TileType::TELEMETRY, &r_a, Some(&[2000, 1500]), None)
        .unwrap();
    // Tile 1 (tile_id=2): lower timestamps (will sort BEFORE tile 0's records)
    let r_b = [tel(500, 12, 3.0, 0), tel(1000, 13, 4.0, 0)];
    let tid1 = writer
        .write_hyper_tile(TileType::TELEMETRY, &r_b, Some(&[500, 1000]), None)
        .unwrap();

    // Mark (tid0, index 0 -> sensor 10, ts=2000) as QUARANTINE
    // Mark (tid1, index 1 -> sensor 13, ts=1000) as LEGAL_HOLD
    write_mark(
        &mut writer,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid0,
            0,
            100,
            MARK_QUARANTINE,
            MARK_SET,
            1,
            11,
        ),
    );
    write_mark(
        &mut writer,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid1,
            1,
            101,
            MARK_LEGAL_HOLD,
            MARK_SET,
            2,
            22,
        ),
    );
    drop(writer);

    Compactor::compact(&[&in_path], &out_path).unwrap();

    let reader = MmapReader::open(&out_path).unwrap();
    let sieve = QuerySieve::new(&reader);

    // Visible telemetry must exclude sensor 10 (quarantined), keep 11, 12, 13.
    let vis = sieve.query_telemetry(0, u64::MAX, None, None);
    let mut vis_sensors: Vec<u32> = vis.iter().map(|r| r.sensor_id).collect();
    vis_sensors.sort_unstable();
    assert_eq!(vis_sensors, vec![11, 12, 13]);

    // With include_hidden, check exact mark coordinates point to sensor 10 and sensor 13.
    let mut sieve_all = QuerySieve::new(&reader);
    sieve_all.set_include_hidden(true);
    let all = sieve_all.query_telemetry_with_coords(0, u64::MAX, None, None);
    assert_eq!(all.len(), 4);
    for (rec, coord) in &all {
        let q = sieve.is_marked(
            TileType::TELEMETRY,
            coord.tile_id as u64 + 1,
            coord.record_offset,
            MARK_QUARANTINE,
        );
        let h = sieve.is_marked(
            TileType::TELEMETRY,
            coord.tile_id as u64 + 1,
            coord.record_offset,
            MARK_LEGAL_HOLD,
        );
        assert_eq!(
            q,
            rec.sensor_id == 10,
            "quarantine mismatch for sensor {}",
            rec.sensor_id
        );
        assert_eq!(
            h,
            rec.sensor_id == 13,
            "legal_hold mismatch for sensor {}",
            rec.sensor_id
        );
    }
}

#[test]
fn marks_across_output_chunks() {
    let guard = TempDirGuard::new("acc052_chunks");
    let cap = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<TelemetryRecord>();

    for use_columnar in [false, true] {
        let in1 = guard.path.join(format!("in1_{}.s3a", use_columnar));
        let in2 = guard.path.join(format!("in2_{}.s3a", use_columnar));
        let out = guard.path.join(format!("out_{}.s3a", use_columnar));

        // in1: cap + 10 records across 2 input tiles so output spans 2 chunks.
        let mut w1 = TileWriter::create(&in1).unwrap();
        let recs1: Vec<TelemetryRecord> = (0..(cap + 10))
            .map(|i| tel(1000 + i as u64, 100 + i as u32, i as f64, 0))
            .collect();
        let ts1: Vec<u64> = recs1.iter().map(|r| r.timestamp).collect();
        let tid1_a = w1
            .write_hyper_tile(TileType::TELEMETRY, &recs1[..cap], Some(&ts1[..cap]), None)
            .unwrap();
        let tid1_b = w1
            .write_hyper_tile(TileType::TELEMETRY, &recs1[cap..], Some(&ts1[cap..]), None)
            .unwrap();
        // Mark record 0 (first chunk) and record 5 of second tile (second chunk)
        write_mark(
            &mut w1,
            MarkRecord::new(
                TileType::TELEMETRY,
                tid1_a,
                0,
                1,
                MARK_QUARANTINE,
                MARK_SET,
                1,
                1,
            ),
        );
        write_mark(
            &mut w1,
            MarkRecord::new(
                TileType::TELEMETRY,
                tid1_b,
                5,
                2,
                MARK_QUARANTINE,
                MARK_SET,
                2,
                2,
            ),
        );
        drop(w1);

        // in2: small separate input with a whole-tile mark
        let mut w2 = TileWriter::create(&in2).unwrap();
        let recs2 = [tel(50, 9001, 1.0, 0), tel(60, 9002, 2.0, 0)];
        let tid2 = w2
            .write_hyper_tile(TileType::TELEMETRY, &recs2, Some(&[50, 60]), None)
            .unwrap();
        write_mark(
            &mut w2,
            MarkRecord::new(
                TileType::TELEMETRY,
                tid2,
                MARK_TARGET_ALL_RECORDS,
                3,
                MARK_QUARANTINE,
                MARK_SET,
                3,
                3,
            ),
        );
        drop(w2);

        let opt_in: &[u32] = if use_columnar {
            &[TileType::TELEMETRY]
        } else {
            &[]
        };
        Compactor::compact_with_columnar_opt_in(&[&in1, &in2], &out, opt_in).unwrap();

        let reader = MmapReader::open(&out).unwrap();
        let sieve = QuerySieve::new(&reader);
        let vis = sieve.query_telemetry(0, u64::MAX, None, None);
        // Expected hidden: sensor 100 (idx 0), sensor 100 + cap + 5, sensor 9001, sensor 9002 (4 total)
        assert_eq!(
            vis.len(),
            cap + 10 + 2 - 4,
            "use_columnar={}: wrong visible count",
            use_columnar
        );
        assert!(!vis
            .iter()
            .any(|r| r.sensor_id == 100 || r.sensor_id == 100 + (cap + 5) as u32));
        assert!(!vis
            .iter()
            .any(|r| r.sensor_id == 9001 || r.sensor_id == 9002));
        assert!(vis.iter().any(|r| r.sensor_id == 101));
    }
}

#[test]
fn marks_preserve_overrides_and_removed_records() {
    let guard = TempDirGuard::new("acc052_overrides");
    let in_path = guard.path.join("in.s3a");
    let out_path = guard.path.join("out.s3a");

    let mut writer = TileWriter::create(&in_path).unwrap();
    // Duplicate identical records + a tombstone-removed marked record
    let r_dup = tel(100, 1, 5.0, 0);
    let r_dead = tel(200, 2, 6.0, 0);
    let r_tomb = tel(200, 2, 6.0, s3a_core::FLAG_TOMBSTONE);
    let tid = writer
        .write_hyper_tile(
            TileType::TELEMETRY,
            &[r_dup, r_dup, r_dead, r_tomb],
            Some(&[100, 100, 200, 200]),
            None,
        )
        .unwrap();

    // Whole-tile quarantine on tid, cleared for record 0, and mark on removed record 2
    write_mark(
        &mut writer,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid,
            MARK_TARGET_ALL_RECORDS,
            1,
            MARK_QUARANTINE,
            MARK_SET,
            1,
            1,
        ),
    );
    write_mark(
        &mut writer,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid,
            0,
            2,
            MARK_QUARANTINE,
            MARK_CLEAR,
            2,
            1,
        ),
    );
    write_mark(
        &mut writer,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid,
            2,
            3,
            MARK_LEGAL_HOLD,
            MARK_SET,
            3,
            1,
        ),
    );

    // Also embedding tile with 1 marked record
    let emb = [
        EmbeddingRecord128 {
            id: 1,
            timestamp: 300,
            vector: [1.0; 128],
        },
        EmbeddingRecord128 {
            id: 2,
            timestamp: 400,
            vector: [2.0; 128],
        },
    ];
    let emb_tid = writer
        .write_hyper_tile(TileType::EMBEDDING, &emb, Some(&[300, 400]), None)
        .unwrap();
    write_mark(
        &mut writer,
        MarkRecord::new(
            TileType::EMBEDDING,
            emb_tid,
            1,
            4,
            MARK_QUARANTINE,
            MARK_SET,
            4,
            1,
        ),
    );
    drop(writer);

    Compactor::compact(&[&in_path], &out_path).unwrap();

    let reader = MmapReader::open(&out_path).unwrap();
    let sieve = QuerySieve::new(&reader);
    // Record 0 (cleared) is visible, record 1 (duplicate under whole-tile quarantine) is hidden!
    let vis = sieve.query_telemetry(0, u64::MAX, None, None);
    assert_eq!(vis.len(), 1, "exactly one duplicate must survive visible");
    assert_eq!(vis[0].sensor_id, 1);

    // Removed record's LEGAL_HOLD must be dropped, not moved to another record.
    let marks = sieve.active_marks();
    assert!(
        !marks.iter().any(|m| m.mark_kind == MARK_LEGAL_HOLD),
        "mark for removed record must be dropped"
    );
    assert!(marks
        .iter()
        .any(|m| m.target_tile_type == TileType::EMBEDDING && m.record_index == 1));
}

#[test]
fn marks_copy_through_and_multiple_inputs() {
    let guard = TempDirGuard::new("acc052_copy");
    let in1 = guard.path.join("in1.s3a");
    let in2 = guard.path.join("in2.s3a");
    let out = guard.path.join("out.s3a");

    let custom_type = 0x00F0u32;
    let payload1 = [0x11u8; 64];
    let payload2 = [0x22u8; 64];

    for (p, payload) in [(&in1, &payload1), (&in2, &payload2)] {
        let mut w = TileWriter::create(p).unwrap();
        let mut h = HyperTileHeader::new(0, custom_type);
        h.record_count = 2;
        h.payload_bytes = payload.len() as u32;
        h.data_crc32 = crc32c::crc32c(payload);
        h.header_crc32 = compute_tile_header_crc32(&h);
        let tid = w.write_raw_hyper_tile(&h, payload).unwrap();
        write_mark(
            &mut w,
            MarkRecord::new(
                custom_type,
                tid,
                MARK_TARGET_ALL_RECORDS,
                1,
                MARK_QUARANTINE,
                MARK_SET,
                1,
                1,
            ),
        );
    }

    Compactor::compact(&[&in1, &in2], &out).unwrap();
    let reader = MmapReader::open(&out).unwrap();
    let sieve = QuerySieve::new(&reader);
    let marks = sieve.active_marks();
    let custom_marks: Vec<&MarkRecord> = marks
        .iter()
        .filter(|m| m.target_tile_type == custom_type)
        .collect();
    assert_eq!(custom_marks.len(), 2);
    assert_ne!(
        custom_marks[0].target_tile_id,
        custom_marks[1].target_tile_id
    );
}

#[test]
fn logical_lrs_marks_survive() {
    let guard = TempDirGuard::new("acc052_lrs");
    let in_path = guard.path.join("lrs.s3a");
    let out_path = guard.path.join("lrs_out.s3a");

    let s1 = serde_json::json!({
        "id": "11111111-1111-4111-8111-000000000001",
        "actor": {"mbox": "mailto:s1@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/1"}
    })
    .to_string();
    let s2 = serde_json::json!({
        "id": "22222222-2222-4222-8222-000000000002",
        "actor": {"mbox": "mailto:s2@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/2"}
    })
    .to_string();

    let (id1, id2);
    {
        let store = LrsStore::open_or_create(&in_path).unwrap();
        id1 = store.store_statement(&s1, &[]).unwrap();
        id2 = store.store_statement(&s2, &[]).unwrap();
        store.mark_statement(id1, MARK_LEGAL_HOLD, true, 0).unwrap();
        store.mark_statement(id2, MARK_LEGAL_HOLD, true, 0).unwrap();
        store.mark_statement(id2, MARK_QUARANTINE, true, 0).unwrap();
    }

    Compactor::compact(&[&in_path], &out_path).unwrap();

    let reopened = LrsStore::open_or_create(&out_path).unwrap();
    assert!(reopened.has_mark(&id1, MARK_LEGAL_HOLD));
    assert!(!reopened.has_mark(&id1, MARK_QUARANTINE));
    assert!(reopened.has_mark(&id2, MARK_LEGAL_HOLD));
    assert!(reopened.has_mark(&id2, MARK_QUARANTINE));
}

#[test]
fn unmappable_mark_refuses() {
    let guard = TempDirGuard::new("acc052_unmappable");

    // 1. Missing tile
    {
        let in_p = guard.path.join("missing_tile.s3a");
        let out_p = guard.path.join("missing_tile_out.s3a");
        let mut w = TileWriter::create(&in_p).unwrap();
        w.write_hyper_tile(
            TileType::TELEMETRY,
            &[tel(10, 1, 1.0, 0)],
            Some(&[10]),
            None,
        )
        .unwrap();
        write_mark(
            &mut w,
            MarkRecord::new(
                TileType::TELEMETRY,
                999,
                0,
                1,
                MARK_QUARANTINE,
                MARK_SET,
                1,
                1,
            ),
        );
        drop(w);
        let before = std::fs::read(&in_p).unwrap();
        let err = Compactor::compact(&[&in_p], &out_p).expect_err("missing tile must refuse");
        assert!(
            err.to_string().starts_with("Compaction refused:"),
            "got: {}",
            err
        );
        assert_eq!(std::fs::read(&in_p).unwrap(), before);
        assert!(!out_p.exists());
    }

    // 2. Out-of-range record_index
    {
        let in_p = guard.path.join("oob_idx.s3a");
        let out_p = guard.path.join("oob_idx_out.s3a");
        let mut w = TileWriter::create(&in_p).unwrap();
        let tid = w
            .write_hyper_tile(
                TileType::TELEMETRY,
                &[tel(10, 1, 1.0, 0)],
                Some(&[10]),
                None,
            )
            .unwrap();
        write_mark(
            &mut w,
            MarkRecord::new(
                TileType::TELEMETRY,
                tid,
                5,
                1,
                MARK_QUARANTINE,
                MARK_SET,
                1,
                1,
            ),
        );
        drop(w);
        let err = Compactor::compact(&[&in_p], &out_p).expect_err("OOB index must refuse");
        assert!(
            err.to_string().starts_with("Compaction refused:"),
            "got: {}",
            err
        );
    }

    // 3. Wrong tile type
    {
        let in_p = guard.path.join("wrong_type.s3a");
        let out_p = guard.path.join("wrong_type_out.s3a");
        let mut w = TileWriter::create(&in_p).unwrap();
        let tid = w
            .write_hyper_tile(
                TileType::TELEMETRY,
                &[tel(10, 1, 1.0, 0)],
                Some(&[10]),
                None,
            )
            .unwrap();
        write_mark(
            &mut w,
            MarkRecord::new(
                TileType::EMBEDDING,
                tid,
                0,
                1,
                MARK_QUARANTINE,
                MARK_SET,
                1,
                1,
            ),
        );
        drop(w);
        let err = Compactor::compact(&[&in_p], &out_p).expect_err("wrong type must refuse");
        assert!(
            err.to_string().starts_with("Compaction refused:"),
            "got: {}",
            err
        );
    }
}

#[test]
fn different_marked_archives_differ() {
    let guard = TempDirGuard::new("acc052_diff");
    let in_a = guard.path.join("a.s3a");
    let out_a = guard.path.join("a_out.s3a");
    let in_b = guard.path.join("b.s3a");
    let out_b = guard.path.join("b_out.s3a");

    let mut wa = TileWriter::create(&in_a).unwrap();
    let tid_a = wa
        .write_hyper_tile(
            TileType::TELEMETRY,
            &[tel(200, 10, 1.0, 0), tel(100, 11, 2.0, 0)],
            Some(&[200, 100]),
            None,
        )
        .unwrap();
    write_mark(
        &mut wa,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid_a,
            0,
            1,
            MARK_QUARANTINE,
            MARK_SET,
            1,
            1,
        ),
    );
    drop(wa);

    let mut wb = TileWriter::create(&in_b).unwrap();
    let tid_b = wb
        .write_hyper_tile(
            TileType::TELEMETRY,
            &[tel(200, 20, 1.0, 0), tel(100, 21, 2.0, 0)],
            Some(&[200, 100]),
            None,
        )
        .unwrap();
    write_mark(
        &mut wb,
        MarkRecord::new(
            TileType::TELEMETRY,
            tid_b,
            1,
            1,
            MARK_QUARANTINE,
            MARK_SET,
            1,
            1,
        ),
    );
    drop(wb);

    Compactor::compact(&[&in_a], &out_a).unwrap();
    Compactor::compact(&[&in_b], &out_b).unwrap();

    let ra = MmapReader::open(&out_a).unwrap();
    let vis_a = QuerySieve::new(&ra).query_telemetry(0, u64::MAX, None, None);
    assert_eq!(vis_a.len(), 1);
    assert_eq!(vis_a[0].sensor_id, 11);

    let rb = MmapReader::open(&out_b).unwrap();
    let vis_b = QuerySieve::new(&rb).query_telemetry(0, u64::MAX, None, None);
    assert_eq!(vis_b.len(), 1);
    assert_eq!(vis_b[0].sensor_id, 20);
}
