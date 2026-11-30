//! Fail-first tests for prompt 027: move Tile 18 AgentRegistryRecord into the
//! harness/s3a-core so stub profiles can `agent init` without ADDON_EDU.
//!
//! The 64-byte layout and TOOL_* bit values must stay frozen. A scholar agent
//! file minted on origin/main at da8a2f4 (026 merge) must still open and hash
//! byte-for-byte. Stub init must succeed with zero scholar IRIs, no ADDON_EDU,
//! and zero scholar tool bits.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use s3a_core::registry::TileTypeRegistry;
use s3a_core::ADDON_EDU;
use s3a_engine::{MmapReader, QuerySieve};
use s3a_harness::{parse_profile_id, profile_for};
use s3a_pack_scholar::records::{
    AgentRegistryRecord, TOOL_CREDENTIAL_EXPORT, TOOL_CROSSREF_QUERY, TOOL_EXPORT_SNAPSHOT,
    TOOL_EXTRACT_CLAIMS, TOOL_MUTATE_GRAPH, TOOL_OPENALEX_QUERY, TOOL_PUBLISH, TOOL_READ_FILE,
    TOOL_SYNTHESIZE_EVIDENCE, TOOL_TA_SUPERVISOR_CALL,
};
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
            "s3a_027_tile18_{}_{}_{}",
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

#[test]
fn case1_agent_registry_layout_and_tool_bits_are_frozen() {
    assert_eq!(
        std::mem::size_of::<AgentRegistryRecord>(),
        64,
        "AgentRegistryRecord must remain 64 bytes"
    );
    assert_eq!(std::mem::align_of::<AgentRegistryRecord>(), 8);
    assert_eq!(core::mem::offset_of!(AgentRegistryRecord, agent_id), 0);
    assert_eq!(
        core::mem::offset_of!(AgentRegistryRecord, xapi_profile_iri_hash),
        8
    );
    assert_eq!(
        core::mem::offset_of!(AgentRegistryRecord, owl_ontology_iri_hash),
        16
    );
    assert_eq!(
        core::mem::offset_of!(AgentRegistryRecord, allowed_verb_mask),
        24
    );
    assert_eq!(
        core::mem::offset_of!(AgentRegistryRecord, allowed_tool_mask),
        28
    );
    assert_eq!(
        core::mem::offset_of!(AgentRegistryRecord, denied_tool_mask),
        32
    );
    assert_eq!(core::mem::offset_of!(AgentRegistryRecord, agent_kind), 36);
    assert_eq!(core::mem::offset_of!(AgentRegistryRecord, flags), 38);
    assert_eq!(core::mem::offset_of!(AgentRegistryRecord, version), 40);
    assert_eq!(core::mem::offset_of!(AgentRegistryRecord, _reserved), 48);

    assert_eq!(TOOL_READ_FILE, 1 << 0);
    assert_eq!(TOOL_OPENALEX_QUERY, 1 << 1);
    assert_eq!(TOOL_EXTRACT_CLAIMS, 1 << 2);
    assert_eq!(TOOL_SYNTHESIZE_EVIDENCE, 1 << 3);
    assert_eq!(TOOL_CROSSREF_QUERY, 1 << 4);
    assert_eq!(TOOL_EXPORT_SNAPSHOT, 1 << 5);
    assert_eq!(TOOL_TA_SUPERVISOR_CALL, 1 << 6);
    assert_eq!(TOOL_MUTATE_GRAPH, 1 << 7);
    assert_eq!(TOOL_PUBLISH, 1 << 16);
    assert_eq!(TOOL_CREDENTIAL_EXPORT, 1 << 17);
}

#[test]
fn case2_tile_18_is_a_core_tile_and_does_not_require_addon_edu() {
    // Flagged 028: s3a-core is database-only; with_standard_types() no longer
    // registers tile 18. The new crate installs the descriptor.
    let bare = TileTypeRegistry::with_standard_types();
    assert!(bare.get(18).is_none(), "s3a-core must not register tile 18");
    let mut reg = TileTypeRegistry::with_standard_types();
    s3a_agent_registry::register_types(&mut reg).expect("register tile 18");
    let desc = reg
        .get(18)
        .expect("tile 18 must be registered by s3a-agent-registry");
    assert_eq!(desc.tile_type, 18);
    assert_eq!(desc.name, "agent_registry");
    assert_eq!(desc.record_size, 64);
    assert_eq!(
        desc.current_layout_version, 1,
        "layout version stays 1; the 64-byte POD did not change"
    );
    assert_eq!(desc.min_supported_layout_version, 1);
    assert_eq!(
        desc.required_addon, None,
        "tile 18 must not require ADDON_EDU; stubs must be able to write it"
    );
    assert_eq!(desc.owner_pack, "s3a-agent-registry");
    assert_ne!(desc.owner_pack, "Scholar Pack");
    assert_eq!(reg.required_addon(18), None);
    s3a_agent_registry::ensure_registered();
    assert_eq!(
        s3a_core::required_addon_for_tile(18),
        None,
        "required_addon_for_tile(18) must be None (no ADDON_EDU)"
    );
    // Tiles 10/11 stay scholar + ADDON_EDU (out of scope to change).
    assert_eq!(reg.required_addon(10), Some(ADDON_EDU));
    assert_eq!(reg.required_addon(11), Some(ADDON_EDU));
}

#[test]
fn case3_existing_scholar_agent_file_opens_and_hashes_byte_for_byte() {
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
fn case4_stub_agent_init_succeeds_without_addon_edu_or_scholar_iris() {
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
            "agent init --profile {id} must succeed once Tile 18 is core: {text}"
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
fn case5_scholar_agent_init_still_writes_today_s_iris_and_addon_edu() {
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
