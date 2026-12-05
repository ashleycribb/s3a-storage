//! Manifest tile capacity (S3A-TILE-SPEC.md §14.5.5).
//!
//! Tile 0's plain-text manifest is one hyper-tile. The payload starts at
//! byte 1024 and `payload_bytes` cannot exceed 130,560 (131,072 − 512).
//! A longer manifest must be refused with `InvalidData`, not panicked on
//! the copy into the fixed tile buffer.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::{FILE_HEADER_SIZE, HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE};
use s3a_engine::sealed::{seal_archive_v2, seal_buffer_v2, verify_sealed_archive, SealOptionsV2};
use s3a_engine::{MmapReader, TelemetryRecord, TileType, TileWriter};

/// Payload bytes one manifest tile can hold.
const MANIFEST_LIMIT: usize = 130_560;

const OVERSIZE: [usize; 4] = [130_561, 131_072, 131_073, 191_195];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "s3a-seal-manifest-{label}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn seal_opts(title: &str) -> SealOptionsV2 {
    SealOptionsV2 {
        enable_parity: false,
        k: 16,
        m: 2,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: true,
        embed_spec: false,
        title: Some(title.to_string()),
        creator: Some("gate://manifest-capacity".to_string()),
        record_roots: false,
        about: false,
    }
}

/// `payload_bytes` of Tile 0. The manifest is the first tile, directly after
/// the 512-byte file header; `payload_bytes` sits at byte 40 of that header.
fn tile0_payload_len(sealed: &[u8]) -> usize {
    let at = FILE_HEADER_SIZE + 40;
    let b: [u8; 4] = sealed[at..at + 4].try_into().expect("payload_bytes");
    u32::from_le_bytes(b) as usize
}

fn manifest_len(raw: &[u8], title: &str) -> usize {
    let sealed = seal_buffer_v2(raw, &seal_opts(title)).expect("calibration seal");
    tile0_payload_len(&sealed)
}

/// Title whose manifest is `target` bytes.
///
/// A legacy archive prints every tile as 131,072 bytes, so the directory
/// text does not change with the title and each title byte adds one manifest
/// byte. Probes stay far under the tile limit, including for targets that
/// do not fit: those titles are the exact-fit title plus the overflow.
fn title_for(raw: &[u8], target: usize) -> String {
    let base = manifest_len(raw, "");
    let grown = manifest_len(raw, "x");
    assert_eq!(
        grown,
        base + 1,
        "one title byte must add one manifest byte (base {base})"
    );
    assert!(
        target >= base,
        "target {target} is shorter than the empty-title manifest {base}"
    );
    "x".repeat(target - base)
}

fn legacy_archive(dir: &Path) -> (Vec<u8>, Vec<u8>) {
    let path = dir.join("in.s3a");
    let mut writer = TileWriter::create(&path).expect("create archive");
    let recs = [TelemetryRecord::new(1_700_000_000, 7, 9, 1.25)];
    writer
        .write_hyper_tile(TileType::TELEMETRY, &recs, None, None)
        .expect("write telemetry");
    drop(writer);
    let bytes = fs::read(&path).expect("read archive");
    let payload = {
        let reader = MmapReader::open(&path).expect("open archive");
        let (hdr, payload) = reader.get_tile(0).expect("telemetry tile");
        assert_eq!(hdr.tile_type, TileType::TELEMETRY);
        payload.to_vec()
    };
    (bytes, payload)
}

fn assert_manifest_refused(err: &std::io::Error, size: usize) {
    assert_eq!(
        err.kind(),
        std::io::ErrorKind::InvalidData,
        "kind for {size}: {err}"
    );
    let msg = err.to_string();
    assert!(
        msg.starts_with("Cannot seal archive:"),
        "prefix for {size}: {msg}"
    );
    assert!(msg.contains("manifest"), "word manifest for {size}: {msg}");
    assert!(
        msg.contains(&format!("{size} bytes")),
        "size for {size}: {msg}"
    );
    assert!(msg.contains("130560"), "limit for {size}: {msg}");
}

