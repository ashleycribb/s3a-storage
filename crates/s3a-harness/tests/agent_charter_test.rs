use std::path::{Path, PathBuf};
use std::process::Command;

use s3a_core::document::DOC_KIND_GENERIC_KV;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{verify_sealed_archive, MmapReader, QuerySieve};
use s3a_harness::{load_agent_charter, LocalStore, Store};
use s3a_pack_scholar::ScholarQueryExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const CHARTER_KEY: &str = "s3a-harness/agent/charter.v1.json";
const MANUAL_KEY: &str = "s3a-harness/agent/job_manual.v1.md";

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("{}_{}", prefix, unique));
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

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn file_sha256(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    sha256_hex(&bytes)
}

fn init_agent(root: &Path, name: &str) {
    let out = Command::new(harness_bin())
        .args([
            "agent",
            "init",
            name,
            "--root",
            root.to_str().unwrap(),
            "--profile",
            "scholar",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "agent init {} failed: {}",
        name,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn example_charter_json() -> Value {
    json!({
        "principal": "Ashley Cribb",
        "job_description": "Finds and checks sources for a Scholar Explorer research question.",
        "prime_directive": "Never present a claim as verified unless a human approved it.",
        "goals": ["Find primary sources", "Flag unsupported claims"],
        "skills": ["literature search", "citation checking"],
        "tools": ["read_file", "openalex_query", "crossref_query", "extract_claims"]
    })
}

#[test]
fn case1_round_trip_and_chunked_manual() {
    let guard = TempDirGuard::new("s3a_charter_case1");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");

    let charter_file = root.join("charter.json");
    let input = example_charter_json();
    std::fs::write(&charter_file, serde_json::to_vec_pretty(&input).unwrap()).unwrap();

    // Manual >= 200,000 bytes so prompt 011 chunking is exercised.
    let mut manual_text = String::from("# ResearchAssistant Job Manual\n\n");
    while manual_text.len() < 205_000 {
        manual_text
            .push_str("Verify primary DOI metadata and hold unverified claims for human review.\n");
    }
    let manual_file = root.join("manual.md");
    std::fs::write(&manual_file, manual_text.as_bytes()).unwrap();

    let set_out = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ResearchAssistant",
            "--from",
            charter_file.to_str().unwrap(),
            "--manual",
            manual_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        set_out.status.success(),
        "charter set failed: {}",
        String::from_utf8_lossy(&set_out.stderr)
    );

    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    // Read Tile 18 agent_id directly from file.
    let tile18_agent_id = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let agents = QuerySieve::new(&reader).query_agent_registry(None);
        assert_eq!(agents.len(), 1);
        format!("0x{:016X}", agents[0].0.agent_id)
    };

    // Read Tile 23 charter record directly.
    let raw_charter = read_document_record(&agent_path, CHARTER_KEY)
        .unwrap()
        .expect("charter key must exist in Tile 23");
    let stored: Value = serde_json::from_slice(&raw_charter).unwrap();
    assert_eq!(stored["schema"], "s3a.agent.charter");
    assert_eq!(stored["version"], 1);
    assert_eq!(stored["agent_name"], "ResearchAssistant");
    assert_eq!(stored["agent_id"], tile18_agent_id);
    assert_eq!(stored["prime_directive"], input["prime_directive"]);
    assert_eq!(stored["goals"], input["goals"]);
    assert_eq!(stored["skills"], input["skills"]);
    assert_eq!(stored["tools"], input["tools"]);

    // Read Tile 23 manual directly and verify SHA-256.
    let raw_manual = read_document_record(&agent_path, MANUAL_KEY)
        .unwrap()
        .expect("manual key must exist in Tile 23");
    assert_eq!(raw_manual, manual_text.as_bytes());
    let expected_sha = sha256_hex(&raw_manual);
    assert_eq!(stored["job_manual"]["key"], MANUAL_KEY);
    assert_eq!(stored["job_manual"]["bytes"], raw_manual.len() as u64);
    assert_eq!(stored["job_manual"]["sha256"], expected_sha);

    let docs = list_all_documents(&agent_path).unwrap();
    let keys: Vec<&str> = docs.iter().map(|d| d.key.as_str()).collect();
    assert!(keys.contains(&CHARTER_KEY), "keys={:?}", keys);
    assert!(keys.contains(&MANUAL_KEY), "keys={:?}", keys);

    // charter show --json matches input + job_manual_text.
    let show_out = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "ResearchAssistant",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_out.status.success());
    let shown: Value = serde_json::from_slice(&show_out.stdout).unwrap();
    assert_eq!(shown["prime_directive"], input["prime_directive"]);
    assert_eq!(shown["job_manual_text"], manual_text);
}

