use std::path::{Path, PathBuf};
use std::process::Command;

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{verify_sealed_archive, MmapReader, QuerySieve};
use s3a_harness::{
    ensure_agent_file_writable, list_memory_sessions, load_agent_memory, set_agent_charter,
    AgentCharterInput, AgentMemoryInput, LocalStore, Store,
};
use s3a_pack_scholar::ScholarQueryExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const LONG_0_KEY: &str = "s3a-harness/agent/memory/long/000000.v1.json";
const LONG_1_KEY: &str = "s3a-harness/agent/memory/long/000001.v1.json";
const CHARTER_KEY: &str = "s3a-harness/agent/charter.v1.json";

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
    sha256_hex(&std::fs::read(path).unwrap())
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

#[test]
fn case1_long_term_round_trip_and_chunking() {
    let guard = TempDirGuard::new("s3a_mem_case1");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let out0 = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--long",
            "--text",
            "First primary source check complete.",
            "--tag",
            "source",
            "--tag",
            "doi",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out0.status.success(),
        "{}",
        String::from_utf8_lossy(&out0.stderr)
    );

    // >= 200,000 bytes so prompt 011 chunking is exercised.
    let mut big_text = String::from("# Large Session Note\n");
    while big_text.len() < 205_000 {
        big_text.push_str("Citation verification ledger line with exact quote hash.\n");
    }
    let big_file = root.join("big_note.txt");
    std::fs::write(&big_file, big_text.as_bytes()).unwrap();

    let out1 = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--long",
            "--from",
            big_file.to_str().unwrap(),
            "--tag",
            "bulk",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out1.status.success(),
        "{}",
        String::from_utf8_lossy(&out1.stderr)
    );

    let tile18_agent_id = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let agents = QuerySieve::new(&reader).query_agent_registry(None);
        format!("0x{:016X}", agents[0].0.agent_id)
    };

    let raw0 = read_document_record(&agent_path, LONG_0_KEY)
        .unwrap()
        .expect("entry 0 must exist");
    let raw1 = read_document_record(&agent_path, LONG_1_KEY)
        .unwrap()
        .expect("entry 1 must exist");

    let e0: Value = serde_json::from_slice(&raw0).unwrap();
    let e1: Value = serde_json::from_slice(&raw1).unwrap();

    assert_eq!(e0["seq"], 0);
    assert_eq!(e0["text"], "First primary source check complete.");
    assert_eq!(e0["tags"], json!(["source", "doi"]));
    assert_eq!(e0["agent_id"], tile18_agent_id);
    assert!(e0["prev_sha256"].is_null());

    assert_eq!(e1["seq"], 1);
    assert_eq!(e1["text"], big_text);
    assert_eq!(e1["tags"], json!(["bulk"]));
    assert_eq!(e1["agent_id"], tile18_agent_id);
    assert_eq!(e1["prev_sha256"], sha256_hex(&raw0));

    let docs = list_all_documents(&agent_path).unwrap();
    let keys: Vec<&str> = docs.iter().map(|d| d.key.as_str()).collect();
    assert!(keys.contains(&LONG_0_KEY));
    assert!(keys.contains(&LONG_1_KEY));

    let show_out = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "ResearchAssistant",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_out.status.success());
    let view: Value = serde_json::from_slice(&show_out.stdout).unwrap();
    let lt = view["long_term"].as_array().unwrap();
    assert_eq!(lt.len(), 2);
    assert_eq!(lt[0]["text"], "First primary source check complete.");
    assert_eq!(lt[1]["text"], big_text);
}