fn assert_round_trip(sealed_path: &Path, title: &str, telemetry: &[u8]) {
    let reader = MmapReader::open(sealed_path).expect("open sealed");
    let manifest = reader.get_manifest().expect("manifest text");
    assert_eq!(
        manifest.len(),
        MANIFEST_LIMIT,
        "manifest must fill one tile"
    );
    assert!(
        manifest.contains(title),
        "sealed manifest dropped title bytes"
    );
    let mut found = false;
    for i in 0..reader.tile_count() {
        if let Some((hdr, payload)) = reader.get_tile(i as usize) {
            if hdr.tile_type == TileType::TELEMETRY {
                assert_eq!(payload, telemetry, "telemetry payload changed across seal");
                found = true;
            }
        }
    }
    drop(reader);
    assert!(found, "sealed archive lost the telemetry tile");
    let report = verify_sealed_archive(sealed_path, None).expect("verify");
    assert!(report.is_sealed);
    assert!(report.repaired_tiles.is_empty());
}

#[test]
fn case1_exact_tile_manifest_seals_and_round_trips() {
    assert_eq!(
        HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE,
        MANIFEST_LIMIT,
        "the one-tile payload limit is 131072 - 512"
    );
    let dir = TempDir::new("case1");
    let (raw, telemetry) = legacy_archive(dir.path());
    let title = title_for(&raw, MANIFEST_LIMIT);

    let via_buffer = seal_buffer_v2(&raw, &seal_opts(&title)).expect("seal_buffer_v2");
    assert_eq!(tile0_payload_len(&via_buffer), MANIFEST_LIMIT);
    let buffer_path = dir.path().join("buffer.s3a");
    fs::write(&buffer_path, &via_buffer).expect("write buffer seal");
    assert_round_trip(&buffer_path, &title, &telemetry);

    let archive_path = dir.path().join("archive.s3a");
    seal_archive_v2(dir.path().join("in.s3a"), &archive_path, &seal_opts(&title))
        .expect("seal_archive_v2");
    assert_round_trip(&archive_path, &title, &telemetry);
}

#[test]
fn case2_manifest_130561_refused() {
    refuse_buffer(130_561);
}

#[test]
fn case3_manifest_131072_refused() {
    refuse_buffer(131_072);
}

#[test]
fn case4_manifest_131073_refused() {
    refuse_buffer(131_073);
}

#[test]
fn case5_manifest_191195_refused() {
    refuse_buffer(191_195);
}

fn refuse_buffer(size: usize) {
    let dir = TempDir::new("buffer");
    let (raw, _) = legacy_archive(dir.path());
    let title = title_for(&raw, size);
    let err = seal_buffer_v2(&raw, &seal_opts(&title)).expect_err("oversize manifest must fail");
    assert_manifest_refused(&err, size);
}

#[test]
fn case6_refused_seal_writes_no_output_and_keeps_input() {
    let dir = TempDir::new("case6");
    let (raw, _) = legacy_archive(dir.path());
    let input = dir.path().join("in.s3a");
    let before = fs::read(&input).expect("read input");
    assert_eq!(before, raw);
    let output = dir.path().join("out.s3a");
    assert!(!output.exists());
    let title = title_for(&raw, 130_561);
    let err = seal_archive_v2(&input, &output, &seal_opts(&title))
        .expect_err("oversize manifest must fail");
    let _ = err;
    assert!(
        !output.exists(),
        "a refused seal must not create the output file"
    );
    assert_eq!(
        fs::read(&input).expect("read input after"),
        before,
        "a refused seal must leave the input byte-identical"
    );
}

#[test]
fn case7_archive_api_refuses_the_same_oversize_manifests() {
    let dir = TempDir::new("case7");
    let (raw, _) = legacy_archive(dir.path());
    let input = dir.path().join("in.s3a");
    for size in OVERSIZE {
        let output = dir.path().join(format!("out-{size}.s3a"));
        let title = title_for(&raw, size);
        let err = seal_archive_v2(&input, &output, &seal_opts(&title))
            .expect_err("oversize manifest must fail");
        assert_manifest_refused(&err, size);
    }
}