#[test]
fn case2_different_inputs_no_leaks() {
    let guard = TempDirGuard::new("s3a_charter_case2");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    init_agent(root, "CitationChecker");

    let ra_json = root.join("ra.json");
    std::fs::write(
        &ra_json,
        serde_json::to_vec(&example_charter_json()).unwrap(),
    )
    .unwrap();
    let cc_input = json!({
        "principal": "Lab Supervisor",
        "job_description": "Checks bibliographic references against Crossref.",
        "prime_directive": "Report missing DOIs without guessing.",
        "goals": ["Verify DOI existence"],
        "skills": ["doi lookup"],
        "tools": ["crossref_query"]
    });
    let cc_json = root.join("cc.json");
    std::fs::write(&cc_json, serde_json::to_vec(&cc_input).unwrap()).unwrap();

    for (name, path) in [
        ("ResearchAssistant", &ra_json),
        ("CitationChecker", &cc_json),
    ] {
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "charter",
                "set",
                name,
                "--from",
                path.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    let cc_show = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "CitationChecker",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(cc_show.status.success());
    let cc_stdout = String::from_utf8_lossy(&cc_show.stdout);
    assert!(cc_stdout.contains("Report missing DOIs without guessing."));
    assert!(!cc_stdout.contains("Never present a claim as verified unless a human approved it."));
}

#[test]
fn case3_no_charter_means_no_charter() {
    let guard = TempDirGuard::new("s3a_charter_case3");
    let root = &guard.path;
    init_agent(root, "FreshAgent");

    let show_plain = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "FreshAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_plain.status.success());
    let plain_str = String::from_utf8_lossy(&show_plain.stdout);
    assert!(plain_str.contains("No charter stored"), "{}", plain_str);
    assert!(!plain_str.contains("Ashley Cribb"));

    let show_json = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "FreshAgent",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_json.status.success());
    let parsed: Value = serde_json::from_slice(&show_json.stdout).unwrap();
    assert_eq!(parsed, Value::Null);
}

#[test]
fn case4_tool_rules_enforced_against_tile18() {
    let guard = TempDirGuard::new("s3a_charter_case4");
    let root = &guard.path;
    init_agent(root, "ToolTestAgent");
    let agent_path = root.join("agents").join("ToolTestAgent.s3a");

    for bad_tools in [
        vec!["publish"],
        vec!["credential_export"],
        vec!["send_email"],
        vec!["read_file", "read_file"],
    ] {
        let mut body = example_charter_json();
        body["tools"] = json!(bad_tools);
        let p = root.join("bad_tools.json");
        std::fs::write(&p, serde_json::to_vec(&body).unwrap()).unwrap();

        let out = Command::new(harness_bin())
            .args([
                "agent",
                "charter",
                "set",
                "ToolTestAgent",
                "--from",
                p.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "tools {:?} must fail", bad_tools);
        assert!(
            read_document_record(&agent_path, CHARTER_KEY)
                .unwrap()
                .is_none(),
            "failed charter set must write nothing"
        );
    }
}

#[test]
fn case5_charter_does_not_grant_anything_and_leaves_tile18_unchanged() {
    let guard = TempDirGuard::new("s3a_charter_case5");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let tile18_before: Vec<u8> = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        bytemuck::bytes_of(&rec).to_vec()
    };

    let mut body = example_charter_json();
    body["tools"] = json!(["read_file"]);
    let p = root.join("only_read.json");
    std::fs::write(&p, serde_json::to_vec(&body).unwrap()).unwrap();

    let out = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ResearchAssistant",
            "--from",
            p.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    let tile18_after: Vec<u8> = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        bytemuck::bytes_of(&rec).to_vec()
    };
    assert_eq!(
        tile18_before, tile18_after,
        "Tile 18 64 bytes must be unchanged"
    );

    // 014 human-cleared AI statement still passes based on Tile 18 alone.
    let store = LocalStore::for_named_agent(
        root,
        "ResearchAssistant",
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
    .unwrap();
    let ai_stmt = json!({
        "id": "cccccccc-3333-4333-8333-333333333333",
        "actor": {
            "account": {
                "homePage": "https://s3a.dev/agents",
                "name": "ResearchAssistant"
            }
        },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/verified-claim" },
        "object": { "id": "https://doi.org/10.1000/182", "objectType": "Activity" },
        "context": {
            "registration": "11111111-2222-4333-8444-555555555555",
            "extensions": { "https://ashecribb.dev/xapi/ext/human_cleared": true }
        }
    });
    store.record_xapi_statement(&ai_stmt).unwrap();
}

