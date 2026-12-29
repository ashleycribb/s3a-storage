use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::bytes_of;
use s3a_core::erasure::{ErasureReason, ErasureRecord};
use s3a_core::registry::{
    with_global_registry_mut, TileLifecycle, TileTypeDescriptor, TileTypeFlags,
};
use s3a_core::{
    HyperTileHeader, TileType, ADDON_WEARABLE, FILE_HEADER_SIZE, HYPER_TILE_HEADER_SIZE,
    HYPER_TILE_SIZE,
};
use s3a_engine::{compute_tile_header_crc32, Compactor, MmapReader, TileWriter};
use sha2::{Digest, Sha256};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("s3a_053_{}_{}_{}", prefix, std::process::id(), id));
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

fn pattern_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i.wrapping_mul(37) % 251) as u8))
        .collect()
}

fn register_if_absent(desc: TileTypeDescriptor) {
    with_global_registry_mut(|reg| {
        if reg.get(desc.tile_type).is_none() {
            reg.register(desc).unwrap();
        }
    });
}

#[test]
fn copy_through_preserves_lifecycle_tiles() {
    const TILE_DEPR: u32 = 61_001;
    const TILE_RET: u32 = 61_002;
    const TILE_FUTURE_LAYOUT: u32 = 61_003;
    const TILE_OLD_LAYOUT: u32 = 61_004;

    let dir = TempDir::new("lifecycle");
    let input = dir.file("input.s3a");
    let output = dir.file("output.s3a");

    let p_depr = pattern_bytes(64, 0x11);
    let p_ret = pattern_bytes(96, 0x22);
    let p_fut = pattern_bytes(128, 0x33);
    let p_old = pattern_bytes(48, 0x44);

    // Write tiles while their type IDs are still unregistered.
    let mut orig_headers = Vec::new();
    {
        let mut w = TileWriter::create(&input).unwrap();
        for (tile_type, layout_ver, enc_mode, payload) in [
            (TILE_DEPR, 1u32, 3u16, &p_depr),
            (TILE_RET, 2u32, 5u16, &p_ret),
            (TILE_FUTURE_LAYOUT, 9u32, 7u16, &p_fut),
            (TILE_OLD_LAYOUT, 1u32, 9u16, &p_old),
        ] {
            let mut h = HyperTileHeader::new(0, tile_type);
            h.record_layout_version = layout_ver;
            h.encoding.encoding_mode = enc_mode;
            h.record_count = 1;
            h.payload_bytes = payload.len() as u32;
            h.data_crc32 = crc32c::crc32c(payload);
            w.write_raw_hyper_tile(&h, payload).unwrap();
        }
        drop(w);
        let r = MmapReader::open(&input).unwrap();
        for i in 0..r.tile_count() as usize {
            let (h, _) = r.get_tile(i).unwrap();
            orig_headers.push(*h);
        }
    }

    // Now register those types as deprecated, retired, and active with narrower layout bounds.
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_DEPR,
        name: "test_053_deprecated",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Deprecated,
        required_addon: None,
        record_size: 64,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_RET,
        name: "test_053_retired",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Retired,
        required_addon: None,
        record_size: 96,
        current_layout_version: 2,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_FUTURE_LAYOUT,
        name: "test_053_future_layout",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Active,
        required_addon: None,
        record_size: 128,
        current_layout_version: 2,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_OLD_LAYOUT,
        name: "test_053_old_layout",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Active,
        required_addon: None,
        record_size: 48,
        current_layout_version: 3,
        min_supported_layout_version: 2,
        flags: TileTypeFlags::NONE,
    });

    Compactor::compact(&[&input], &output).unwrap();

    let r = MmapReader::open(&output).unwrap();
    r.verify_checksums().unwrap();
    let out_tiles: Vec<_> = (0..r.tile_count() as usize)
        .filter_map(|i| r.get_tile(i))
        .filter(|(h, _)| h.tile_type != TileType::SCHEMA)
        .collect();
    assert_eq!(out_tiles.len(), 4);

    let expected = [
        (TILE_DEPR, 1u32, 3u16, p_depr),
        (TILE_RET, 2u32, 5u16, p_ret),
        (TILE_FUTURE_LAYOUT, 9u32, 7u16, p_fut),
        (TILE_OLD_LAYOUT, 1u32, 9u16, p_old),
    ];

    for (idx, (exp_type, exp_ver, exp_enc_mode, exp_payload)) in expected.iter().enumerate() {
        let (out_h, out_p) = out_tiles[idx];
        let in_h = orig_headers
            .iter()
            .find(|h| h.tile_type == *exp_type)
            .unwrap();
        assert_eq!(out_h.tile_type, *exp_type);
        assert_eq!(out_h.record_layout_version, *exp_ver);
        assert_eq!(out_h.encoding.encoding_mode, *exp_enc_mode);
        assert_eq!(out_h.payload_bytes as usize, exp_payload.len());
        assert_eq!(out_h.data_crc32, in_h.data_crc32);
        assert_eq!(out_p, exp_payload.as_slice());
        // §7.2 relocation fields: file_uuid matches the compacted output, tile_index is sequential.
        assert_eq!(out_h.file_uuid, r.file_uuid());
        assert_eq!(out_h.tile_index, idx as u32);
    }
}

