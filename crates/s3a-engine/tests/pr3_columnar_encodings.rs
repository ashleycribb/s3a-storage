use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::columnar::{ColumnDataType, ColumnarLayout, ColumnarTileBuilder, ColumnarTileView};
use s3a_core::{DeletionBitmap, TelemetryRecord, TileType};
use s3a_engine::{
    decode_columnar_telemetry, encode_columnar_telemetry, encode_columnar_telemetry_with_layout,
    read_columnar_row, scan_columnar_telemetry, seal_archive_v2, Compactor, MmapReader,
    SealOptionsV2, TileWriter,
};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "s3a_pr3_col_{}_{}_{}",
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

fn records(n: usize) -> Vec<TelemetryRecord> {
    (0..n)
        .map(|i| TelemetryRecord {
            timestamp: 1_700_000_000 + i as u64,
            sensor_id: 100 + (i % 7) as u32,
            metric_id: 1 + (i % 3) as u32,
            value: i as f64 * 0.5 - 10.0,
            flags: 0xA500 + (i as u64) * 2,
        })
        .collect()
}

fn assert_rec_eq(a: &TelemetryRecord, b: &TelemetryRecord) {
    assert_eq!(a.timestamp, b.timestamp);
    assert_eq!(a.sensor_id, b.sensor_id);
    assert_eq!(a.metric_id, b.metric_id);
    assert_eq!(a.value.to_bits(), b.value.to_bits());
    assert_eq!(a.flags, b.flags);
}

#[test]
fn layout_tags_are_explicit_and_unknown_fails_closed() {
    assert_eq!(ColumnarLayout::LegacyFlat as u8, 0);
    assert_eq!(ColumnarLayout::MiniBlock as u8, 1);
    assert_eq!(ColumnarLayout::FullZip as u8, 2);
    assert_eq!(
        ColumnarLayout::try_from(0u8).unwrap(),
        ColumnarLayout::LegacyFlat
    );
    assert_eq!(
        ColumnarLayout::try_from(1u8).unwrap(),
        ColumnarLayout::MiniBlock
    );
    assert_eq!(
        ColumnarLayout::try_from(2u8).unwrap(),
        ColumnarLayout::FullZip
    );
    assert!(ColumnarLayout::try_from(3u8).is_err());
    assert!(ColumnarLayout::try_from(99u8).is_err());
    assert!(ColumnarLayout::try_from(255u8).is_err());
}

#[test]
fn miniblock_and_fullzip_roundtrip_scan_and_point_lookup() {
    // 200 rows crosses several 64-row mini-blocks.
    let recs = records(200);
    for layout in [ColumnarLayout::MiniBlock, ColumnarLayout::FullZip] {
        let payload = encode_columnar_telemetry_with_layout(&recs, layout);
        let view = ColumnarTileView::parse(&payload).unwrap();
        assert_eq!(view.layout(), layout);
        assert_eq!(view.header.record_count, 200);

        let decoded = decode_columnar_telemetry(&payload).unwrap();
        assert_eq!(decoded.len(), recs.len());
        for (a, b) in decoded.iter().zip(recs.iter()) {
            assert_rec_eq(a, b);
        }

        let scanned = scan_columnar_telemetry(&payload, None).unwrap();
        assert_eq!(scanned.len(), 200);
        assert_eq!(scanned[0].0, 0);
        assert_eq!(scanned[199].0, 199);

        for ordinal in [0u32, 1, 63, 64, 65, 127, 128, 199] {
            let row = read_columnar_row(&payload, ordinal, None)
                .unwrap()
                .expect("row must exist");
            assert_rec_eq(&row, &recs[ordinal as usize]);
        }
        assert!(read_columnar_row(&payload, 200, None).is_err());
        assert!(read_columnar_row(&payload, u32::MAX, None).is_err());
    }
}

#[test]
fn scan_and_point_lookup_respect_deletion_bitmap() {
    let recs = records(20);
    let bm = DeletionBitmap::from_ordinals(7, TileType::COLUMNAR, 20, &[0, 5, 19]).unwrap();
    for layout in [ColumnarLayout::MiniBlock, ColumnarLayout::FullZip] {
        let payload = encode_columnar_telemetry_with_layout(&recs, layout);
        let scanned = scan_columnar_telemetry(&payload, Some(&bm)).unwrap();
        assert_eq!(scanned.len(), 17);
        assert!(scanned.iter().all(|(ord, _)| ![0, 5, 19].contains(ord)));
        assert!(read_columnar_row(&payload, 5, Some(&bm)).unwrap().is_none());
        let row = read_columnar_row(&payload, 6, Some(&bm)).unwrap().unwrap();
        assert_rec_eq(&row, &recs[6]);
    }
}

