//! Acceptance tests for 050 (s3a-core): fail-closed columnar parser.

use bytemuck::bytes_of;
use s3a_core::columnar::{
    ColumnDataType, ColumnDescriptor, ColumnarTileBuilder, ColumnarTileHeader, ColumnarTileView,
};
use s3a_core::TileType;

fn aligned_copy(bytes: &[u8]) -> Vec<u64> {
    let words = bytes.len().div_ceil(8);
    let mut buf = vec![0u64; words];
    let dst = bytemuck::cast_slice_mut::<u64, u8>(&mut buf);
    dst[..bytes.len()].copy_from_slice(bytes);
    buf
}

fn as_bytes(words: &[u64], len: usize) -> &[u8] {
    &bytemuck::cast_slice::<u64, u8>(words)[..len]
}

fn as_bytes_mut(words: &mut [u64], len: usize) -> &mut [u8] {
    &mut bytemuck::cast_slice_mut::<u64, u8>(words)[..len]
}

#[test]
fn unsupported_codecs_rejected() {
    for record_count in [0u32, 3u32] {
        let mut builder = ColumnarTileBuilder::new(record_count, TileType::TELEMETRY);
        let vals: Vec<u64> = (0..record_count as u64).map(|i| 100 + i).collect();
        builder.add_column("timestamp", ColumnDataType::UInt64, &vals, None, 0.0, 1.0);
        let raw = builder.build();

        for codec in [1u16, 2u16, 3u16, 99u16, 65535u16] {
            let mut words = aligned_copy(&raw);
            let buf = as_bytes_mut(&mut words, raw.len());
            // compression_codec is at offset 12..14 in ColumnarTileHeader
            buf[12..14].copy_from_slice(&codec.to_le_bytes());

            let err = match ColumnarTileView::parse(buf) {
                Ok(_) => panic!(
                    "codec {} (record_count={}) must be rejected",
                    codec, record_count
                ),
                Err(e) => e,
            };
            assert_eq!(
                err.kind(),
                std::io::ErrorKind::Unsupported,
                "expected Unsupported for codec {}, got {:?}: {}",
                codec,
                err.kind(),
                err
            );
        }
    }
}

