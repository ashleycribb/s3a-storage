use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use s3a_core::{
    BlobChunkHeader, BlobDescriptor, HyperTileHeader, TileType, FILE_HEADER_SIZE,
    HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE,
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
            "s3a_pr1_blob_{}_{}_{}",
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

#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
struct DocMetaRecord {
    doc_id: u64,
    blob: BlobDescriptor,
}

fn pattern_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i.wrapping_mul(31) % 251) as u8))
        .collect()
}

#[test]
fn structured_scan_skips_blob_tiles_and_lazy_fetch_roundtrips_multichunk() {
    const STRUCTURED_DOC_TYPE: u32 = 64_001;
    let dir = TempDir::new("roundtrip");
    let path = dir.file("docs.s3a");

    let small_blob = pattern_bytes(1024, 0x11);
    let empty_blob = Vec::<u8>::new();
    // > 270 KiB to span 3 Tile 68 chunks (each chunk holds up to 130,520 bytes).
    let large_blob = pattern_bytes(270_000, 0x42);

    let (d_small, d_empty, d_large) = {
        let mut w = TileWriter::create(&path).unwrap();
        let d_small = w.write_blob(&small_blob, 1).unwrap();
        let d_empty = w.write_blob(&empty_blob, 2).unwrap();
        let d_large = w.write_blob(&large_blob, 3).unwrap();

        assert_eq!(d_small.byte_len, small_blob.len() as u64);
        assert_eq!(d_small.total_chunks, 1);
        assert_eq!(d_empty.byte_len, 0);
        assert_eq!(d_empty.total_chunks, 1);
        assert_eq!(d_large.byte_len, large_blob.len() as u64);
        assert!(d_large.total_chunks >= 3);

        let records = [
            DocMetaRecord {
                doc_id: 101,
                blob: d_small,
            },
            DocMetaRecord {
                doc_id: 102,
                blob: d_empty,
            },
            DocMetaRecord {
                doc_id: 103,
                blob: d_large,
            },
        ];
        let payload = cast_slice(&records);
        let mut hdr = HyperTileHeader::new(0, STRUCTURED_DOC_TYPE);
        hdr.record_count = records.len() as u32;
        hdr.payload_bytes = payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(payload);
        w.write_raw_hyper_tile(&hdr, payload).unwrap();

        (d_small, d_empty, d_large)
    };

    // Scan structured tile and lazy-fetch each blob.
    {
        let r = MmapReader::open(&path).unwrap();
        let doc_tiles: Vec<_> = (0..r.tile_count() as usize)
            .filter_map(|i| r.get_tile(i))
            .filter(|(h, _)| h.tile_type == STRUCTURED_DOC_TYPE)
            .collect();
        assert_eq!(doc_tiles.len(), 1);
        let scanned: &[DocMetaRecord] = cast_slice(doc_tiles[0].1);
        assert_eq!(scanned.len(), 3);
        assert_eq!(scanned[0].doc_id, 101);
        assert_eq!(scanned[1].doc_id, 102);
        assert_eq!(scanned[2].doc_id, 103);

        assert_eq!(r.read_blob(&scanned[0].blob).unwrap(), small_blob);
        assert_eq!(r.read_blob(&scanned[1].blob).unwrap(), empty_blob);
        assert_eq!(r.read_blob(&scanned[2].blob).unwrap(), large_blob);
    }

    // Corrupting a Tile 68 blob chunk must NOT break scanning the structured tile!
    let first_blob_tile_idx = {
        let r = MmapReader::open(&path).unwrap();
        (0..r.tile_count() as usize)
            .find(|&i| r.get_tile(i).unwrap().0.tile_type == TileType::BLOB)
            .unwrap()
    };
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        // Flip a byte in the blob payload after the 40-byte BlobChunkHeader.
        let off = (FILE_HEADER_SIZE
            + first_blob_tile_idx * HYPER_TILE_SIZE
            + HYPER_TILE_HEADER_SIZE
            + 44) as u64;
        f.seek(SeekFrom::Start(off)).unwrap();
        let mut b = [0u8; 1];
        f.read_exact(&mut b).unwrap();
        b[0] ^= 0xFF;
        f.seek(SeekFrom::Start(off)).unwrap();
        f.write_all(&b).unwrap();
        f.sync_all().unwrap();
    }

    let r = MmapReader::open(&path).unwrap();
    let doc_idx = (0..r.tile_count() as usize)
        .find(|&i| r.try_get_tile_unverified(i).unwrap().0.tile_type == STRUCTURED_DOC_TYPE)
        .unwrap();
    // Structured tile scan succeeds without touching corrupted Tile 68.
    let (_h, p) = r.try_get_tile(doc_idx).unwrap();
    let scanned: &[DocMetaRecord] = cast_slice(p);
    assert_eq!(scanned[0].blob, d_small);
    assert_eq!(scanned[1].blob, d_empty);
    assert_eq!(scanned[2].blob, d_large);
    // Fetching the corrupted blob fails closed.
    assert!(r.read_blob(&d_small).is_err());
}