#[test]
fn copy_through_different_archives_differ() {
    const TILE_UNKNOWN_A: u32 = 61_005;
    const TILE_REG_DEPR_B: u32 = 61_006;

    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_REG_DEPR_B,
        name: "test_053_diff_depr",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Deprecated,
        required_addon: None,
        record_size: 32,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });

    let dir = TempDir::new("diff");
    let in1 = dir.file("in1.s3a");
    let in2 = dir.file("in2.s3a");
    let out1 = dir.file("out1.s3a");
    let out2 = dir.file("out2.s3a");

    let p1_a = pattern_bytes(80, 0xA1);
    let p2_a = pattern_bytes(80, 0x5B);
    let p1_b = pattern_bytes(32, 0x19);
    let p2_b = pattern_bytes(32, 0xC4);

    // Write TILE_REG_DEPR_B as an unregistered tile first? No, it's already registered as Deprecated,
    // so let's use another unique unregistered type for the second copy-through tile, OR register after writing.
    // Using a dedicated unregistered-at-write type lets us test both unknown and registered-after-write.
    const TILE_REG_AFTER: u32 = 61_007;
    {
        let mut w1 = TileWriter::create(&in1).unwrap();
        let mut h1 = HyperTileHeader::new(0, TILE_UNKNOWN_A);
        h1.payload_bytes = p1_a.len() as u32;
        h1.data_crc32 = crc32c::crc32c(&p1_a);
        w1.write_raw_hyper_tile(&h1, &p1_a).unwrap();

        let mut h1b = HyperTileHeader::new(0, TILE_REG_AFTER);
        h1b.payload_bytes = p1_b.len() as u32;
        h1b.data_crc32 = crc32c::crc32c(&p1_b);
        w1.write_raw_hyper_tile(&h1b, &p1_b).unwrap();
    }
    {
        let mut w2 = TileWriter::create(&in2).unwrap();
        let mut h2 = HyperTileHeader::new(0, TILE_UNKNOWN_A);
        h2.payload_bytes = p2_a.len() as u32;
        h2.data_crc32 = crc32c::crc32c(&p2_a);
        w2.write_raw_hyper_tile(&h2, &p2_a).unwrap();

        let mut h2b = HyperTileHeader::new(0, TILE_REG_AFTER);
        h2b.payload_bytes = p2_b.len() as u32;
        h2b.data_crc32 = crc32c::crc32c(&p2_b);
        w2.write_raw_hyper_tile(&h2b, &p2_b).unwrap();
    }

    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_REG_AFTER,
        name: "test_053_diff_reg_after",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Deprecated,
        required_addon: None,
        record_size: 32,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });

    Compactor::compact(&[&in1], &out1).unwrap();
    Compactor::compact(&[&in2], &out2).unwrap();

    let r1 = MmapReader::open(&out1).unwrap();
    let r2 = MmapReader::open(&out2).unwrap();
    r1.verify_checksums().unwrap();
    r2.verify_checksums().unwrap();

    let (_, o1_a) = r1.get_tile(0).unwrap();
    let (_, o1_b) = r1.get_tile(1).unwrap();
    let (_, o2_a) = r2.get_tile(0).unwrap();
    let (_, o2_b) = r2.get_tile(1).unwrap();

    assert_eq!(o1_a, p1_a.as_slice());
    assert_eq!(o1_b, p1_b.as_slice());
    assert_eq!(o2_a, p2_a.as_slice());
    assert_eq!(o2_b, p2_b.as_slice());
    assert_ne!(o1_a, o2_a);
    assert_ne!(o1_b, o2_b);
}

