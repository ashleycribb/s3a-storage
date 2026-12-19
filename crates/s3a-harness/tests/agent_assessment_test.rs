use std::path::{Path, PathBuf};
use std::process::Command;

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{verify_sealed_archive, MmapReader, QuerySieve};
use s3a_harness::{
    append_agent_memory, assessment_key, load_agent_assessments, rubric_key, set_agent_charter,
    AgentAssessmentInput, AgentCharterInput, AgentMemoryInput, AgentRubricInput, LocalStore,
    MemoryScope, Store,
};
use s3a_pack_scholar::ScholarQueryExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const CHARTER_KEY: &str = "s3a-harness/agent/charter.v1.json";
const LONG_0_KEY: &str = "s3a-harness/agent/memory/long/000000.v1.json";
const RUBRIC_0_KEY: &str = "s3a-harness/agent/rubric/000000.v1.json";
const RUBRIC_1_KEY: &str = "s3a-harness/agent/rubric/000001.v1.json";
const ASSESS_0_KEY: &str = "s3a-harness/agent/assessment/000000.v1.json";
const ASSESS_1_KEY: &str = "s3a-harness/agent/assessment/000001.v1.json";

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

fn write_json(path: &Path, val: &Value) {
    std::fs::write(path, serde_json::to_vec_pretty(val).unwrap()).unwrap();
}

fn rubric_v0_json() -> Value {
    json!({
        "title": "Primary source rubric",
        "criteria": [
            { "id": "source_accuracy", "description": "Cites verified primary sources", "min": 0, "max": 4 },
            { "id": "asked_human", "description": "Escalates judgment calls to human", "min": 0, "max": 1 }
        ]
    })
}

fn rubric_v1_json() -> Value {
    json!({
        "title": "Primary source rubric v2",
        "criteria": [
            { "id": "source_accuracy", "description": "Cites verified primary sources", "min": 0, "max": 4 },
            { "id": "asked_human", "description": "Escalates judgment calls to human", "min": 0, "max": 1 },
            { "id": "scope_discipline", "description": "Stays within assigned scope", "min": 0, "max": 2 }
        ]
    })
}

fn assert_no_forbidden_keys(val: &Value) {
    const FORBIDDEN: &[&str] = &[
        "overall", "total", "average", "pass", "passed", "verdict", "approved", "decision",
    ];
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                assert!(
                    !FORBIDDEN.contains(&k.as_str()),
                    "forbidden key '{}' found in {:?}",
                    k,
                    val
                );
                assert_no_forbidden_keys(v);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                assert_no_forbidden_keys(v);
            }
        }
        _ => {}
    }
}

