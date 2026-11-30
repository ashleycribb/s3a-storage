//! Fail-first tests for prompt 028: move AgentRegistryRecord into crate
//! `s3a-agent-registry` and return `s3a-core` to being database-only.
//!
//! This file is written to compile against current `main` (027 merge). It does
//! not `use s3a_agent_registry`. On that base, cases 1–4 fail; cases 5–7
//! already pass and must keep passing after the extraction.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use s3a_core::registry::TileTypeRegistry;
use s3a_core::ADDON_EDU;
use s3a_engine::{MmapReader, QuerySieve};
use s3a_harness::{parse_profile_id, profile_for};
use s3a_pack_scholar::xapi::{hash_iri, SCHOLAR_OWL_ONTOLOGY_IRI, SCHOLAR_XAPI_PROFILE_IRI};
use s3a_pack_scholar::ScholarQueryExt;

/// SHA-256 of `tests/fixtures/027-scholar-agent-ResearchAssistant.s3a`,
/// minted on `da8a2f4` by `s3a-harness agent init ResearchAssistant --profile scholar`.
const SCHOLAR_AGENT_FIXTURE_SHA256: &str =
    "e6267db7dfe8d16cf5c7d2a57b755d10eb31971da09fc51df3e95682a0d9f1cd";

static COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "s3a_028_registry_{}_{}_{}",
            label,
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn core_crate_dir() -> PathBuf {
    workspace_root().join("crates").join("s3a-core")
}

fn new_crate_dir() -> PathBuf {
    workspace_root().join("crates").join("s3a-agent-registry")
}

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

fn run_harness(args: &[&str]) -> std::process::Output {
    Command::new(harness_bin())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("failed to spawn s3a-harness")
}

fn combined_output(out: &std::process::Output) -> String {
    let mut s = String::from_utf8_lossy(&out.stderr).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stdout));
    s
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("027-scholar-agent-ResearchAssistant.s3a")
}

fn read_utf8(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

/// Collect current `libs3a_core-*.rlib` artifacts. This workspace's cargo
/// layout places them under `target/debug/build/s3a-core/<hash>/out/` (and
/// sometimes `debug/deps`). Older incremental rlibs from before the
/// extraction still contain `AgentRegistryRecord`, so only artifacts at least
/// as new as `s3a-core/src/lib.rs` are kept; if that filter is empty, the
/// single newest rlib is used.
fn s3a_core_rlibs() -> Vec<PathBuf> {
    // Locate the profile dir this test binary was built into, e.g.
    // `target/debug` or `target/x86_64-pc-windows-gnu/debug`. The test exe is
    // under `<profile>/build/s3a-harness/<hash>/out/` (or `<profile>/deps/`).
    // Scanning only that profile keeps a Windows cross run from reading
    // stale host rlibs.
    let exe = std::env::current_exe().expect("current_exe");
    let profile = exe
        .ancestors()
        .find(|a| {
            a.file_name()
                .map(|n| n == "debug" || n == "release")
                .unwrap_or(false)
        })
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| workspace_root().join("target"))
                .join("debug")
        });
    let roots = vec![profile.join("deps"), profile.join("build").join("s3a-core")];
    let mut found = Vec::new();
    for root in roots {
        collect_s3a_core_rlibs(&root, &mut found);
    }
    let floor = std::fs::metadata(core_crate_dir().join("src").join("lib.rs"))
        .ok()
        .and_then(|m| m.modified().ok());
    let mut current = found
        .iter()
        .filter(|p| {
            let Ok(meta) = std::fs::metadata(p) else {
                return false;
            };
            match (meta.modified().ok(), floor) {
                (Some(mtime), Some(floor)) => mtime >= floor,
                _ => true,
            }
        })
        .cloned()
        .collect::<Vec<_>>();
    if current.is_empty() {
        if let Some(newest) = found.into_iter().max_by_key(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        }) {
            current.push(newest);
        }
    }
    current
}

fn collect_s3a_core_rlibs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_s3a_core_rlibs(&path, out);
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("libs3a_core-") && name.ends_with(".rlib") {
            out.push(path);
        }
    }
}