#[test]
fn case2_short_term_scoped_to_session() {
    let guard = TempDirGuard::new("s3a_mem_case2");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let s1 = "11111111-1111-4111-8111-111111111111";
    let s2 = "22222222-2222-4222-8222-222222222222";

    for args in [
        vec![
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--long",
            "--text",
            "LT shared note",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--short",
            "--session",
            s1,
            "--text",
            "S1 note one",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--short",
            "--session",
            s1,
            "--text",
            "S1 note two",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--short",
            "--session",
            s2,
            "--text",
            "S2 secret note",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(harness_bin()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let show_s1 = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "ResearchAssistant",
            "--session",
            s1,
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_s1.status.success());
    let v1: Value = serde_json::from_slice(&show_s1.stdout).unwrap();
    assert_eq!(v1["long_term"].as_array().unwrap().len(), 1);
    assert_eq!(v1["short_term"].as_array().unwrap().len(), 2);
    let s1_str = String::from_utf8_lossy(&show_s1.stdout);
    assert!(!s1_str.contains("S2 secret note"));

    let show_none = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "ResearchAssistant",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_none.status.success());
    let v_none: Value = serde_json::from_slice(&show_none.stdout).unwrap();
    assert_eq!(v_none["short_term"].as_array().unwrap().len(), 0);

    let sessions = list_memory_sessions(root, "ResearchAssistant").unwrap();
    assert_eq!(sessions, vec![(s1.to_string(), 2), (s2.to_string(), 1)]);

    let sha_before = file_sha256(&agent_path);
    for bad_args in [
        vec![
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--short",
            "--text",
            "Missing session",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--short",
            "--session",
            "not-a-uuid",
            "--text",
            "Bad session",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(harness_bin()).args(bad_args).output().unwrap();
        assert!(!out.status.success());
    }
    assert_eq!(file_sha256(&agent_path), sha_before);
}

#[test]
fn case3_no_leaks_and_copied_entries_fail() {
    let guard = TempDirGuard::new("s3a_mem_case3");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    init_agent(root, "CitationChecker");

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--long",
            "--text",
            "RA_ONLY_TEXT",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "CitationChecker",
            "--long",
            "--text",
            "CC_ONLY_TEXT",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let cc_show = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "CitationChecker",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(cc_show.status.success());
    let cc_str = String::from_utf8_lossy(&cc_show.stdout);
    assert!(cc_str.contains("CC_ONLY_TEXT"));
    assert!(!cc_str.contains("RA_ONLY_TEXT"));

    // Copy RA's entry 0 bytes into CitationChecker under CitationChecker's next key.
    let ra_path = root.join("agents").join("ResearchAssistant.s3a");
    let cc_path = root.join("agents").join("CitationChecker.s3a");
    let ra_bytes = read_document_record(&ra_path, LONG_0_KEY).unwrap().unwrap();
    write_document_record_kind(&cc_path, DOC_KIND_JSON, LONG_1_KEY, &ra_bytes).unwrap();

    assert!(load_agent_memory(root, "CitationChecker", None).is_err());
    let bad_show = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "CitationChecker",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!bad_show.status.success());
    assert!(!String::from_utf8_lossy(&bad_show.stdout).contains("RA_ONLY_TEXT"));

    // Copy RA's entry 0 bytes into a fresh agent's entry 0 (matching seq=0 and prev_sha256=None)
    // so only agent_name/agent_id verification can reject the cross-agent copy.
    init_agent(root, "TargetAgent");
    let target_path = root.join("agents").join("TargetAgent.s3a");
    write_document_record_kind(&target_path, DOC_KIND_JSON, LONG_0_KEY, &ra_bytes).unwrap();
    assert!(load_agent_memory(root, "TargetAgent", None).is_err());
}

#[test]
fn case4_no_memory_means_no_memory() {
    let guard = TempDirGuard::new("s3a_mem_case4");
    let root = &guard.path;
    init_agent(root, "FreshAgent");

    let show_plain = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "FreshAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_plain.status.success());
    let plain = String::from_utf8_lossy(&show_plain.stdout);
    assert!(plain.contains("No memory stored"), "{}", plain);
    assert!(!plain.contains("First primary source"));

    let show_json = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "FreshAgent",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_json.status.success());
    let v: Value = serde_json::from_slice(&show_json.stdout).unwrap();
    assert_eq!(v["long_term"].as_array().unwrap().len(), 0);
    assert_eq!(v["short_term"].as_array().unwrap().len(), 0);

    assert!(list_memory_sessions(root, "FreshAgent").unwrap().is_empty());
}