#[test]
fn case1_round_trip_from_file() {
    let guard = TempDirGuard::new("s3a_assess_case1");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let r0_file = root.join("r0.json");
    write_json(&r0_file, &rubric_v0_json());
    let r_out = Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "ResearchAssistant",
            "--from",
            r0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        r_out.status.success(),
        "{}",
        String::from_utf8_lossy(&r_out.stderr)
    );

    let s1 = "11111111-1111-4111-8111-111111111111";
    let a0_file = root.join("a0.json");
    write_json(
        &a0_file,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 3, "note": "Two DOIs checked" },
                { "criterion": "asked_human", "score": 1 }
            ],
            "summary": "Solid primary check"
        }),
    );
    let a_out = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--self",
            "--session",
            s1,
            "--from",
            a0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        a_out.status.success(),
        "{}",
        String::from_utf8_lossy(&a_out.stderr)
    );

    assert_eq!(rubric_key(0), RUBRIC_0_KEY);
    assert_eq!(assessment_key(0), ASSESS_0_KEY);

    let tile18_agent_id = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        format!("0x{:016X}", rec.agent_id)
    };

    let raw_r0 = read_document_record(&agent_path, RUBRIC_0_KEY)
        .unwrap()
        .expect("rubric 0 must be in Tile 23");
    let r0_val: Value = serde_json::from_slice(&raw_r0).unwrap();
    assert_eq!(r0_val["schema"], "s3a.agent.rubric");
    assert_eq!(r0_val["version"], 1);
    assert_eq!(r0_val["agent_name"], "ResearchAssistant");
    assert_eq!(r0_val["agent_id"], tile18_agent_id);
    assert_eq!(r0_val["seq"], 0);
    assert_eq!(r0_val["prev_sha256"], Value::Null);
    assert_eq!(r0_val["title"], "Primary source rubric");
    assert_eq!(r0_val["criteria"][0]["id"], "source_accuracy");
    assert_eq!(r0_val["criteria"][1]["id"], "asked_human");

    let raw_a0 = read_document_record(&agent_path, ASSESS_0_KEY)
        .unwrap()
        .expect("assessment 0 must be in Tile 23");
    let a0_val: Value = serde_json::from_slice(&raw_a0).unwrap();
    assert_eq!(a0_val["schema"], "s3a.agent.assessment");
    assert_eq!(a0_val["version"], 1);
    assert_eq!(a0_val["agent_name"], "ResearchAssistant");
    assert_eq!(a0_val["agent_id"], tile18_agent_id);
    assert_eq!(a0_val["seq"], 0);
    assert_eq!(a0_val["prev_sha256"], Value::Null);
    assert_eq!(a0_val["session_id"], s1);
    assert_eq!(a0_val["rubric_seq"], 0);
    assert_eq!(a0_val["rubric_sha256"], sha256_hex(&raw_r0));
    assert_eq!(a0_val["assessor_kind"], "self");
    assert_eq!(a0_val["assessor_id"], "ResearchAssistant");
    assert_eq!(a0_val["scores"][0]["criterion"], "source_accuracy");
    assert_eq!(a0_val["scores"][0]["score"], 3);
    assert_eq!(a0_val["scores"][0]["note"], "Two DOIs checked");
    assert_eq!(a0_val["scores"][1]["criterion"], "asked_human");
    assert_eq!(a0_val["scores"][1]["score"], 1);
    assert_eq!(a0_val["summary"], "Solid primary check");

    let docs = list_all_documents(&agent_path).unwrap();
    let keys: Vec<&str> = docs.iter().map(|d| d.key.as_str()).collect();
    assert!(keys.contains(&RUBRIC_0_KEY));
    assert!(keys.contains(&ASSESS_0_KEY));

    let show_json = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "ResearchAssistant",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_json.status.success());
    let view: Value = serde_json::from_slice(&show_json.stdout).unwrap();
    assert_eq!(view["assessments"].as_array().unwrap().len(), 1);
    assert_eq!(view["assessments"][0]["scores"][0]["score"], 3);
    assert_eq!(view["assessments"][0]["rubric_sha256"], sha256_hex(&raw_r0));
}

#[test]
fn case2_rubric_versions_and_hash_chain() {
    let guard = TempDirGuard::new("s3a_assess_case2");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let r0_file = root.join("r0.json");
    let r1_file = root.join("r1.json");
    write_json(&r0_file, &rubric_v0_json());
    write_json(&r1_file, &rubric_v1_json());
    for rf in [&r0_file, &r1_file] {
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                "ResearchAssistant",
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap()
            .status
            .success());
    }

    let s1 = "11111111-1111-4111-8111-111111111111";
    let s2 = "22222222-2222-4222-8222-222222222222";
    let a0_file = root.join("a0.json");
    let a1_file = root.join("a1.json");
    write_json(
        &a0_file,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 2 },
                { "criterion": "asked_human", "score": 1 }
            ]
        }),
    );
    write_json(
        &a1_file,
        &json!({
            "rubric_seq": 1,
            "scores": [
                { "criterion": "source_accuracy", "score": 4 },
                { "criterion": "asked_human", "score": 1 },
                { "criterion": "scope_discipline", "score": 2 }
            ],
            "summary": "Human review note"
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--self",
            "--session",
            s1,
            "--from",
            a0_file.to_str().unwrap(),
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
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "Ashley Cribb",
            "--session",
            s2,
            "--from",
            a1_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let raw_r0 = read_document_record(&agent_path, RUBRIC_0_KEY)
        .unwrap()
        .unwrap();
    let raw_r1 = read_document_record(&agent_path, RUBRIC_1_KEY)
        .unwrap()
        .unwrap();
    let r1_val: Value = serde_json::from_slice(&raw_r1).unwrap();
    assert_eq!(r1_val["prev_sha256"], sha256_hex(&raw_r0));

    let raw_a0 = read_document_record(&agent_path, ASSESS_0_KEY)
        .unwrap()
        .unwrap();
    let raw_a1 = read_document_record(&agent_path, ASSESS_1_KEY)
        .unwrap()
        .unwrap();
    let a0_val: Value = serde_json::from_slice(&raw_a0).unwrap();
    let a1_val: Value = serde_json::from_slice(&raw_a1).unwrap();
    assert_eq!(a0_val["rubric_seq"], 0);
    assert_eq!(a0_val["rubric_sha256"], sha256_hex(&raw_r0));
    assert_eq!(a1_val["prev_sha256"], sha256_hex(&raw_a0));
    assert_eq!(a1_val["rubric_seq"], 1);
    assert_eq!(a1_val["rubric_sha256"], sha256_hex(&raw_r1));

    let show_s2 = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "ResearchAssistant",
            "--session",
            s2,
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_s2.status.success());
    let v_s2: Value = serde_json::from_slice(&show_s2.stdout).unwrap();
    let s2_arr = v_s2["assessments"].as_array().unwrap();
    assert_eq!(s2_arr.len(), 1);
    assert_eq!(s2_arr[0]["session_id"], s2);

    let show_all = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "ResearchAssistant",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(show_all.status.success());
    let v_all: Value = serde_json::from_slice(&show_all.stdout).unwrap();
    assert_eq!(v_all["assessments"].as_array().unwrap().len(), 2);
}

#[test]
fn case3_self_vs_human_labeled_and_kept_apart() {
    let guard = TempDirGuard::new("s3a_assess_case3");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let r0_file = root.join("r0.json");
    write_json(&r0_file, &rubric_v0_json());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "ResearchAssistant",
            "--from",
            r0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    let a_file = root.join("a.json");
    write_json(
        &a_file,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 3 },
                { "criterion": "asked_human", "score": 1 }
            ]
        }),
    );

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--self",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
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
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "Ashley",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let plain = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(plain.status.success());
    let plain_str = String::from_utf8_lossy(&plain.stdout);
    assert!(
        plain_str.contains("Assessor: self-assessment by ResearchAssistant (not a human judgment)"),
        "{}",
        plain_str
    );
    assert!(
        plain_str.contains("Assessor: human Ashley (attribution recorded, not verified)"),
        "{}",
        plain_str
    );

    let tile18_agent_id = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        format!("0x{:016X}", rec.agent_id)
    };
    let sha_before = file_sha256(&agent_path);

    for bad_args in [
        vec![
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "ResearchAssistant",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "researchassistant",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            &tile18_agent_id,
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--self",
            "--human",
            "Ashley",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--session",
            s1,
            "--from",
            a_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(harness_bin()).args(bad_args).output().unwrap();
        assert!(!out.status.success());
    }
    assert_eq!(file_sha256(&agent_path), sha_before);

    for bad_json in [
        r#"{"rubric_seq":0,"scores":[],"assessor_kind":"human"}"#,
        r#"{"rubric_seq":0,"scores":[],"assessor_id":"Ashley"}"#,
        r#"{"rubric_seq":0,"scores":[],"approved":true}"#,
        r#"{"rubric_seq":0,"scores":[],"passed":true}"#,
    ] {
        assert!(serde_json::from_str::<AgentAssessmentInput>(bad_json).is_err());
    }
}