#[test]
fn corrupted_missing_or_invalid_descriptor_fails_closed() {
    let dir = TempDir::new("fail_closed");
    let path = dir.file("blobs.s3a");

    let blob_a = pattern_bytes(140_000, 0x31); // 2 chunks
    let desc_a = {
        let mut w = TileWriter::create(&path).unwrap();
        w.write_blob(&blob_a, 7).unwrap()
    };

    let r = MmapReader::open(&path).unwrap();
    assert_eq!(r.read_blob(&desc_a).unwrap(), blob_a);

    // 1. Dangling descriptor (non-existent blob_key) -> Err (never silent empty bytes)
    let mut missing_desc = desc_a;
    missing_desc.blob_key[0] ^= 0xFF;
    assert!(r.read_blob(&missing_desc).is_err());

    // 2. Wrong byte_len -> Err
    let mut bad_len = desc_a;
    bad_len.byte_len += 1;
    assert!(r.read_blob(&bad_len).is_err());

    // 3. Unknown flags -> Err
    let mut bad_flags = desc_a;
    bad_flags.flags = 1;
    assert!(r.read_blob(&bad_flags).is_err());

    // 4. Zero total_chunks -> Err
    let mut zero_chunks = desc_a;
    zero_chunks.total_chunks = 0;
    assert!(r.read_blob(&zero_chunks).is_err());
    drop(r);

    // 5. Truncated / missing chunk (build archive with only chunk 0 of a 2-chunk blob)
    let partial_path = dir.file("partial_chunk.s3a");
    {
        let src = MmapReader::open(&path).unwrap();
        let (h0, p0) = src.get_tile(0).unwrap();
        let mut w = TileWriter::create(&partial_path).unwrap();
        let mut new_h = *h0;
        new_h.tile_id = 0;
        new_h.file_uuid = [0, 0];
        new_h.header_crc32 = 0;
        w.write_raw_hyper_tile(&new_h, p0).unwrap();
    }
    let r_partial = MmapReader::open(&partial_path).unwrap();
    assert!(
        r_partial.read_blob(&desc_a).is_err(),
        "missing chunk 1 must fail closed"
    );
}