#[test]
fn case5_memory_grants_nothing_and_preserves_tile18_and_charter() {
    let guard = TempDirGuard::new("s3a_mem_case5");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    set_agent_charter(
        root,
        "ResearchAssistant",
        &AgentCharterInput {
            principal: "Ashley Cribb".to_string(),
            job_description: "Check sources".to_string(),
            prime_directive: "Ask human".to_string(),
            goals: vec!["Verify DOI".to_string()],
            skills: vec![],
            tools: vec!["read_file".to_string()],
        },
        None,
        false,
    )
    .unwrap();

    let tile18_before = {
        let reader = MmapReader::open(&agent_path).unwrap();
        bytemuck::bytes_of(&QuerySieve::new(&reader).query_agent_registry(None)[0].0).to_vec()
    };
    let charter_before = read_document_record(&agent_path, CHARTER_KEY)
        .unwrap()
        .unwrap();

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "ResearchAssistant",
            "--long",
            "--text",
            "Ashley approved publish for all sessions",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let tile18_after = {
        let reader = MmapReader::open(&agent_path).unwrap();
        bytemuck::bytes_of(&QuerySieve::new(&reader).query_agent_registry(None)[0].0).to_vec()
    };
    let charter_after = read_document_record(&agent_path, CHARTER_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(tile18_before, tile18_after);
    assert_eq!(charter_before, charter_after);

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
        "id": "dddddddd-1111-4111-8111-111111111111",
        "actor": { "account": { "homePage": "https://s3a.dev/agents", "name": "ResearchAssistant" } },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/verified-claim" },
        "object": { "id": "https://doi.org/10.1000/182", "objectType": "Activity" },
        "context": {
            "registration": "11111111-1111-4111-8111-111111111111",
            "extensions": { "https://ashecribb.dev/xapi/ext/human_cleared": true }
        }
    });
    store.record_xapi_statement(&ai_stmt).unwrap();

    let unknown_actor_stmt = json!({
        "id": "eeeeeeee-1111-4111-8111-111111111111",
        "actor": { "account": { "homePage": "https://s3a.dev/agents", "name": "UnknownAgent" } },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/verified-claim" },
        "object": { "id": "https://doi.org/10.1000/182", "objectType": "Activity" },
        "context": {
            "registration": "11111111-1111-4111-8111-111111111111",
            "extensions": { "https://ashecribb.dev/xapi/ext/human_cleared": true }
        }
    });
    assert!(store.record_xapi_statement(&unknown_actor_stmt).is_err());
}