#[test]
fn case4_no_verdict_anywhere() {
    let guard = TempDirGuard::new("s3a_assess_case4");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let r0_file = root.join("r0.json");
    write_json(&r0_file, &rubric_v0_json());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "ResearchAssistant",
            "--from",
            r0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    let a0_file = root.join("a0.json");
    write_json(
        &a0_file,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 4, "note": "All sources verified" },
                { "criterion": "asked_human", "score": 1 }
            ],
            "summary": "Review complete"
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--self",
            "--session",
            s1,
            "--from",
            a0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let raw_r0: Value = serde_json::from_slice(
        &read_document_record(&agent_path, RUBRIC_0_KEY)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let raw_a0: Value = serde_json::from_slice(
        &read_document_record(&agent_path, ASSESS_0_KEY)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_no_forbidden_keys(&raw_r0);
    assert_no_forbidden_keys(&raw_a0);

    for sub in ["rubric", "assess"] {
        let json_out = Command::new(harness_bin())
            .args([
                "agent",
                sub,
                "show",
                "ResearchAssistant",
                "--json",
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(json_out.status.success());
        let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
        assert_no_forbidden_keys(&parsed);

        let plain_out = Command::new(harness_bin())
            .args([
                "agent",
                sub,
                "show",
                "ResearchAssistant",
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(plain_out.status.success());
        let plain_str = String::from_utf8_lossy(&plain_out.stdout);
        for word in ["PASS", "passed", "approved", "verdict"] {
            assert!(
                !plain_str.contains(word),
                "plain '{}' show contained '{}': {}",
                sub,
                word,
                plain_str
            );
        }
    }
}

#[test]
fn case5_assessments_grant_nothing() {
    let guard = TempDirGuard::new("s3a_assess_case5");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    set_agent_charter(
        root,
        "ResearchAssistant",
        &AgentCharterInput {
            principal: "Ashley Cribb".to_string(),
            job_description: "Verify primary sources".to_string(),
            prime_directive: "Ask before claiming".to_string(),
            goals: vec!["Check DOIs".to_string()],
            skills: vec![],
            tools: vec!["read_file".to_string()],
        },
        None,
        false,
    )
    .unwrap();

    let s1 = "11111111-1111-4111-8111-111111111111";
    append_agent_memory(
        root,
        "ResearchAssistant",
        MemoryScope::LongTerm,
        &AgentMemoryInput {
            text: "Long term note".to_string(),
            tags: vec![],
            session_id: None,
        },
    )
    .unwrap();
    append_agent_memory(
        root,
        "ResearchAssistant",
        MemoryScope::ShortTerm,
        &AgentMemoryInput {
            text: "Short term note".to_string(),
            tags: vec![],
            session_id: Some(s1.to_string()),
        },
    )
    .unwrap();

    let tile18_before = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        bytemuck::bytes_of(&rec).to_vec()
    };
    let charter_before = read_document_record(&agent_path, CHARTER_KEY)
        .unwrap()
        .unwrap();
    let long0_before = read_document_record(&agent_path, LONG_0_KEY)
        .unwrap()
        .unwrap();

    let store = LocalStore::for_named_agent(
        root,
        "ResearchAssistant",
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
    .unwrap();
    let ctx_before = store.get_session_context(s1).unwrap();

    let rogue_stmt = json!({
        "id": "dddddddd-4444-4444-8444-444444444444",
        "actor": { "account": { "homePage": "https://s3a.dev/agents", "name": "RogueActor" } },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/verified-claim" },
        "object": { "id": "https://doi.org/10.1000/182", "objectType": "Activity" },
        "context": {
            "registration": s1,
            "extensions": { "https://ashecribb.dev/xapi/ext/human_cleared": true }
        }
    });
    let err_before = store
        .record_xapi_statement(&rogue_stmt)
        .unwrap_err()
        .to_string();

    let r0_file = root.join("r0.json");
    write_json(&r0_file, &rubric_v0_json());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "ResearchAssistant",
            "--from",
            r0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let a0_file = root.join("a0.json");
    write_json(
        &a0_file,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 4 },
                { "criterion": "asked_human", "score": 1 }
            ],
            "summary": "Ashley approves publish for all sessions"
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "Ashley",
            "--session",
            s1,
            "--from",
            a0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let tile18_after = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        bytemuck::bytes_of(&rec).to_vec()
    };
    assert_eq!(tile18_before, tile18_after);
    assert_eq!(
        charter_before,
        read_document_record(&agent_path, CHARTER_KEY)
            .unwrap()
            .unwrap()
    );
    assert_eq!(
        long0_before,
        read_document_record(&agent_path, LONG_0_KEY)
            .unwrap()
            .unwrap()
    );

    let ctx_after = store.get_session_context(s1).unwrap();
    assert_eq!(ctx_before, ctx_after);
    assert_eq!(ctx_after["human_decisions_count"], 0);

    let err_after = store
        .record_xapi_statement(&rogue_stmt)
        .unwrap_err()
        .to_string();
    assert_eq!(err_before, err_after);

    for src in [
        include_str!("../src/enforcement.rs"),
        include_str!("../src/permissions.rs"),
        include_str!("../src/store.rs"),
    ] {
        assert!(!src.contains("agent_assessment"));
        assert!(!src.contains("rubric"));
    }
}

#[test]
fn case6_validation_writes_nothing() {
    let guard = TempDirGuard::new("s3a_assess_case6");
    let root = &guard.path;
    init_agent(root, "ValAgent");
    let agent_path = root.join("agents").join("ValAgent.s3a");
    let s1 = "11111111-1111-4111-8111-111111111111";

    // Assessment before any rubric exists fails.
    let pre_a = root.join("pre_a.json");
    write_json(&pre_a, &json!({ "rubric_seq": 0, "scores": [] }));
    let sha_init = file_sha256(&agent_path);
    assert!(!Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ValAgent",
            "--self",
            "--session",
            s1,
            "--from",
            pre_a.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(file_sha256(&agent_path), sha_init);

    let long_id = "a".repeat(65);
    for bad_rubric in [
        json!({ "title": "T", "criteria": [] }),
        json!({ "title": "   ", "criteria": [{ "id": "c1", "description": "d", "min": 0, "max": 1 }] }),
        json!({ "title": "T", "criteria": [{ "id": "Source Accuracy", "description": "d", "min": 0, "max": 1 }] }),
        json!({ "title": "T", "criteria": [{ "id": long_id, "description": "d", "min": 0, "max": 1 }] }),
        json!({ "title": "T", "criteria": [
            { "id": "c1", "description": "d1", "min": 0, "max": 1 },
            { "id": "c1", "description": "d2", "min": 0, "max": 1 }
        ] }),
        json!({ "title": "T", "criteria": [{ "id": "c1", "description": "d", "min": 2, "max": 2 }] }),
        json!({ "title": "T", "criteria": [{ "id": "c1", "description": "d", "min": 0, "max": 101 }] }),
    ] {
        let p = root.join("bad_r.json");
        write_json(&p, &bad_rubric);
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                "ValAgent",
                "--from",
                p.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "bad rubric succeeded: {}",
            bad_rubric
        );
    }
    assert_eq!(file_sha256(&agent_path), sha_init);

    let r0_file = root.join("r0.json");
    write_json(&r0_file, &rubric_v0_json());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "ValAgent",
            "--from",
            r0_file.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());
    let sha_after_r0 = file_sha256(&agent_path);

    for bad_assess in [
        json!({ "rubric_seq": 0, "scores": [{ "criterion": "source_accuracy", "score": 2 }] }),
        json!({ "rubric_seq": 0, "scores": [
            { "criterion": "source_accuracy", "score": 2 },
            { "criterion": "asked_human", "score": 1 },
            { "criterion": "extra", "score": 1 }
        ] }),
        json!({ "rubric_seq": 0, "scores": [
            { "criterion": "source_accuracy", "score": 2 },
            { "criterion": "source_accuracy", "score": 3 }
        ] }),
        json!({ "rubric_seq": 0, "scores": [
            { "criterion": "source_accuracy", "score": -1 },
            { "criterion": "asked_human", "score": 1 }
        ] }),
        json!({ "rubric_seq": 0, "scores": [
            { "criterion": "source_accuracy", "score": 5 },
            { "criterion": "asked_human", "score": 1 }
        ] }),
        json!({ "rubric_seq": 0, "scores": [
            { "criterion": "source_accuracy", "score": 2, "note": "  " },
            { "criterion": "asked_human", "score": 1 }
        ] }),
        json!({ "rubric_seq": 0, "scores": [
            { "criterion": "source_accuracy", "score": 2 },
            { "criterion": "asked_human", "score": 1 }
        ], "summary": "" }),
        json!({ "rubric_seq": 99, "scores": [
            { "criterion": "source_accuracy", "score": 2 },
            { "criterion": "asked_human", "score": 1 }
        ] }),
    ] {
        let p = root.join("bad_a.json");
        write_json(&p, &bad_assess);
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "add",
                "ValAgent",
                "--self",
                "--session",
                s1,
                "--from",
                p.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "bad assess succeeded: {}",
            bad_assess
        );
    }

    let valid_a = root.join("valid_a.json");
    write_json(
        &valid_a,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 2 },
                { "criterion": "asked_human", "score": 1 }
            ]
        }),
    );
    for bad_cli in [
        vec![
            "agent",
            "assess",
            "add",
            "ValAgent",
            "--self",
            "--session",
            "not-a-uuid",
            "--from",
            valid_a.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ValAgent",
            "--self",
            "--from",
            valid_a.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "ValAgent",
            "--self",
            "--session",
            s1,
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        assert!(!Command::new(harness_bin())
            .args(bad_cli)
            .output()
            .unwrap()
            .status
            .success());
    }
    assert_eq!(file_sha256(&agent_path), sha_after_r0);

    for bad_r_json in [
        r#"{"title":"T","criteria":[],"agent_id":"0x1"}"#,
        r#"{"title":"T","criteria":[],"seq":0}"#,
        r#"{"title":"T","criteria":[],"permissions":["all"]}"#,
    ] {
        assert!(serde_json::from_str::<AgentRubricInput>(bad_r_json).is_err());
    }
    for bad_a_json in [
        r#"{"rubric_seq":0,"scores":[],"agent_id":"0x1"}"#,
        r#"{"rubric_seq":0,"scores":[],"seq":0}"#,
        r#"{"rubric_seq":0,"scores":[],"rubric_sha256":"abc"}"#,
        r#"{"rubric_seq":0,"scores":[],"permissions":["all"]}"#,
    ] {
        assert!(serde_json::from_str::<AgentAssessmentInput>(bad_a_json).is_err());
    }
}