#[test]
fn case6_validation_rejects_bad_inputs_and_writes_nothing() {
    let guard = TempDirGuard::new("s3a_charter_case6");
    let root = &guard.path;
    init_agent(root, "ValAgent");
    let agent_path = root.join("agents").join("ValAgent.s3a");

    let bad_inputs = [
        json!({
            "principal": "Ashley",
            "job_description": "desc",
            "prime_directive": "   ",
            "goals": ["g"],
            "skills": [],
            "tools": ["read_file"]
        }),
        json!({
            "principal": "Ashley",
            "job_description": "desc",
            "prime_directive": "ok",
            "goals": [],
            "skills": [],
            "tools": ["read_file"]
        }),
        json!({
            "job_description": "desc",
            "prime_directive": "ok",
            "goals": ["g"],
            "skills": [],
            "tools": ["read_file"]
        }),
        json!({
            "principal": "Ashley",
            "job_description": "desc",
            "prime_directive": "ok",
            "goals": ["g"],
            "skills": [],
            "tools": ["read_file"],
            "permissions": ["all"]
        }),
        json!({
            "principal": "Ashley",
            "job_description": "desc",
            "prime_directive": "ok",
            "goals": ["g"],
            "skills": [],
            "tools": ["read_file"],
            "agent_id": "0x1234"
        }),
    ];

    for (i, bad) in bad_inputs.iter().enumerate() {
        let p = root.join(format!("bad_{}.json", i));
        std::fs::write(&p, serde_json::to_vec(bad).unwrap()).unwrap();
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "charter",
                "set",
                "ValAgent",
                "--from",
                p.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "bad input {} must fail", i);
        assert!(read_document_record(&agent_path, CHARTER_KEY)
            .unwrap()
            .is_none());
    }
}

#[test]
fn case7_replace_rule_clears_old_manual_when_omitted() {
    let guard = TempDirGuard::new("s3a_charter_case7");
    let root = &guard.path;
    init_agent(root, "ReplaceAgent");
    let agent_path = root.join("agents").join("ReplaceAgent.s3a");

    let c1 = root.join("c1.json");
    std::fs::write(&c1, serde_json::to_vec(&example_charter_json()).unwrap()).unwrap();
    let m1 = root.join("m1.md");
    std::fs::write(&m1, b"Initial manual text").unwrap();

    let out1 = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ReplaceAgent",
            "--from",
            c1.to_str().unwrap(),
            "--manual",
            m1.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out1.status.success());
    let sha_before = file_sha256(&agent_path);

    // Second set without --replace must fail and leave file unchanged.
    let mut c2_val = example_charter_json();
    c2_val["prime_directive"] = json!("Updated directive v2.");
    let c2 = root.join("c2.json");
    std::fs::write(&c2, serde_json::to_vec(&c2_val).unwrap()).unwrap();

    let out_no_rep = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ReplaceAgent",
            "--from",
            c2.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out_no_rep.status.success());
    assert_eq!(file_sha256(&agent_path), sha_before);

    // set --replace with no --manual succeeds and sets job_manual: null.
    let out_rep = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ReplaceAgent",
            "--from",
            c2.to_str().unwrap(),
            "--replace",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(out_rep.status.success());

    let show_out = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "ReplaceAgent",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_out.status.success());
    let shown: Value = serde_json::from_slice(&show_out.stdout).unwrap();
    assert_eq!(shown["prime_directive"], "Updated directive v2.");
    assert!(shown["job_manual"].is_null());
    assert!(shown.get("job_manual_text").is_none() || shown["job_manual_text"].is_null());
}