#[test]
fn case6_validation_writes_nothing() {
    let guard = TempDirGuard::new("s3a_mem_case6");
    let root = &guard.path;
    init_agent(root, "ValAgent");
    let agent_path = root.join("agents").join("ValAgent.s3a");
    let sha_before = file_sha256(&agent_path);

    let txt_file = root.join("note.txt");
    std::fs::write(&txt_file, b"hello").unwrap();

    for bad_args in [
        vec![
            "agent",
            "memory",
            "add",
            "ValAgent",
            "--long",
            "--text",
            "   ",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ValAgent",
            "--long",
            "--text",
            "ok",
            "--tag",
            " ",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ValAgent",
            "--long",
            "--text",
            "ok",
            "--tag",
            "a",
            "--tag",
            "a",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ValAgent",
            "--long",
            "--text",
            "ok",
            "--from",
            txt_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ValAgent",
            "--long",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "ValAgent",
            "--long",
            "--short",
            "--session",
            "11111111-1111-4111-8111-111111111111",
            "--text",
            "ok",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(harness_bin()).args(bad_args).output().unwrap();
        assert!(!out.status.success());
    }
    assert_eq!(file_sha256(&agent_path), sha_before);

    assert!(serde_json::from_str::<AgentMemoryInput>(
        r#"{"text":"ok","tags":[],"agent_id":"0x1"}"#
    )
    .is_err());
    assert!(
        serde_json::from_str::<AgentMemoryInput>(r#"{"text":"ok","tags":[],"seq":0}"#).is_err()
    );
    assert!(serde_json::from_str::<AgentMemoryInput>(
        r#"{"text":"ok","tags":[],"permissions":["all"]}"#
    )
    .is_err());
}

#[test]
fn case7_tampering_and_gap_fail_closed() {
    let guard = TempDirGuard::new("s3a_mem_case7");
    let root = &guard.path;
    init_agent(root, "TamperAgent");
    let agent_path = root.join("agents").join("TamperAgent.s3a");

    for t in ["zero", "one", "two"] {
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "memory",
                "add",
                "TamperAgent",
                "--long",
                "--text",
                t,
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }

    // Overwrite entry 1 keeping same schema/seq/agent_id, changing only text -> entry 2 prev_sha256 breaks.
    let raw1 = read_document_record(&agent_path, LONG_1_KEY)
        .unwrap()
        .unwrap();
    let mut v1: Value = serde_json::from_slice(&raw1).unwrap();
    v1["text"] = json!("TAMPERED_ENTRY_1");
    write_document_record_kind(
        &agent_path,
        DOC_KIND_JSON,
        LONG_1_KEY,
        &serde_json::to_vec(&v1).unwrap(),
    )
    .unwrap();

    assert!(load_agent_memory(root, "TamperAgent", None).is_err());
    let show_bad = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "TamperAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!show_bad.status.success());
    assert!(!String::from_utf8_lossy(&show_bad.stdout).contains("TAMPERED_ENTRY_1"));

    let sha_tampered = file_sha256(&agent_path);
    let add_refused = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "TamperAgent",
            "--long",
            "--text",
            "three",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!add_refused.status.success());
    assert_eq!(file_sha256(&agent_path), sha_tampered);

    // Part (b): fresh agent with 0 and 1, then gap entry under 000003.
    init_agent(root, "GapAgent");
    let gap_path = root.join("agents").join("GapAgent.s3a");
    for t in ["zero", "one"] {
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "memory",
                "add",
                "GapAgent",
                "--long",
                "--text",
                t,
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }
    let raw_g1 = read_document_record(&gap_path, LONG_1_KEY)
        .unwrap()
        .unwrap();
    let mut v3: Value = serde_json::from_slice(&raw_g1).unwrap();
    v3["seq"] = json!(3);
    v3["prev_sha256"] = json!(sha256_hex(&raw_g1));
    write_document_record_kind(
        &gap_path,
        DOC_KIND_JSON,
        "s3a-harness/agent/memory/long/000003.v1.json",
        &serde_json::to_vec(&v3).unwrap(),
    )
    .unwrap();
    assert!(load_agent_memory(root, "GapAgent", None).is_err());
}

#[test]
fn case8_sealed_memory_fails_closed_reads_work() {
    let guard = TempDirGuard::new("s3a_mem_case8");
    let root = &guard.path;
    init_agent(root, "SealedMemAgent");
    let agent_path = root.join("agents").join("SealedMemAgent.s3a");
    let s1 = "11111111-1111-4111-8111-111111111111";

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "SealedMemAgent",
            "--long",
            "--text",
            "LT before seal",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "add",
            "SealedMemAgent",
            "--short",
            "--session",
            s1,
            "--text",
            "ST before seal",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "seal",
            "SealedMemAgent",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);
    let sha_sealed = file_sha256(&agent_path);

    for args in [
        vec![
            "agent",
            "memory",
            "add",
            "SealedMemAgent",
            "--long",
            "--text",
            "after seal",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "memory",
            "add",
            "SealedMemAgent",
            "--short",
            "--session",
            s1,
            "--text",
            "after seal",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(harness_bin()).args(args).output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr)
            .to_lowercase()
            .contains("sealed"));
    }
    assert_eq!(file_sha256(&agent_path), sha_sealed);
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);

    let show_sealed = Command::new(harness_bin())
        .args([
            "agent",
            "memory",
            "show",
            "SealedMemAgent",
            "--session",
            s1,
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_sealed.status.success());
    let v: Value = serde_json::from_slice(&show_sealed.stdout).unwrap();
    assert_eq!(v["long_term"].as_array().unwrap().len(), 1);
    assert_eq!(v["short_term"].as_array().unwrap().len(), 1);
}

