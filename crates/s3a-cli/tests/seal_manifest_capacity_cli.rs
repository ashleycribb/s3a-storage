//! CLI coverage for a manifest that does not fit in one tile.
//!
//! `s3a-cli seal` already prints `Error sealing archive: {e}` and exits 1.
//! A packed vault (the weekly-backup shape: `--about --record-roots`) whose
//! manifest exceeds 130,560 bytes must take that path. Smaller vaults and
//! the chunked-document size boundaries still seal and round-trip.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_engine::sealed::{seal_buffer_v2, SealOptionsV2};
use s3a_engine::{TileWriter, FILE_HEADER_SIZE};

const MANIFEST_LIMIT: usize = 130_560;
/// Inside (130560, 131072]: over the payload cap, still inside the 128 KiB
/// buffer, so a check against the whole tile size panics instead of refusing.
const CLI_OVERSIZE: usize = 130_800;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "s3a-seal-manifest-cli-{label}-{}-{n}",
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

fn cli() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-cli")
}

fn run(args: &[&str]) -> Output {
    Command::new(cli())
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("spawn s3a-cli {args:?}: {e}"))
}

fn run_ok(args: &[&str]) -> Output {
    let out = run(args);
    assert!(
        out.status.success(),
        "s3a-cli {args:?} failed ({:?})\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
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
        creator: Some("weekly-backup".to_string()),
        record_roots: true,
        about: true,
    }
}

fn tile0_payload_len(sealed: &[u8]) -> usize {
    let at = FILE_HEADER_SIZE + 40;
    let b: [u8; 4] = sealed[at..at + 4].try_into().expect("payload_bytes");
    u32::from_le_bytes(b) as usize
}

/// Bytes the CLI seals: a copy of the vault plus the schema tile `seal`
/// appends before `seal_archive_v2_signed`.
fn prepared(dir: &Path, vault: &Path) -> Vec<u8> {
    let scratch = dir.join("prepared.s3a");
    fs::copy(vault, &scratch).expect("copy vault");
    s3a_engine::append_schema_tile_if_missing(&scratch).expect("schema tile");
    fs::read(&scratch).expect("read prepared vault")
}

fn manifest_len(prepared_bytes: &[u8], title: &str) -> usize {
    let sealed = seal_buffer_v2(prepared_bytes, &seal_opts(title)).expect("calibration seal");
    tile0_payload_len(&sealed)
}

/// Title that makes the packed manifest `CLI_OVERSIZE` bytes.
///
/// Two successful seals (both under the tile cap, both in the top size
/// class, where the manifest's own size line no longer changes) establish
/// that one more title byte is one more manifest byte. The returned title
/// is not sealed here.
fn title_over_limit(prepared_bytes: &[u8]) -> String {
    let probe = "x".repeat(100_000);
    let probed = manifest_len(prepared_bytes, &probe);
    assert!(
        probed > 100_000 && probed <= MANIFEST_LIMIT,
        "100000-byte title probe landed at {probed}, outside the stable range"
    );
    let near = 130_000usize;
    let near_len = probe.len() + (near - probed);
    let near_title = "x".repeat(near_len);
    let measured = manifest_len(prepared_bytes, &near_title);
    assert_eq!(
        measured, near,
        "title bytes stopped mapping 1:1 onto the manifest near the tile cap"
    );
    let extra = CLI_OVERSIZE - near;
    let mut title = near_title;
    title.push_str(&"x".repeat(extra));
    title
}

#[test]
fn cli1_packed_oversize_manifest_exits_1_without_an_output_file() {
    let dir = TempDir::new("cli1");
    let vault = dir.path().join("live.s3a");
    TileWriter::create(&vault).expect("create vault");
    s3a_engine::document::write_document_record(&vault, "note", b"weekly").expect("put note");
    let before = fs::read(&vault).expect("read vault");
    let prepared_bytes = prepared(dir.path(), &vault);
    let title = title_over_limit(&prepared_bytes);
    assert!(
        title.len() < 131_071,
        "title of {} bytes does not fit in one exec argument",
        title.len()
    );

    let output = dir.path().join("out.s3a");
    let vault_s = vault.to_str().expect("vault path");
    let output_s = output.to_str().expect("output path");
    let out = run(&[
        "seal",
        vault_s,
        output_s,
        "--about",
        "--record-roots",
        "--title",
        &title,
        "--creator",
        "weekly-backup",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("Error sealing archive: Cannot seal archive:"),
        "{err}"
    );
    assert!(err.contains("manifest"), "{err}");
    assert!(err.contains("130560"), "{err}");
    assert!(
        !output.exists(),
        "a refused seal must not create the output file"
    );
    assert_eq!(fs::read(&vault).expect("read vault after"), before);
}

#[test]
fn cli2_fifteen_hundred_documents_still_seal_and_verify() {
    let dir = TempDir::new("cli2");
    let vault = dir.path().join("vault.s3a");
    TileWriter::create(&vault).expect("create vault");
    for i in 0..1_500 {
        s3a_engine::document::write_document_record(&vault, &format!("d{i:04}"), b"v")
            .unwrap_or_else(|e| panic!("put d{i:04}: {e}"));
    }
    let sealed = dir.path().join("sealed.s3a");
    let vault_s = vault.to_str().expect("vault path");
    let sealed_s = sealed.to_str().expect("sealed path");
    run_ok(&[
        "seal",
        vault_s,
        sealed_s,
        "--about",
        "--record-roots",
        "--title",
        "weekly",
        "--creator",
        "backup",
    ]);
    let verify = run(&["verify", sealed_s]);
    assert_eq!(
        verify.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&verify.stdout),
        String::from_utf8_lossy(&verify.stderr)
    );
}

#[test]
fn cli3_boundary_files_put_seal_and_export_byte_for_byte() {
    let dir = TempDir::new("cli3");
    let vault = dir.path().join("files.s3a");
    let vault_s = vault.to_str().expect("vault path");
    run_ok(&["init", vault_s]);

    let sizes = [130_493usize, 130_494, 130_560, 131_072, 131_073, 400_000];
    let mut originals = Vec::new();
    for size in sizes {
        let mut content = vec![0xA5u8; size];
        content[0] = (size & 0xff) as u8;
        content[1] = ((size >> 8) & 0xff) as u8;
        let src = dir.path().join(format!("src-{size}.bin"));
        fs::write(&src, &content).expect("write source");
        let key = format!("f{size}");
        let src_arg = format!("@{}", src.display());
        run_ok(&["put", vault_s, &key, &src_arg]);
        originals.push((key, content));
    }

    let sealed = dir.path().join("files-sealed.s3a");
    let sealed_s = sealed.to_str().expect("sealed path");
    run_ok(&[
        "seal",
        vault_s,
        sealed_s,
        "--about",
        "--record-roots",
        "--title",
        "boundary-files",
        "--creator",
        "backup",
    ]);

    for (key, content) in &originals {
        let exported = dir.path().join(format!("out-{key}.bin"));
        let exported_s = exported.to_str().expect("export path");
        run_ok(&["export", sealed_s, key, "-o", exported_s]);
        let got = fs::read(&exported).expect("read export");
        assert_eq!(got.len(), content.len(), "{key} export length");
        assert_eq!(&got, content, "{key} export bytes");
    }
}