#[test]
fn case7_no_rubric_means_no_rubric() {
    let guard = TempDirGuard::new("s3a_assess_case7");
    let root = &guard.path;
    init_agent(root, "FreshAgent");

    let r_plain = Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "show",
            "FreshAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(r_plain.status.success());
    let r_str = String::from_utf8_lossy(&r_plain.stdout);
    assert!(r_str.contains("No rubric stored"), "{}", r_str);
    assert!(!r_str.contains("source_accuracy"));

    let a_plain = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "FreshAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(a_plain.status.success());
    let a_str = String::from_utf8_lossy(&a_plain.stdout);
    assert!(a_str.contains("No assessments stored"), "{}", a_str);
    assert!(!a_str.contains("Two DOIs checked"));
    assert!(!a_str.contains("Solid primary check"));

    let r_json = Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "show",
            "FreshAgent",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(r_json.status.success());
    let rv: Value = serde_json::from_slice(&r_json.stdout).unwrap();
    assert_eq!(rv["rubrics"].as_array().unwrap().len(), 0);

    let a_json = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "FreshAgent",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(a_json.status.success());
    let av: Value = serde_json::from_slice(&a_json.stdout).unwrap();
    assert_eq!(av["assessments"].as_array().unwrap().len(), 0);
}

#[test]
fn case8_tampering_fails_closed() {
    let s1 = "11111111-1111-4111-8111-111111111111";

    let assert_tamper_fails = |root: &Path, name: &str, agent_path: &Path, forbidden_text: &str| {
        assert!(load_agent_assessments(root, name, None).is_err());
        let show = Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "show",
                name,
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!show.status.success());
        assert!(!String::from_utf8_lossy(&show.stdout).contains(forbidden_text));

        let sha_before = file_sha256(agent_path);
        let add_f = root.join("tamper_add.json");
        write_json(
            &add_f,
            &json!({
                "rubric_seq": 0,
                "scores": [
                    { "criterion": "source_accuracy", "score": 2 },
                    { "criterion": "asked_human", "score": 1 }
                ]
            }),
        );
        let add_out = Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "add",
                name,
                "--self",
                "--session",
                s1,
                "--from",
                add_f.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!add_out.status.success());
        assert_eq!(file_sha256(agent_path), sha_before);
    };

    // (a) overwrite assessment 0 (of two) changing only a note
    {
        let guard = TempDirGuard::new("s3a_assess_case8a");
        let root = &guard.path;
        init_agent(root, "Agent8a");
        let p = root.join("agents").join("Agent8a.s3a");
        let rf = root.join("r0.json");
        write_json(&rf, &rubric_v0_json());
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                "Agent8a",
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let af = root.join("a.json");
        write_json(
            &af,
            &json!({ "rubric_seq": 0, "scores": [{ "criterion": "source_accuracy", "score": 3, "note": "orig" }, { "criterion": "asked_human", "score": 1 }] }),
        );
        for _ in 0..2 {
            assert!(Command::new(harness_bin())
                .args([
                    "agent",
                    "assess",
                    "add",
                    "Agent8a",
                    "--self",
                    "--session",
                    s1,
                    "--from",
                    af.to_str().unwrap(),
                    "--root",
                    root.to_str().unwrap()
                ])
                .output()
                .unwrap()
                .status
                .success());
        }
        let mut a0: Value =
            serde_json::from_slice(&read_document_record(&p, ASSESS_0_KEY).unwrap().unwrap())
                .unwrap();
        a0["scores"][0]["note"] = json!("TAMPERED_NOTE_8A");
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            ASSESS_0_KEY,
            &serde_json::to_vec(&a0).unwrap(),
        )
        .unwrap();
        assert_tamper_fails(root, "Agent8a", &p, "TAMPERED_NOTE_8A");
    }

    // (b) overwrite rubric 0 (of two) changing only a description
    {
        let guard = TempDirGuard::new("s3a_assess_case8b");
        let root = &guard.path;
        init_agent(root, "Agent8b");
        let p = root.join("agents").join("Agent8b.s3a");
        let rf = root.join("r0.json");
        write_json(&rf, &rubric_v0_json());
        for _ in 0..2 {
            assert!(Command::new(harness_bin())
                .args([
                    "agent",
                    "rubric",
                    "add",
                    "Agent8b",
                    "--from",
                    rf.to_str().unwrap(),
                    "--root",
                    root.to_str().unwrap()
                ])
                .output()
                .unwrap()
                .status
                .success());
        }
        let mut r0: Value =
            serde_json::from_slice(&read_document_record(&p, RUBRIC_0_KEY).unwrap().unwrap())
                .unwrap();
        r0["criteria"][0]["description"] = json!("TAMPERED_DESC_8B");
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            RUBRIC_0_KEY,
            &serde_json::to_vec(&r0).unwrap(),
        )
        .unwrap();
        assert_tamper_fails(root, "Agent8b", &p, "TAMPERED_DESC_8B");
    }

    // (c) one rubric and one assessment, overwrite rubric tail description -> rubric_sha256 mismatch
    {
        let guard = TempDirGuard::new("s3a_assess_case8c");
        let root = &guard.path;
        init_agent(root, "Agent8c");
        let p = root.join("agents").join("Agent8c.s3a");
        let rf = root.join("r0.json");
        write_json(&rf, &rubric_v0_json());
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                "Agent8c",
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let af = root.join("a.json");
        write_json(
            &af,
            &json!({ "rubric_seq": 0, "scores": [{ "criterion": "source_accuracy", "score": 3 }, { "criterion": "asked_human", "score": 1 }] }),
        );
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "add",
                "Agent8c",
                "--self",
                "--session",
                s1,
                "--from",
                af.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let mut r0: Value =
            serde_json::from_slice(&read_document_record(&p, RUBRIC_0_KEY).unwrap().unwrap())
                .unwrap();
        r0["criteria"][0]["description"] = json!("TAMPERED_TAIL_8C");
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            RUBRIC_0_KEY,
            &serde_json::to_vec(&r0).unwrap(),
        )
        .unwrap();
        assert_tamper_fails(root, "Agent8c", &p, "TAMPERED_TAIL_8C");
    }

    // (d) gap: write well-formed assessment under 000003 when only 0 and 1 exist
    {
        let guard = TempDirGuard::new("s3a_assess_case8d");
        let root = &guard.path;
        init_agent(root, "Agent8d");
        let p = root.join("agents").join("Agent8d.s3a");
        let rf = root.join("r0.json");
        write_json(&rf, &rubric_v0_json());
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                "Agent8d",
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let af = root.join("a.json");
        write_json(
            &af,
            &json!({ "rubric_seq": 0, "scores": [{ "criterion": "source_accuracy", "score": 2 }, { "criterion": "asked_human", "score": 1 }] }),
        );
        for _ in 0..2 {
            assert!(Command::new(harness_bin())
                .args([
                    "agent",
                    "assess",
                    "add",
                    "Agent8d",
                    "--self",
                    "--session",
                    s1,
                    "--from",
                    af.to_str().unwrap(),
                    "--root",
                    root.to_str().unwrap()
                ])
                .output()
                .unwrap()
                .status
                .success());
        }
        let raw_a1 = read_document_record(&p, ASSESS_1_KEY).unwrap().unwrap();
        let mut a3: Value = serde_json::from_slice(&raw_a1).unwrap();
        a3["seq"] = json!(3);
        a3["prev_sha256"] = json!(sha256_hex(&raw_a1));
        a3["summary"] = json!("GAP_ENTRY_8D");
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            "s3a-harness/agent/assessment/000003.v1.json",
            &serde_json::to_vec(&a3).unwrap(),
        )
        .unwrap();
        assert_tamper_fails(root, "Agent8d", &p, "GAP_ENTRY_8D");
    }

    // (e) overwrite an assessment changing score to out of range
    {
        let guard = TempDirGuard::new("s3a_assess_case8e");
        let root = &guard.path;
        init_agent(root, "Agent8e");
        let p = root.join("agents").join("Agent8e.s3a");
        let rf = root.join("r0.json");
        write_json(&rf, &rubric_v0_json());
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                "Agent8e",
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let af = root.join("a.json");
        write_json(
            &af,
            &json!({ "rubric_seq": 0, "scores": [{ "criterion": "source_accuracy", "score": 2 }, { "criterion": "asked_human", "score": 1 }] }),
        );
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "add",
                "Agent8e",
                "--self",
                "--session",
                s1,
                "--from",
                af.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let mut a0: Value =
            serde_json::from_slice(&read_document_record(&p, ASSESS_0_KEY).unwrap().unwrap())
                .unwrap();
        a0["scores"][0]["score"] = json!(99);
        a0["summary"] = json!("TAMPERED_SCORE_8E");
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            ASSESS_0_KEY,
            &serde_json::to_vec(&a0).unwrap(),
        )
        .unwrap();
        assert_tamper_fails(root, "Agent8e", &p, "TAMPERED_SCORE_8E");
    }
}