#[test]
fn generic_wide_columns_roundtrip_both_layouts() {
    let n = 130usize;
    let c_u8: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
    let c_u32: Vec<u32> = (0..n).map(|i| i as u32 * 3).collect();
    let c_u64: Vec<u64> = (0..n).map(|i| 1_000_000 + i as u64).collect();
    let c_f64: Vec<f64> = (0..n).map(|i| i as f64 / 7.0).collect();
    let c_i32: Vec<i32> = (0..n).map(|i| -(i as i32)).collect();

    for layout in [ColumnarLayout::MiniBlock, ColumnarLayout::FullZip] {
        let mut b = ColumnarTileBuilder::new_with_layout(n as u32, 0x1234, layout);
        b.add_column("a", ColumnDataType::UInt8, &c_u8, None, 0.0, 250.0);
        b.add_column("b", ColumnDataType::UInt32, &c_u32, None, 0.0, 387.0);
        b.add_column("c", ColumnDataType::UInt64, &c_u64, None, 0.0, 0.0);
        b.add_column("d", ColumnDataType::Float64, &c_f64, None, 0.0, 0.0);
        b.add_column("e", ColumnDataType::Int32, &c_i32, None, 0.0, 0.0);
        let payload = b.build();
        let view = ColumnarTileView::parse(&payload).unwrap();
        assert_eq!(view.layout(), layout);

        let desc_b = view.find_column("b").unwrap();
        assert_eq!(
            view.read_column_bytes(desc_b).unwrap(),
            bytemuck::cast_slice::<u32, u8>(&c_u32)
        );
        assert!(view.verify_column_hash(desc_b));

        // Point lookup across a mini-block boundary / wide zipped row.
        let row = view.read_row(129).unwrap();
        assert_eq!(row.len(), 5);
        assert_eq!(row[0], &[c_u8[129]]);
        assert_eq!(row[1], bytemuck::bytes_of(&c_u32[129]));
        assert_eq!(row[2], bytemuck::bytes_of(&c_u64[129]));
        assert_eq!(row[3], bytemuck::bytes_of(&c_f64[129]));
        assert_eq!(row[4], bytemuck::bytes_of(&c_i32[129]));
        assert!(view.read_row(130).is_err());
    }
}

#[test]
fn unknown_layout_reserved_flags_and_truncated_directory_fail_closed() {
    let recs = records(200);
    for layout in [ColumnarLayout::MiniBlock, ColumnarLayout::FullZip] {
        let payload = encode_columnar_telemetry_with_layout(&recs, layout);

        // Layout tag lives in header byte 14; reserved flags in byte 15.
        let mut unknown = payload.clone();
        unknown[14] = 99;
        assert!(ColumnarTileView::parse(&unknown).is_err());
        assert!(decode_columnar_telemetry(&unknown).is_err());
        assert!(read_columnar_row(&unknown, 0, None).is_err());

        let mut flags = payload.clone();
        flags[15] = 0x01;
        assert!(ColumnarTileView::parse(&flags).is_err());
        assert!(decode_columnar_telemetry(&flags).is_err());

        // Unknown compression codec must not fall back to raw/other layout.
        let mut codec = payload.clone();
        codec[12] = 7;
        assert!(ColumnarTileView::parse(&codec).is_err());

        // Truncating into the block/row directory or data region fails.
        for cut in [payload.len() / 2, payload.len() - 1] {
            assert!(
                ColumnarTileView::parse(&payload[..cut]).is_err(),
                "truncated {layout:?} payload at {cut} must fail closed"
            );
        }
    }
}

#[test]
fn legacy_tiles_decode_identically() {
    let recs = records(50);
    let payload = encode_columnar_telemetry(&recs);
    assert_eq!(payload[14], 0, "legacy layout tag must stay 0");
    assert_eq!(payload[15], 0, "legacy reserved flags must stay 0");
    let view = ColumnarTileView::parse(&payload).unwrap();
    assert_eq!(view.layout(), ColumnarLayout::LegacyFlat);
    let decoded = decode_columnar_telemetry(&payload).unwrap();
    assert_eq!(decoded.len(), recs.len());
    for (a, b) in decoded.iter().zip(recs.iter()) {
        assert_rec_eq(a, b);
    }
    let row = read_columnar_row(&payload, 49, None).unwrap().unwrap();
    assert_rec_eq(&row, &recs[49]);
}