fn rustc_lib_contains(path: &Path, needle: &str) -> bool {
    let bytes = std::fs::read(path)
        .unwrap_or_else(|e| panic!("failed to read rlib {}: {e}", path.display()));
    memmem(&bytes, needle.as_bytes())
}

fn memmem(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn case1_s3a_core_has_no_agent_registry_symbols() {
    let core = core_crate_dir();
    assert!(
        !core.join("src").join("agent_registry.rs").exists(),
        "s3a-core must no longer contain src/agent_registry.rs"
    );

    let lib = read_utf8(&core.join("src").join("lib.rs"));
    assert!(
        !lib.contains("pub mod agent_registry"),
        "s3a-core must not declare pub mod agent_registry"
    );
    assert!(
        !lib.contains("AgentRegistryRecord"),
        "s3a-core must not mention AgentRegistryRecord (no pub use, no alias)"
    );
    assert!(
        !lib.contains("TILE_TYPE_AGENT_REGISTRY"),
        "s3a-core must not export TILE_TYPE_AGENT_REGISTRY"
    );
    assert!(
        !lib.contains("TOOL_READ_FILE"),
        "s3a-core must not export TOOL_* bits"
    );
    assert!(
        !lib.contains("AgentDenied"),
        "s3a-core must not export AgentDenied"
    );

    let registry = read_utf8(&core.join("src").join("registry.rs"));
    assert!(
        !registry.contains("tile_type: 18"),
        "register_standard_pack_types / s3a-core registry must not register tile 18"
    );
    assert!(
        !registry.contains("name: \"agent_registry\""),
        "s3a-core must not describe the agent_registry tile"
    );
    assert!(
        !registry.contains("AgentRegistryRecord"),
        "s3a-core registry must not mention AgentRegistryRecord"
    );

    let rlibs = s3a_core_rlibs();
    assert!(
        !rlibs.is_empty(),
        "expected to find a built libs3a_core-*.rlib under the cargo target dir"
    );
    for rlib in &rlibs {
        assert!(
            !rustc_lib_contains(rlib, "AgentRegistryRecord"),
            "s3a-core rlib {} still contains AgentRegistryRecord",
            rlib.display()
        );
        assert!(
            !rustc_lib_contains(rlib, "TILE_TYPE_AGENT_REGISTRY"),
            "s3a-core rlib {} still contains TILE_TYPE_AGENT_REGISTRY",
            rlib.display()
        );
    }
}

#[test]
fn case2_s3a_agent_registry_crate_holds_the_record_and_register_fn() {
    let dir = new_crate_dir();
    let manifest = dir.join("Cargo.toml");
    assert!(
        manifest.exists(),
        "expected new crate at crates/s3a-agent-registry/Cargo.toml"
    );
    let cargo = read_utf8(&manifest);
    assert!(
        cargo.contains("name = \"s3a-agent-registry\""),
        "crate package name must be s3a-agent-registry (S3A vocabulary, no body-part name)"
    );
    assert!(
        cargo.contains("s3a-core"),
        "s3a-agent-registry must depend on s3a-core"
    );
    assert!(
        !cargo.contains("s3a-harness") && !cargo.contains("s3a-pack-scholar"),
        "s3a-agent-registry must not depend on harness or the scholar pack (cycle)"
    );

    let lib = read_utf8(&dir.join("src").join("lib.rs"));
    assert!(
        lib.contains("pub struct AgentRegistryRecord"),
        "new crate must define AgentRegistryRecord"
    );
    assert!(
        lib.contains("pub const TOOL_READ_FILE") && lib.contains("1 << 0"),
        "new crate must hold TOOL_READ_FILE = 1 << 0"
    );
    assert!(
        lib.contains("pub const TILE_TYPE_AGENT_REGISTRY") && lib.contains("= 18"),
        "new crate must hold TILE_TYPE_AGENT_REGISTRY = 18"
    );
    assert!(
        lib.contains("pub fn register_types") || lib.contains("pub fn register_types("),
        "new crate must export register_types so the descriptor can be installed without s3a-core knowing the type"
    );
}

/// Names listed under `[dependencies]` (and target-specific
/// `[target.'…'.dependencies]`) in a crate manifest. Dev-dependencies are
/// excluded. Parsed directly so the check also runs under a Windows cross
/// (Wine cannot spawn the host `cargo`).
fn manifest_deps(manifest: &Path) -> Vec<String> {
    let text = read_utf8(manifest);
    let mut in_deps = false;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_deps = line == "[dependencies]"
                || (line.starts_with("[target.") && line.ends_with(".dependencies]"));
            continue;
        }
        if !in_deps || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((name, _)) = line.split_once('=') {
            out.push(name.trim().trim_matches('"').to_string());
        }
    }
    out
}