#[test]
fn normal_writes_still_reject() {
    const TILE_DEPR: u32 = 61_011;
    const TILE_RET: u32 = 61_012;
    const TILE_FUT: u32 = 61_013;

    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_DEPR,
        name: "test_053_nw_depr",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Deprecated,
        required_addon: None,
        record_size: 32,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_RET,
        name: "test_053_nw_ret",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Retired,
        required_addon: None,
        record_size: 32,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_FUT,
        name: "test_053_nw_fut",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Active,
        required_addon: None,
        record_size: 32,
        current_layout_version: 2,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });

    let dir = TempDir::new("normal_reject");
    let path = dir.file("norm.s3a");
    let mut w = TileWriter::create(&path).unwrap();
    let payload = [0xABu8; 32];

    for (tile_type, layout_ver) in [(TILE_DEPR, 1u32), (TILE_RET, 1u32), (TILE_FUT, 9u32)] {
        let mut h = HyperTileHeader::new(0, tile_type);
        h.record_layout_version = layout_ver;
        h.payload_bytes = payload.len() as u32;
        h.data_crc32 = crc32c::crc32c(&payload);
        assert!(
            w.write_raw_hyper_tile(&h, &payload).is_err(),
            "write_raw_hyper_tile must reject tile_type {} layout {}",
            tile_type,
            layout_ver
        );
    }

    assert!(w.write_hyper_tile(TILE_DEPR, &payload, None, None).is_err());
    assert!(w.write_hyper_tile(TILE_RET, &payload, None, None).is_err());
}

#[test]
fn copy_through_rejects_corruption() {
    const TILE_CORRUPT_DATA: u32 = 61_015;
    const TILE_CORRUPT_HDR: u32 = 61_016;

    let dir = TempDir::new("corrupt");

    // 1. Corrupt payload byte
    let in_data = dir.file("corrupt_data.s3a");
    let out_data = dir.file("out_data.s3a");
    {
        let mut w = TileWriter::create(&in_data).unwrap();
        let payload = pattern_bytes(64, 0x55);
        let mut h = HyperTileHeader::new(0, TILE_CORRUPT_DATA);
        h.payload_bytes = payload.len() as u32;
        h.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&h, &payload).unwrap();
    }
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&in_data)
            .unwrap();
        let payload_offset = (FILE_HEADER_SIZE + HYPER_TILE_HEADER_SIZE) as u64;
        f.seek(SeekFrom::Start(payload_offset)).unwrap();
        let mut byte = [0u8; 1];
        f.read_exact(&mut byte).unwrap();
        byte[0] ^= 0xFF;
        f.seek(SeekFrom::Start(payload_offset)).unwrap();
        f.write_all(&byte).unwrap();
        f.sync_all().unwrap();
    }
    assert!(
        Compactor::compact(&[&in_data], &out_data).is_err(),
        "corrupted copy-through payload must fail compaction"
    );

    // 2. Corrupt header byte (flags field inside tile header without updating header_crc32)
    let in_hdr = dir.file("corrupt_hdr.s3a");
    let out_hdr = dir.file("out_hdr.s3a");
    {
        let mut w = TileWriter::create(&in_hdr).unwrap();
        let payload = pattern_bytes(64, 0x66);
        let mut h = HyperTileHeader::new(0, TILE_CORRUPT_HDR);
        h.payload_bytes = payload.len() as u32;
        h.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&h, &payload).unwrap();
    }
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&in_hdr)
            .unwrap();
        // Offset 0..HYPER_TILE_SIZE after FILE_HEADER_SIZE; byte +16 is inside HyperTileHeader.
        let hdr_offset = FILE_HEADER_SIZE as u64 + 16;
        f.seek(SeekFrom::Start(hdr_offset)).unwrap();
        let mut byte = [0u8; 1];
        f.read_exact(&mut byte).unwrap();
        byte[0] ^= 0xFF;
        f.seek(SeekFrom::Start(hdr_offset)).unwrap();
        f.write_all(&byte).unwrap();
        f.sync_all().unwrap();
    }
    assert!(
        Compactor::compact(&[&in_hdr], &out_hdr).is_err(),
        "corrupted copy-through header must fail compaction"
    );
}