#[test]
fn case8_sealed_file_fails_closed_on_set_but_allows_show() {
    let guard = TempDirGuard::new("s3a_charter_case8");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let c1 = root.join("c1.json");
    std::fs::write(&c1, serde_json::to_vec(&example_charter_json()).unwrap()).unwrap();
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ResearchAssistant",
            "--from",
            c1.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "seal",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);
    let sha_sealed = file_sha256(&agent_path);

    let set_rep = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "ResearchAssistant",
            "--from",
            c1.to_str().unwrap(),
            "--replace",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !set_rep.status.success(),
        "sealed file must reject charter set --replace"
    );
    assert_eq!(file_sha256(&agent_path), sha_sealed);
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);

    let show_out = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "ResearchAssistant",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_out.status.success());
    let shown: Value = serde_json::from_slice(&show_out.stdout).unwrap();
    assert_eq!(
        shown["prime_directive"],
        "Never present a claim as verified unless a human approved it."
    );
}

#[test]
fn case9_tampered_manual_hash_fails_closed() {
    let guard = TempDirGuard::new("s3a_charter_case9");
    let root = &guard.path;
    init_agent(root, "TamperAgent");
    let agent_path = root.join("agents").join("TamperAgent.s3a");

    let c1 = root.join("c1.json");
    std::fs::write(&c1, serde_json::to_vec(&example_charter_json()).unwrap()).unwrap();
    let m1 = root.join("m1.md");
    std::fs::write(&m1, b"Original trusted manual").unwrap();

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "TamperAgent",
            "--from",
            c1.to_str().unwrap(),
            "--manual",
            m1.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    // Tamper by appending a different manual under the same key.
    write_document_record_kind(
        &agent_path,
        DOC_KIND_GENERIC_KV,
        MANUAL_KEY,
        b"TAMPERED MANUAL TEXT",
    )
    .unwrap();

    assert!(
        load_agent_charter(root, "TamperAgent").is_err(),
        "load_agent_charter must reject tampered manual hash"
    );

    let show_out = Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "show",
            "TamperAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!show_out.status.success());
    let stdout = String::from_utf8_lossy(&show_out.stdout);
    assert!(!stdout.contains("TAMPERED MANUAL TEXT"));
}

#[test]
fn case10_bad_targets_rejected() {
    let guard = TempDirGuard::new("s3a_charter_case10");
    let root = &guard.path;

    let c1 = root.join("c1.json");
    std::fs::write(&c1, serde_json::to_vec(&example_charter_json()).unwrap()).unwrap();

    for target in ["Ghost", "../escape", "foo/bar"] {
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "charter",
                "set",
                target,
                "--from",
                c1.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "target '{}' must fail", target);
    }
    assert!(!root.join("agents").join("Ghost.s3a").exists());
}

#[test]
fn case9b_tampered_same_length_manual_sha_fails_closed() {
    let guard = TempDirGuard::new("s3a_charter_case9b");
    let root = &guard.path;
    init_agent(root, "TamperShaAgent");
    let agent_path = root.join("agents").join("TamperShaAgent.s3a");

    let c1 = root.join("c1.json");
    std::fs::write(&c1, serde_json::to_vec(&example_charter_json()).unwrap()).unwrap();
    let m1 = root.join("m1.md");
    std::fs::write(&m1, b"Original trusted manual").unwrap(); // 23 bytes

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "charter",
            "set",
            "TamperShaAgent",
            "--from",
            c1.to_str().unwrap(),
            "--manual",
            m1.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    // Tamper with exact same byte length (23 bytes) so only SHA-256 catches it.
    write_document_record_kind(
        &agent_path,
        DOC_KIND_GENERIC_KV,
        MANUAL_KEY,
        b"Tampered trusted manual",
    )
    .unwrap();

    assert!(
        load_agent_charter(root, "TamperShaAgent").is_err(),
        "load_agent_charter must reject same-length tampered manual via SHA-256"
    );
}
