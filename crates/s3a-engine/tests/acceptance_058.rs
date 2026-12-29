use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::registry::{
    with_global_registry_mut, TileLifecycle, TileTypeDescriptor, TileTypeFlags,
};
use s3a_core::{HyperTileHeader, TelemetryRecord, TileType, ADDON_EDU};
use s3a_engine::{MmapReader, TileFusionEngine, TileWriter};

static NEXT_DIR_ID: AtomicU64 = AtomicU64::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_DIR_ID.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "s3a_058_{}_{}_{}",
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

fn pattern_bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add((i.wrapping_mul(41) % 251) as u8))
        .collect()
}

fn register_if_absent(desc: TileTypeDescriptor) {
    with_global_registry_mut(|reg| {
        if reg.get(desc.tile_type).is_none() {
            reg.register(desc).unwrap();
        }
    });
}

fn telemetry_rec(sensor_id: u32, timestamp: u64, value: f64) -> TelemetryRecord {
    TelemetryRecord {
        sensor_id,
        metric_id: 1,
        timestamp,
        value,
        flags: 0,
    }
}

#[test]
fn fusion_preserves_addon_mask_and_pack_passthrough_tile() {
    // Tile 12 belongs to ADDON_EDU (registered in core/pack descriptor table).
    const PACK_PASSTHROUGH_TYPE: u32 = 12;

    let dir = TempDir::new("addon_mask");

    for (tag, seed) in [("run1", 0x21u8), ("run2", 0x87u8)] {
        let in1 = dir.file(&format!("{tag}_in1.s3a"));
        let in2 = dir.file(&format!("{tag}_in2.s3a"));
        let out = dir.file(&format!("{tag}_out.s3a"));

        let pack_payload = pattern_bytes(80, seed);
        let orig_crc = crc32c::crc32c(&pack_payload);

        {
            let mut w1 = TileWriter::create(&in1).unwrap();
            w1.enable_addon(ADDON_EDU).unwrap();
            w1.write_hyper_tile(
                TileType::TELEMETRY,
                &[telemetry_rec(1, 100, 1.5)],
                Some(&[100]),
                None,
            )
            .unwrap();

            let mut ph = HyperTileHeader::new(0, PACK_PASSTHROUGH_TYPE);
            ph.record_layout_version = 1;
            ph.record_count = 1;
            ph.payload_bytes = pack_payload.len() as u32;
            ph.data_crc32 = orig_crc;
            w1.write_raw_hyper_tile(&ph, &pack_payload).unwrap();
        }

        {
            let mut w2 = TileWriter::create(&in2).unwrap();
            w2.write_hyper_tile(
                TileType::TELEMETRY,
                &[telemetry_rec(2, 200, 2.5)],
                Some(&[200]),
                None,
            )
            .unwrap();
        }

        TileFusionEngine::fuse_telemetry_tiles(&[&in1, &in2], &out).unwrap();

        let r = MmapReader::open(&out).unwrap();
        r.verify_checksums().unwrap();
        assert_ne!(
            r.addon_mask() & ADDON_EDU,
            0,
            "fused output must preserve ADDON_EDU bit"
        );

        let found: Vec<_> = (0..r.tile_count() as usize)
            .filter_map(|i| r.get_tile(i))
            .filter(|(h, _)| h.tile_type == PACK_PASSTHROUGH_TYPE)
            .collect();
        assert_eq!(found.len(), 1);
        let (out_h, out_p) = found[0];
        assert_eq!(out_h.tile_type, PACK_PASSTHROUGH_TYPE);
        assert_eq!(out_h.record_layout_version, 1);
        assert_eq!(out_h.data_crc32, orig_crc);
        assert_eq!(out_p, pack_payload.as_slice());
    }
}

#[test]
fn fusion_preserves_deprecated_retired_and_newer_layout_registered_tiles() {
    const TILE_DEPR: u32 = 63_001;
    const TILE_RET: u32 = 63_002;
    const TILE_FUT: u32 = 63_003;

    let dir = TempDir::new("lifecycle");
    let in1 = dir.file("in1.s3a");
    let in2 = dir.file("in2.s3a");
    let out = dir.file("out.s3a");

    let p_depr = pattern_bytes(64, 0x11);
    let p_ret = pattern_bytes(96, 0x22);
    let p_fut = pattern_bytes(128, 0x33);

    {
        let mut w1 = TileWriter::create(&in1).unwrap();
        w1.write_hyper_tile(
            TileType::TELEMETRY,
            &[telemetry_rec(10, 1000, 10.0)],
            Some(&[1000]),
            None,
        )
        .unwrap();

        for (tile_type, layout_ver, payload) in [
            (TILE_DEPR, 1u32, &p_depr),
            (TILE_RET, 2u32, &p_ret),
            (TILE_FUT, 9u32, &p_fut),
        ] {
            let mut h = HyperTileHeader::new(0, tile_type);
            h.record_layout_version = layout_ver;
            h.record_count = 1;
            h.payload_bytes = payload.len() as u32;
            h.data_crc32 = crc32c::crc32c(payload);
            w1.write_raw_hyper_tile(&h, payload).unwrap();
        }
    }

    {
        let mut w2 = TileWriter::create(&in2).unwrap();
        w2.write_hyper_tile(
            TileType::TELEMETRY,
            &[telemetry_rec(11, 2000, 20.0)],
            Some(&[2000]),
            None,
        )
        .unwrap();
    }

    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_DEPR,
        name: "test_058_deprecated",
        owner_pack: "test_058",
        lifecycle: TileLifecycle::Deprecated,
        required_addon: None,
        record_size: 64,
        current_layout_version: 1,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_RET,
        name: "test_058_retired",
        owner_pack: "test_058",
        lifecycle: TileLifecycle::Retired,
        required_addon: None,
        record_size: 96,
        current_layout_version: 2,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });
    register_if_absent(TileTypeDescriptor {
        tile_type: TILE_FUT,
        name: "test_058_future_layout",
        owner_pack: "test_058",
        lifecycle: TileLifecycle::Active,
        required_addon: None,
        record_size: 128,
        current_layout_version: 2,
        min_supported_layout_version: 1,
        flags: TileTypeFlags::NONE,
    });

    TileFusionEngine::fuse_telemetry_tiles(&[&in1, &in2], &out).unwrap();

    let r = MmapReader::open(&out).unwrap();
    r.verify_checksums().unwrap();

    for (tile_type, exp_ver, exp_payload) in [
        (TILE_DEPR, 1u32, &p_depr),
        (TILE_RET, 2u32, &p_ret),
        (TILE_FUT, 9u32, &p_fut),
    ] {
        let found: Vec<_> = (0..r.tile_count() as usize)
            .filter_map(|i| r.get_tile(i))
            .filter(|(h, _)| h.tile_type == tile_type)
            .collect();
        assert_eq!(found.len(), 1, "missing tile_type {tile_type}");
        let (out_h, out_p) = found[0];
        assert_eq!(out_h.tile_type, tile_type);
        assert_eq!(out_h.record_layout_version, exp_ver);
        assert_eq!(out_h.data_crc32, crc32c::crc32c(exp_payload));
        assert_eq!(out_p, exp_payload.as_slice());
    }
}