#[test]
fn copy_through_keeps_capability_and_erasure() {
    const TILE_ADDON: u32 = 61_021;
    const TILE_RESERVED: u32 = 61_022;
    const TILE_ERASE_TARGET: u32 = 61_023;

    let dir = TempDir::new("cap_erasure");

    // Part A: missing addon is still refused
    let in_addon = dir.file("in_addon.s3a");
    let out_addon = dir.file("out_addon.s3a");
    {
        let mut w = TileWriter::create(&in_addon).unwrap();
        let payload = pattern_bytes(64, 0x71);
        let mut h = HyperTileHeader::new(0, TILE_ADDON);
        h.payload_bytes = payload.len() as u32;
        h.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&h, &payload).unwrap();
    }
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_ADDON,
        name: "test_053_missing_addon",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Deprecated,
        required_addon: Some(ADDON_WEARABLE),
        record_size: 64,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    assert!(
        Compactor::compact(&[&in_addon], &out_addon).is_err(),
        "copy-through tile requiring missing addon must be refused"
    );

    // Part B: reserved tile type is still refused
    let in_res = dir.file("in_reserved.s3a");
    let out_res = dir.file("out_reserved.s3a");
    {
        let mut w = TileWriter::create(&in_res).unwrap();
        let payload = pattern_bytes(64, 0x72);
        let mut h = HyperTileHeader::new(0, TILE_RESERVED);
        h.payload_bytes = payload.len() as u32;
        h.data_crc32 = crc32c::crc32c(&payload);
        w.write_raw_hyper_tile(&h, &payload).unwrap();
    }
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_RESERVED,
        name: "test_053_reserved",
        owner_pack: "test_053",
        lifecycle: TileLifecycle::Active,
        required_addon: None,
        record_size: 64,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::RESERVED,
    });
    assert!(
        Compactor::compact(&[&in_res], &out_res).is_err(),
        "reserved copy-through tile must be refused"
    );

    // Part C: explicit erasure targeting a copied record zeroes only that record and produces valid CRCs
    let in_erase = dir.file("in_erase.s3a");
    let out_erase = dir.file("out_erase.s3a");
    let rec0 = [0xAAu8; 32];
    let rec1 = [0xBBu8; 32];
    let mut combined = Vec::with_capacity(64);
    combined.extend_from_slice(&rec0);
    combined.extend_from_slice(&rec1);

    {
        let mut w = TileWriter::create(&in_erase).unwrap();
        let mut h = HyperTileHeader::new(0, TILE_ERASE_TARGET);
        h.record_count = 2;
        h.payload_bytes = combined.len() as u32;
        h.data_crc32 = crc32c::crc32c(&combined);
        let target_tile_id = w.write_raw_hyper_tile(&h, &combined).unwrap();

        let rec0_hash: [u8; 32] = Sha256::digest(&rec0).into();
        let erasure = ErasureRecord::new(
            rec0_hash,
            TILE_ERASE_TARGET,
            target_tile_id,
            0,
            ErasureReason::Withdrawal,
            1,
            1000,
            1001,
            [0u8; 32],
        );
        let er_bytes = bytes_of(&erasure);
        let mut eh = HyperTileHeader::new(0, TileType::ERASURE);
        eh.record_count = 1;
        eh.payload_bytes = er_bytes.len() as u32;
        eh.data_crc32 = crc32c::crc32c(er_bytes);
        w.write_raw_hyper_tile(&eh, er_bytes).unwrap();
    }

    Compactor::compact(&[&in_erase], &out_erase).unwrap();

    let r = MmapReader::open(&out_erase).unwrap();
    r.verify_checksums().unwrap();
    let found: Vec<_> = (0..r.tile_count() as usize)
        .filter_map(|i| r.get_tile(i))
        .filter(|(h, _)| h.tile_type == TILE_ERASE_TARGET)
        .collect();
    assert_eq!(found.len(), 1);
    let (out_h, out_p) = found[0];
    assert_eq!(out_p.len(), 64);
    assert_eq!(&out_p[..32], &[0u8; 32], "erased record 0 must be zeroed");
    assert_eq!(
        &out_p[32..64],
        &rec1,
        "non-erased record 1 must remain intact"
    );
    assert_eq!(out_h.data_crc32, crc32c::crc32c(out_p));
    assert_eq!(out_h.header_crc32, compute_tile_header_crc32(&out_h));
    assert!(HYPER_TILE_SIZE >= HYPER_TILE_HEADER_SIZE + out_p.len());
}
