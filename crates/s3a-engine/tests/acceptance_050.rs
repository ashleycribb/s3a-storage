//! Acceptance tests for 050 (s3a-engine): fail-closed columnar readers, queries, and compaction.

use std::path::{Path, PathBuf};

use s3a_core::columnar::{ColumnDataType, ColumnarTileBuilder};
use s3a_core::{HyperTileHeader, TelemetryRecord, TileType};
use s3a_engine::lakehouse::project_columnar_to_arrow;
use s3a_engine::{
    compute_tile_header_crc32, decode_columnar_telemetry, encode_columnar_telemetry, Compactor,
    MmapReader, QuerySieve, TileWriter,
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

fn aligned_copy(bytes: &[u8]) -> Vec<u64> {
    let words = bytes.len().div_ceil(8);
    let mut buf = vec![0u64; words];
    let dst = bytemuck::cast_slice_mut::<u64, u8>(&mut buf);
    dst[..bytes.len()].copy_from_slice(bytes);
    buf
}

fn write_raw_columnar_archive(path: &Path, payload: &[u8], encoding_mode: u16, record_count: u32) {
    let mut writer = TileWriter::create(path).expect("create archive");
    let mut hdr = HyperTileHeader::new(0, TileType::COLUMNAR);
    hdr.record_count = record_count;
    hdr.payload_bytes = payload.len() as u32;
    hdr.encoding.encoding_mode = encoding_mode;
    hdr.data_crc32 = crc32c::crc32c(payload);
    hdr.header_crc32 = compute_tile_header_crc32(&hdr);
    writer
        .write_raw_hyper_tile(&hdr, payload)
        .expect("write_raw_hyper_tile");
}

#[test]
fn unsupported_codecs_rejected() {
    let guard = TempDirGuard::new("acc050_codecs");
    let recs = vec![TelemetryRecord {
        timestamp: 1_700_000_000,
        sensor_id: 11,
        metric_id: 1,
        value: 42.5,
        flags: 0,
    }];
    let valid_payload = encode_columnar_telemetry(&recs);

    for codec in [1u16, 2u16, 3u16, 99u16, 65535u16] {
        let mut words = aligned_copy(&valid_payload);
        let buf = &mut bytemuck::cast_slice_mut::<u64, u8>(&mut words)[..valid_payload.len()];
        buf[12..14].copy_from_slice(&codec.to_le_bytes());

        assert!(
            decode_columnar_telemetry(buf).is_err(),
            "decode_columnar_telemetry must reject codec {}",
            codec
        );
        assert!(
            project_columnar_to_arrow(buf, None).is_err(),
            "project_columnar_to_arrow must reject codec {}",
            codec
        );

        let in_path = guard.path.join(format!("codec_{}.s3a", codec));
        let out_path = guard.path.join(format!("codec_{}_out.s3a", codec));
        write_raw_columnar_archive(&in_path, buf, 0, recs.len() as u32);

        let err = Compactor::compact(&[&in_path], &out_path)
            .expect_err("Compactor::compact must reject unsupported codec");
        assert!(
            err.to_string().starts_with("Compaction refused"),
            "expected 'Compaction refused' without quarantine, got: {}",
            err
        );

        let reader = MmapReader::open(&in_path).unwrap();
        let sieve = QuerySieve::new(&reader);
        assert!(
            sieve
                .try_query_telemetry_with_coords(0, u64::MAX, None, None)
                .is_err(),
            "try_query_telemetry_with_coords must reject unsupported codec {}",
            codec
        );
    }
}

#[test]
fn unsupported_encoding_rejected() {
    let guard = TempDirGuard::new("acc050_enc");
    let recs = vec![TelemetryRecord {
        timestamp: 1_700_000_100,
        sensor_id: 22,
        metric_id: 1,
        value: 99.0,
        flags: 0,
    }];
    let valid_payload = encode_columnar_telemetry(&recs);

    for enc_mode in [1u16, 2u16, 65535u16] {
        let in_path = guard.path.join(format!("enc_{}.s3a", enc_mode));
        let out_path = guard.path.join(format!("enc_{}_out.s3a", enc_mode));
        write_raw_columnar_archive(&in_path, &valid_payload, enc_mode, recs.len() as u32);

        let err = Compactor::compact(&[&in_path], &out_path)
            .expect_err("Compactor::compact must reject unsupported encoding_mode");
        assert!(
            err.to_string().starts_with("Compaction refused"),
            "expected 'Compaction refused', got: {}",
            err
        );

        let reader = MmapReader::open(&in_path).unwrap();
        let sieve = QuerySieve::new(&reader);
        assert!(
            sieve
                .try_query_telemetry_with_coords(0, u64::MAX, None, None)
                .is_err(),
            "try_query_telemetry_with_coords must reject unsupported encoding_mode {}",
            enc_mode
        );
    }
}

#[test]
fn hostile_offsets_return_errors() {
    // Malformed present `flags` column (wrong data_bytes / truncated) must fail decode_columnar_telemetry.
    let mut builder = ColumnarTileBuilder::new(2, TileType::TELEMETRY);
    builder.add_column(
        "timestamp",
        ColumnDataType::UInt64,
        &[10u64, 20],
        None,
        10.0,
        20.0,
    );
    builder.add_column(
        "sensor_id",
        ColumnDataType::UInt32,
        &[1u32, 2],
        None,
        1.0,
        2.0,
    );
    builder.add_column(
        "metric_id",
        ColumnDataType::UInt32,
        &[1u32, 1],
        None,
        1.0,
        1.0,
    );
    builder.add_column(
        "value",
        ColumnDataType::Float64,
        &[1.5f64, 2.5],
        None,
        1.5,
        2.5,
    );
    // Add a flags column with UInt32 instead of UInt64 (8 bytes instead of 16 bytes -> malformed for u64 flags!)
    builder.add_column("flags", ColumnDataType::UInt32, &[1u32, 1], None, 1.0, 1.0);
    let raw = builder.build();
    let words = aligned_copy(&raw);
    let buf = &bytemuck::cast_slice::<u64, u8>(&words)[..raw.len()];

    assert!(
        decode_columnar_telemetry(buf).is_err(),
        "malformed present flags column must return Err instead of silently defaulting"
    );
}

#[test]
fn different_raw_archives_differ() {
    let guard = TempDirGuard::new("acc050_diff");

    let recs_a = vec![
        TelemetryRecord {
            timestamp: 1_700_001_000,
            sensor_id: 101,
            metric_id: 1,
            value: 11.0,
            flags: 0,
        },
        TelemetryRecord {
            timestamp: 1_700_001_001,
            sensor_id: 101,
            metric_id: 1,
            value: 12.0,
            flags: 0,
        },
    ];
    let recs_b = vec![
        TelemetryRecord {
            timestamp: 1_700_002_000,
            sensor_id: 202,
            metric_id: 2,
            value: 21.0,
            flags: 0,
        },
        TelemetryRecord {
            timestamp: 1_700_002_001,
            sensor_id: 202,
            metric_id: 2,
            value: 22.0,
            flags: 0,
        },
        TelemetryRecord {
            timestamp: 1_700_002_002,
            sensor_id: 202,
            metric_id: 2,
            value: 23.0,
            flags: 0,
        },
    ];

    let path_a = guard.path.join("a.s3a");
    let path_b = guard.path.join("b.s3a");
    let out_a = guard.path.join("a_compact.s3a");
    let out_b = guard.path.join("b_compact.s3a");

    write_raw_columnar_archive(&path_a, &encode_columnar_telemetry(&recs_a), 0, 2);
    write_raw_columnar_archive(&path_b, &encode_columnar_telemetry(&recs_b), 0, 3);

    Compactor::compact(&[&path_a], &out_a).unwrap();
    Compactor::compact(&[&path_b], &out_b).unwrap();

    let ra = MmapReader::open(&out_a).unwrap();
    let sa = QuerySieve::new(&ra);
    assert_eq!(
        sa.query_telemetry_with_coords(0, u64::MAX, Some(101), None)
            .len(),
        2
    );
    assert_eq!(
        sa.query_telemetry_with_coords(0, u64::MAX, Some(202), None)
            .len(),
        0
    );

    let rb = MmapReader::open(&out_b).unwrap();
    let sb = QuerySieve::new(&rb);
    assert_eq!(
        sb.query_telemetry_with_coords(0, u64::MAX, Some(202), None)
            .len(),
        3
    );
    assert_eq!(
        sb.query_telemetry_with_coords(0, u64::MAX, Some(101), None)
            .len(),
        0
    );
}