#[test]
fn archive_write_read_with_deletion_bitmap() {
    let dir = TempDir::new("archive");
    let path = dir.file("col.s3a");
    let recs = records(150);

    let (mini_id, zip_id) = {
        let mut w = TileWriter::create(&path).unwrap();
        let mini_id = w
            .write_columnar_with_layout(&recs, ColumnarLayout::MiniBlock)
            .unwrap();
        let zip_id = w
            .write_columnar_with_layout(&recs, ColumnarLayout::FullZip)
            .unwrap();
        let bm = DeletionBitmap::from_ordinals(mini_id, TileType::COLUMNAR, 150, &[64]).unwrap();
        w.write_deletion_bitmap(&bm).unwrap();
        (mini_id, zip_id)
    };

    let r = MmapReader::open(&path).unwrap();
    r.verify_checksums().unwrap();
    assert!(r.read_columnar_row(mini_id, 64).unwrap().is_none());
    let row = r.read_columnar_row(mini_id, 65).unwrap().unwrap();
    assert_rec_eq(&row, &recs[65]);
    let row = r.read_columnar_row(zip_id, 149).unwrap().unwrap();
    assert_rec_eq(&row, &recs[149]);
    assert_eq!(r.scan_columnar_tile(mini_id).unwrap().len(), 149);
    assert_eq!(r.scan_columnar_tile(zip_id).unwrap().len(), 150);
    assert!(r.read_columnar_row(zip_id, 150).is_err());
    assert!(r.read_columnar_row(999_999, 0).is_err());
}

#[test]
fn compaction_and_sealing_preserve_both_layouts() {
    let dir = TempDir::new("compact_seal");
    let raw = dir.file("raw.s3a");
    let compacted = dir.file("compacted.s3a");
    let sealed = dir.file("sealed.s3a");
    let recs = records(150);

    let (mini_id, _zip_id) = {
        let mut w = TileWriter::create(&raw).unwrap();
        let mini_id = w
            .write_columnar_with_layout(&recs, ColumnarLayout::MiniBlock)
            .unwrap();
        let zip_id = w
            .write_columnar_with_layout(&recs, ColumnarLayout::FullZip)
            .unwrap();
        let bm = DeletionBitmap::from_ordinals(mini_id, TileType::COLUMNAR, 150, &[3]).unwrap();
        w.write_deletion_bitmap(&bm).unwrap();
        (mini_id, zip_id)
    };
    let _ = mini_id;

    let original_payloads: Vec<Vec<u8>> = {
        let r = MmapReader::open(&raw).unwrap();
        (0..r.tile_count() as usize)
            .filter_map(|i| r.get_tile(i))
            .filter(|(h, _)| h.tile_type == TileType::COLUMNAR)
            .map(|(_, p)| p.to_vec())
            .collect()
    };
    assert_eq!(original_payloads.len(), 2);

    Compactor::compact(&[&raw], &compacted).unwrap();
    {
        let r = MmapReader::open(&compacted).unwrap();
        r.verify_checksums().unwrap();
        let mut layouts = Vec::new();
        let mut payloads = Vec::new();
        for i in 0..r.tile_count() as usize {
            let (h, p) = r.get_tile(i).unwrap();
            if h.tile_type == TileType::COLUMNAR {
                layouts.push(ColumnarTileView::parse(p).unwrap().layout());
                payloads.push(p.to_vec());
                let scanned = r.scan_columnar_tile(h.tile_id).unwrap();
                assert!(scanned.len() == 149 || scanned.len() == 150);
            }
        }
        assert!(layouts.contains(&ColumnarLayout::MiniBlock));
        assert!(layouts.contains(&ColumnarLayout::FullZip));
        for orig in &original_payloads {
            assert!(
                payloads.contains(orig),
                "compaction must preserve columnar payload bytes intact"
            );
        }
    }

    seal_archive_v2(&compacted, &sealed, &SealOptionsV2::default()).unwrap();
    let r = MmapReader::open(&sealed).unwrap();
    r.verify_checksums().unwrap();
    let mut layouts = Vec::new();
    for i in 0..r.tile_count() as usize {
        let (h, p) = r.get_tile(i).unwrap();
        if h.tile_type == TileType::COLUMNAR {
            layouts.push(ColumnarTileView::parse(p).unwrap().layout());
            let row = r.read_columnar_row(h.tile_id, 100).unwrap();
            assert!(row.is_some());
        }
    }
    assert!(layouts.contains(&ColumnarLayout::MiniBlock));
    assert!(layouts.contains(&ColumnarLayout::FullZip));
}