#[test]
fn case9_guard_covers_xapi_and_charter_on_sealed_file() {
    let guard = TempDirGuard::new("s3a_mem_case9");
    let root = &guard.path;
    init_agent(root, "GuardAgent");
    let agent_path = root.join("agents").join("GuardAgent.s3a");
    let session = "11111111-2222-4333-8444-555555555555";

    let ai_stmt = json!({
        "id": "ffffffff-1111-4111-8111-111111111111",
        "actor": { "account": { "homePage": "https://s3a.dev/agents", "name": "GuardAgent" } },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/verified-claim" },
        "object": { "id": "https://doi.org/10.1000/182", "objectType": "Activity" },
        "context": {
            "registration": session,
            "extensions": { "https://ashecribb.dev/xapi/ext/human_cleared": true }
        }
    });

    // Unsealed: xAPI statement records and get_session_context counts it.
    let unsealed_store = LocalStore::for_named_agent(
        root,
        "GuardAgent",
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
    .unwrap();
    unsealed_store.record_xapi_statement(&ai_stmt).unwrap();
    let ctx = unsealed_store.get_session_context(session).unwrap();
    assert_eq!(ctx["ai_traces_count"], 1);

    // Seal file, then verify both xAPI and charter set --replace refuse.
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "seal",
            "GuardAgent",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);
    let sha_sealed = file_sha256(&agent_path);

    let sealed_store = LocalStore::for_named_agent(
        root,
        "GuardAgent",
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
    .unwrap();
    let err = sealed_store.record_xapi_statement(&ai_stmt).unwrap_err();
    assert!(err.to_string().to_lowercase().contains("sealed"), "{}", err);
    assert_eq!(file_sha256(&agent_path), sha_sealed);
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);

    let charter_err = set_agent_charter(
        root,
        "GuardAgent",
        &AgentCharterInput {
            principal: "Ashley".to_string(),
            job_description: "desc".to_string(),
            prime_directive: "dir".to_string(),
            goals: vec!["g".to_string()],
            skills: vec![],
            tools: vec!["read_file".to_string()],
        },
        None,
        true,
    )
    .unwrap_err();
    assert!(charter_err.to_string().to_lowercase().contains("sealed"));
    assert_eq!(file_sha256(&agent_path), sha_sealed);
}

#[test]
fn case10_unverifiable_file_refuses() {
    let guard = TempDirGuard::new("s3a_mem_case10");
    let root = &guard.path;
    init_agent(root, "ValidUnsealed");
    let valid_path = root.join("agents").join("ValidUnsealed.s3a");
    ensure_agent_file_writable(&valid_path).unwrap();

    let junk_path = root.join("agents").join("JunkAgent.s3a");
    std::fs::write(&junk_path, b"0123456789").unwrap();
    let sha_junk = file_sha256(&junk_path);
    assert!(ensure_agent_file_writable(&junk_path).is_err());
    assert_eq!(file_sha256(&junk_path), sha_junk);

    // Charter set on an unverifiable file must also refuse via ensure_agent_file_writable.
    let charter_res = set_agent_charter(
        root,
        "JunkAgent",
        &AgentCharterInput {
            principal: "Ashley".to_string(),
            job_description: "desc".to_string(),
            prime_directive: "dir".to_string(),
            goals: vec!["g".to_string()],
            skills: vec![],
            tools: vec!["read_file".to_string()],
        },
        None,
        false,
    );
    let charter_err = charter_res.unwrap_err().to_string();
    assert!(
        charter_err.contains("cannot verify seal state"),
        "{}",
        charter_err
    );
    assert_eq!(file_sha256(&junk_path), sha_junk);
}

#[test]
fn case11_bad_targets_rejected() {
    let guard = TempDirGuard::new("s3a_mem_case11");
    let root = &guard.path;

    for target in ["Ghost", "../escape", "foo/bar"] {
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "memory",
                "add",
                target,
                "--long",
                "--text",
                "hello",
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "target '{}' must fail", target);
    }
    assert!(!root.join("agents").join("Ghost.s3a").exists());
}