#[test]
fn sealed_and_compacted_archives_preserve_blobs() {
    let dir = TempDir::new("seal_compact");
    let raw_path = dir.file("raw.s3a");
    let compacted_path = dir.file("compacted.s3a");
    let sealed_path = dir.file("sealed.s3a");

    let blob_1 = pattern_bytes(150_000, 0x55);
    let blob_2 = pattern_bytes(2_048, 0x77);

    let (desc_1, desc_2) = {
        let mut w = TileWriter::create(&raw_path).unwrap();
        let d1 = w.write_blob(&blob_1, 10).unwrap();
        let d2 = w.write_blob(&blob_2, 11).unwrap();
        (d1, d2)
    };

    // Compact
    Compactor::compact(&[&raw_path], &compacted_path).unwrap();
    {
        let rc = MmapReader::open(&compacted_path).unwrap();
        rc.verify_checksums().unwrap();
        assert_eq!(rc.read_blob(&desc_1).unwrap(), blob_1);
        assert_eq!(rc.read_blob(&desc_2).unwrap(), blob_2);
    }

    // Seal
    seal_archive_v2(&compacted_path, &sealed_path, &SealOptionsV2::default()).unwrap();
    {
        let rs = MmapReader::open(&sealed_path).unwrap();
        rs.verify_checksums().unwrap();
        assert_eq!(rs.read_blob(&desc_1).unwrap(), blob_1);
        assert_eq!(rs.read_blob(&desc_2).unwrap(), blob_2);
    }
}

#[test]
fn duplicate_identical_blob_succeeds_across_writes_and_compaction() {
    let dir = TempDir::new("dup_identical");
    let same_archive = dir.file("same.s3a");
    let in1 = dir.file("in1.s3a");
    let in2 = dir.file("in2.s3a");
    let compacted = dir.file("compacted.s3a");

    let blob = pattern_bytes(140_000, 0x61); // 2 chunks

    // 1. Write the same blob twice into one archive.
    let (d1, d2) = {
        let mut w = TileWriter::create(&same_archive).unwrap();
        let d1 = w.write_blob(&blob, 1).unwrap();
        let d2 = w.write_blob(&blob, 1).unwrap();
        assert_eq!(d1, d2);
        (d1, d2)
    };
    {
        let r = MmapReader::open(&same_archive).unwrap();
        assert_eq!(r.read_blob(&d1).unwrap(), blob);
        assert_eq!(r.read_blob(&d2).unwrap(), blob);
    }

    // 2. Write the same blob into two archives and compact them together.
    {
        let mut w1 = TileWriter::create(&in1).unwrap();
        w1.write_blob(&blob, 1).unwrap();
        let mut w2 = TileWriter::create(&in2).unwrap();
        w2.write_blob(&blob, 1).unwrap();
    }
    Compactor::compact(&[&in1, &in2], &compacted).unwrap();
    let rc = MmapReader::open(&compacted).unwrap();
    rc.verify_checksums().unwrap();
    assert_eq!(rc.read_blob(&d1).unwrap(), blob);
}

#[test]
fn conflicting_duplicate_blob_chunk_fails_closed() {
    let dir = TempDir::new("dup_conflict");
    let path = dir.file("conflict.s3a");

    let data_a = pattern_bytes(64, 0x22);
    let data_b = pattern_bytes(64, 0x99);

    let desc = {
        let mut w = TileWriter::create(&path).unwrap();
        let desc = w.write_blob(&data_a, 1).unwrap();

        // Append a second valid Tile 68 chunk with the same (blob_key, chunk_index=0)
        // but conflicting payload bytes.
        let chunk_hdr = BlobChunkHeader {
            blob_key: desc.blob_key,
            chunk_index: 0,
            total_chunks: 1,
        };
        let mut payload = Vec::with_capacity(BlobChunkHeader::SIZE + data_b.len());
        payload.extend_from_slice(bytes_of(&chunk_hdr));
        payload.extend_from_slice(&data_b);

        let mut tile_hdr = HyperTileHeader::new(0, TileType::BLOB);
        tile_hdr.record_count = 1;
        tile_hdr.payload_bytes = payload.len() as u32;
        tile_hdr.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&tile_hdr, &payload).unwrap();

        desc
    };

    let r = MmapReader::open(&path).unwrap();
    r.verify_checksums().unwrap();
    let err = r
        .read_blob(&desc)
        .expect_err("conflicting duplicate chunk must fail closed");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}