#[test]
fn hostile_offsets_return_errors() {
    let mut builder = ColumnarTileBuilder::new(3, TileType::TELEMETRY);
    builder.add_column(
        "timestamp",
        ColumnDataType::UInt64,
        &[1u64, 2, 3],
        None,
        1.0,
        3.0,
    );
    let valid_raw = builder.build();

    // 1. Misaligned descriptor offset (33 instead of 32) -> must not panic!
    {
        let mut padded = vec![0u8; valid_raw.len() + 16];
        padded[..ColumnarTileHeader::SIZE].copy_from_slice(&valid_raw[..ColumnarTileHeader::SIZE]);
        padded[ColumnarTileHeader::SIZE + 1..valid_raw.len() + 1]
            .copy_from_slice(&valid_raw[ColumnarTileHeader::SIZE..]);
        let mut words = aligned_copy(&padded);
        let buf = as_bytes_mut(&mut words, padded.len());
        buf[16..20].copy_from_slice(&33u32.to_le_bytes());
        let res = std::panic::catch_unwind(|| ColumnarTileView::parse(buf).is_err());
        assert_eq!(
            res.ok(),
            Some(true),
            "misaligned descriptor offset must return Err without panic"
        );
    }

    // 2. Descriptor offset inside header (16 < 32)
    {
        let mut words = aligned_copy(&valid_raw);
        let buf = as_bytes_mut(&mut words, valid_raw.len());
        buf[16..20].copy_from_slice(&16u32.to_le_bytes());
        assert!(ColumnarTileView::parse(buf).is_err());
    }

    // 3. Offsets near u32::MAX
    {
        let mut words = aligned_copy(&valid_raw);
        let buf = as_bytes_mut(&mut words, valid_raw.len());
        buf[16..20].copy_from_slice(&(u32::MAX - 4).to_le_bytes());
        assert!(ColumnarTileView::parse(buf).is_err());
    }

    // 4. Truncated data
    {
        let truncated_len = valid_raw.len() - 8;
        let words = aligned_copy(&valid_raw[..truncated_len]);
        let buf = as_bytes(&words, truncated_len);
        assert!(ColumnarTileView::parse(buf).is_err());
    }

    // 5. Short and long column data_bytes
    for bad_bytes in [8u32, 32u32] {
        let mut words = aligned_copy(&valid_raw);
        let buf = as_bytes_mut(&mut words, valid_raw.len());
        // data_bytes is at descriptor offset 40..44 -> 32 + 40 = 72..76
        buf[72..76].copy_from_slice(&bad_bytes.to_le_bytes());
        assert!(
            ColumnarTileView::parse(buf).is_err(),
            "bad data_bytes {} must fail",
            bad_bytes
        );
    }

    // 6. Bad null-bitmap offset (out of bounds)
    {
        let mut words = aligned_copy(&valid_raw);
        let buf = as_bytes_mut(&mut words, valid_raw.len());
        // null_bitmap_offset is at descriptor offset 44..48 -> 32 + 44 = 76..80
        buf[76..80].copy_from_slice(&(valid_raw.len() as u32 + 100).to_le_bytes());
        assert!(ColumnarTileView::parse(buf).is_err());
    }

    // 7. Unknown data_type (99)
    {
        let mut words = aligned_copy(&valid_raw);
        let buf = as_bytes_mut(&mut words, valid_raw.len());
        // data_type is at descriptor offset 32..34 -> 32 + 32 = 64..66
        buf[64..66].copy_from_slice(&99u16.to_le_bytes());
        assert!(ColumnarTileView::parse(buf).is_err());
    }

    // 8. Huge record_count (u32::MAX)
    {
        let mut words = aligned_copy(&valid_raw);
        let buf = as_bytes_mut(&mut words, valid_raw.len());
        // record_count is at header offset 8..12
        buf[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(ColumnarTileView::parse(buf).is_err());
    }
}

#[test]
fn different_raw_archives_differ() {
    let mut b1 = ColumnarTileBuilder::new(2, TileType::TELEMETRY);
    b1.add_column(
        "timestamp",
        ColumnDataType::UInt64,
        &[10u64, 20],
        Some(&[true, false]),
        10.0,
        20.0,
    );
    let raw1 = b1.build();
    let w1 = aligned_copy(&raw1);
    let v1 = ColumnarTileView::parse(as_bytes(&w1, raw1.len())).expect("valid raw1");
    assert_eq!(
        v1.read_column_slice::<u64>(&v1.descriptors[0]).unwrap(),
        &[10, 20]
    );
    assert!(v1.is_valid(&v1.descriptors[0], 0));
    assert!(!v1.is_valid(&v1.descriptors[0], 1));

    let mut b2 = ColumnarTileBuilder::new(3, TileType::TELEMETRY);
    b2.add_column(
        "timestamp",
        ColumnDataType::UInt64,
        &[30u64, 40, 50],
        Some(&[false, true, true]),
        30.0,
        50.0,
    );
    let raw2 = b2.build();
    let w2 = aligned_copy(&raw2);
    let v2 = ColumnarTileView::parse(as_bytes(&w2, raw2.len())).expect("valid raw2");
    assert_eq!(
        v2.read_column_slice::<u64>(&v2.descriptors[0]).unwrap(),
        &[30, 40, 50]
    );
    assert!(!v2.is_valid(&v2.descriptors[0], 0));
    assert!(v2.is_valid(&v2.descriptors[0], 1));

    // Also verify valid empty builder output passes.
    let b_empty = ColumnarTileBuilder::new(0, TileType::TELEMETRY);
    let raw_empty = b_empty.build();
    let w_empty = aligned_copy(&raw_empty);
    let v_empty = ColumnarTileView::parse(as_bytes(&w_empty, raw_empty.len())).expect("empty raw");
    assert_eq!(v_empty.header.record_count, 0);

    // Unused import guard for bytes_of / ColumnDescriptor
    let _ = bytes_of(&ColumnDescriptor::new("x", ColumnDataType::UInt8, false));
}