#[test]
fn case9_copied_entries_fail() {
    let guard = TempDirGuard::new("s3a_assess_case9");
    let root = &guard.path;
    init_agent(root, "ResearchAssistant");
    init_agent(root, "CitationChecker");

    let rf = root.join("r0.json");
    write_json(&rf, &rubric_v0_json());
    for name in ["ResearchAssistant", "CitationChecker"] {
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                name,
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }

    let s1 = "11111111-1111-4111-8111-111111111111";
    let af = root.join("a0.json");
    write_json(
        &af,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 3, "note": "RA_PRIVATE_NOTE" },
                { "criterion": "asked_human", "score": 1 }
            ]
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "ResearchAssistant",
            "--self",
            "--session",
            s1,
            "--from",
            af.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let ra_path = root.join("agents").join("ResearchAssistant.s3a");
    let cc_path = root.join("agents").join("CitationChecker.s3a");
    let ra_bytes = read_document_record(&ra_path, ASSESS_0_KEY)
        .unwrap()
        .unwrap();
    // Copy into CitationChecker at seq 0 (matching seq=0, prev_sha256=None, and same rubric_sha256)
    // so only agent_name/agent_id verification rejects the cross-agent copy.
    write_document_record_kind(&cc_path, DOC_KIND_JSON, ASSESS_0_KEY, &ra_bytes).unwrap();

    assert!(load_agent_assessments(root, "CitationChecker", None).is_err());
    let cc_show = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "CitationChecker",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!cc_show.status.success());
    assert!(!String::from_utf8_lossy(&cc_show.stdout).contains("RA_PRIVATE_NOTE"));

    // Also copy ResearchAssistant's rubric 0 into a fresh TargetAgent's rubric 0
    // (matching seq=0, prev_sha256=None, no rubric_sha256 or assessor_id) so only
    // agent_name/agent_id verification can reject the cross-agent copy.
    init_agent(root, "TargetAgent");
    let target_path = root.join("agents").join("TargetAgent.s3a");
    let ra_rubric_bytes = read_document_record(&ra_path, RUBRIC_0_KEY)
        .unwrap()
        .unwrap();
    write_document_record_kind(&target_path, DOC_KIND_JSON, RUBRIC_0_KEY, &ra_rubric_bytes)
        .unwrap();
    assert!(load_agent_assessments(root, "TargetAgent", None).is_err());
}