fn workspace_members() -> Vec<String> {
    let text = read_utf8(&workspace_root().join("Cargo.toml"));
    let start = text.find("members = [").expect("workspace members");
    let rest = &text[start..];
    let end = rest.find(']').expect("members close");
    rest[..end]
        .split(|c| c == ',' || c == '\n')
        .filter_map(|s| {
            let s = s.trim().trim_start_matches("members = [").trim();
            let s = s.trim_matches('"');
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        })
        .collect()
}

#[test]
fn case3_no_dependency_cycle_and_both_consumers_depend_on_the_new_crate() {
    let members = workspace_members();
    assert!(
        members.iter().any(|m| m == "crates/s3a-agent-registry"),
        "workspace must contain crates/s3a-agent-registry (add it to [workspace].members), got {members:?}"
    );
    assert!(members.iter().any(|m| m == "crates/s3a-core"));

    let crates = workspace_root().join("crates");
    let core_deps = manifest_deps(&crates.join("s3a-core").join("Cargo.toml"));
    assert!(
        !core_deps.iter().any(|d| d == "s3a-agent-registry"),
        "s3a-core must not depend on s3a-agent-registry (cycle)"
    );

    let reg_manifest = crates.join("s3a-agent-registry").join("Cargo.toml");
    assert!(reg_manifest.exists(), "missing s3a-agent-registry manifest");
    let reg_deps = manifest_deps(&reg_manifest);
    assert!(
        reg_deps.iter().any(|d| d == "s3a-core"),
        "s3a-agent-registry must depend on s3a-core"
    );
    assert!(
        !reg_deps
            .iter()
            .any(|d| d == "s3a-harness" || d == "s3a-pack-scholar"),
        "s3a-agent-registry must not depend on harness or s3a-pack-scholar (cycle)"
    );

    let harness_deps = manifest_deps(&crates.join("s3a-harness").join("Cargo.toml"));
    assert!(
        harness_deps.iter().any(|d| d == "s3a-agent-registry"),
        "s3a-harness must depend on s3a-agent-registry"
    );

    let pack_deps = manifest_deps(&crates.join("s3a-pack-scholar").join("Cargo.toml"));
    assert!(
        pack_deps.iter().any(|d| d == "s3a-agent-registry"),
        "s3a-pack-scholar must depend on s3a-agent-registry"
    );
}

#[test]
fn case4_standard_registry_does_not_register_tile_18() {
    let reg = TileTypeRegistry::with_standard_types();
    assert!(
        reg.get(18).is_none(),
        "s3a-core with_standard_types() must not register tile 18; the new crate (or harness) registers it"
    );
    assert_eq!(
        s3a_core::required_addon_for_tile(18),
        None,
        "required_addon_for_tile(18) must stay None (no ADDON_EDU), even when the tile is unregistered in the core registry"
    );
    // Tiles 10/11 stay scholar + ADDON_EDU (out of scope to change).
    assert_eq!(reg.required_addon(10), Some(ADDON_EDU));
    assert_eq!(reg.required_addon(11), Some(ADDON_EDU));
}