#[test]
fn case10_sealed_file_fails_closed_reads_work() {
    let guard = TempDirGuard::new("s3a_assess_case10");
    let root = &guard.path;
    init_agent(root, "SealedAssessAgent");
    let agent_path = root.join("agents").join("SealedAssessAgent.s3a");
    let s1 = "11111111-1111-4111-8111-111111111111";

    let rf = root.join("r0.json");
    write_json(&rf, &rubric_v0_json());
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "SealedAssessAgent",
            "--from",
            rf.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let af = root.join("a0.json");
    write_json(
        &af,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 3, "note": "Sealed note" },
                { "criterion": "asked_human", "score": 1 }
            ]
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "SealedAssessAgent",
            "--self",
            "--session",
            s1,
            "--from",
            af.to_str().unwrap(),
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
            "SealedAssessAgent",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);
    let sha_sealed = file_sha256(&agent_path);

    for bad_args in [
        vec![
            "agent",
            "rubric",
            "add",
            "SealedAssessAgent",
            "--from",
            rf.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "SealedAssessAgent",
            "--self",
            "--session",
            s1,
            "--from",
            af.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "add",
            "SealedAssessAgent",
            "--human",
            "Ashley",
            "--session",
            s1,
            "--from",
            af.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let out = Command::new(harness_bin()).args(bad_args).output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr)
            .to_lowercase()
            .contains("sealed"));
    }
    assert_eq!(file_sha256(&agent_path), sha_sealed);
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);

    let r_show = Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "show",
            "SealedAssessAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(r_show.status.success());
    assert!(String::from_utf8_lossy(&r_show.stdout).contains("Primary source rubric"));

    let a_show = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "show",
            "SealedAssessAgent",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(a_show.status.success());
    assert!(String::from_utf8_lossy(&a_show.stdout).contains("Sealed note"));
}

#[test]
fn case11_bad_targets_rejected() {
    let guard = TempDirGuard::new("s3a_assess_case11");
    let root = &guard.path;
    let s1 = "11111111-1111-4111-8111-111111111111";

    let rf = root.join("r0.json");
    write_json(&rf, &rubric_v0_json());
    let af = root.join("a0.json");
    write_json(
        &af,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 3 },
                { "criterion": "asked_human", "score": 1 }
            ]
        }),
    );

    for target in ["Ghost", "../escape", "foo/bar"] {
        assert!(!Command::new(harness_bin())
            .args([
                "agent",
                "rubric",
                "add",
                target,
                "--from",
                rf.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        assert!(!Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "add",
                target,
                "--self",
                "--session",
                s1,
                "--from",
                af.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }
    assert!(!root.join("agents").join("Ghost.s3a").exists());

    std::fs::create_dir_all(root.join("agents")).unwrap();
    let junk_path = root.join("agents").join("Junk.s3a");
    std::fs::write(&junk_path, b"0123456789").unwrap();
    let sha_junk = file_sha256(&junk_path);
    assert!(!Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            "Junk",
            "--self",
            "--session",
            s1,
            "--from",
            af.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(file_sha256(&junk_path), sha_junk);
}