#[test]
fn case5_existing_scholar_agent_file_opens_and_hashes_byte_for_byte() {
    let path = fixture_path();
    let before = std::fs::read(&path).expect("committed scholar agent fixture must exist");
    assert_eq!(
        sha256_hex(&before),
        SCHOLAR_AGENT_FIXTURE_SHA256,
        "fixture bytes drifted; do not silently rewrite existing agent files"
    );

    let reader = MmapReader::open(&path).expect("existing scholar agent file must open");
    assert_ne!(
        reader.addon_mask() & ADDON_EDU,
        0,
        "fixture minted on 026 main still has ADDON_EDU set; readers must accept it"
    );
    let sieve = QuerySieve::new(&reader);
    let records = sieve.query_agent_registry(None);
    assert_eq!(records.len(), 1, "fixture must contain one Tile 18 record");
    let rec = records[0].0;
    assert_eq!(
        rec.xapi_profile_iri_hash,
        hash_iri(SCHOLAR_XAPI_PROFILE_IRI)
    );
    assert_eq!(
        rec.owl_ontology_iri_hash,
        hash_iri(SCHOLAR_OWL_ONTOLOGY_IRI)
    );
    assert_ne!(
        rec.allowed_tool_mask, 0,
        "scholar fixture must keep its tool allowlist"
    );

    drop(reader);
    let after = std::fs::read(&path).unwrap();
    assert_eq!(
        sha256_hex(&after),
        SCHOLAR_AGENT_FIXTURE_SHA256,
        "opening/querying the fixture must not rewrite it"
    );
    assert_eq!(before, after);
}

#[test]
fn case6_stub_agent_init_succeeds_without_addon_edu_or_scholar_iris() {
    let guard = TempDirGuard::new("stub_init");
    let root = guard.path.to_str().unwrap();
    for (name, id) in [
        ("OfficeAgent", "admin_office"),
        ("BooksAgent", "bookkeeping"),
        ("MaintAgent", "maintenance"),
        ("ResellAgent", "reseller"),
    ] {
        let out = run_harness(&["agent", "init", name, "--root", root, "--profile", id]);
        let text = combined_output(&out);
        assert!(
            out.status.success(),
            "agent init --profile {id} must still succeed after the crate extraction: {text}"
        );
        let path = guard.path.join("agents").join(format!("{name}.s3a"));
        assert!(
            path.exists(),
            "stub init for {id} must create a named agent file"
        );

        let reader = MmapReader::open(&path).unwrap();
        assert_eq!(
            reader.addon_mask() & ADDON_EDU,
            0,
            "stub file for {id} must not enable ADDON_EDU (mask=0x{:04x})",
            reader.addon_mask()
        );
        let sieve = QuerySieve::new(&reader);
        let records = sieve.query_agent_registry(None);
        assert_eq!(
            records.len(),
            1,
            "{id} file must contain one Tile 18 record"
        );
        let rec = records[0].0;
        assert_eq!(
            rec.xapi_profile_iri_hash, 0,
            "stub {id} must not write a scholar xAPI IRI hash"
        );
        assert_eq!(
            rec.owl_ontology_iri_hash, 0,
            "stub {id} must not write a scholar OWL IRI hash"
        );
        assert_eq!(
            rec.allowed_tool_mask, 0,
            "stub {id} must have zero scholar tool allow bits"
        );
        assert_eq!(
            rec.denied_tool_mask, 0,
            "stub {id} must have zero scholar tool deny bits"
        );
    }
    assert!(
        !profile_for(parse_profile_id(Some("bookkeeping")).unwrap()).records_financial_data(),
        "bookkeeping stub still records nothing financial"
    );
}

#[test]
fn case7_scholar_agent_init_still_writes_today_s_iris_and_addon_edu() {
    let guard = TempDirGuard::new("scholar_init");
    let root = guard.path.to_str().unwrap();
    let out = run_harness(&[
        "agent",
        "init",
        "ResearchAssistant",
        "--root",
        root,
        "--profile",
        "scholar",
    ]);
    assert!(
        out.status.success(),
        "scholar init must still work: {}",
        combined_output(&out)
    );
    let path = guard.path.join("agents").join("ResearchAssistant.s3a");
    let reader = MmapReader::open(&path).unwrap();
    assert_ne!(reader.addon_mask() & ADDON_EDU, 0);
    let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
    assert_eq!(
        rec.xapi_profile_iri_hash,
        hash_iri(SCHOLAR_XAPI_PROFILE_IRI)
    );
    assert_eq!(
        rec.owl_ontology_iri_hash,
        hash_iri(SCHOLAR_OWL_ONTOLOGY_IRI)
    );
    assert_ne!(rec.allowed_tool_mask, 0);
}
