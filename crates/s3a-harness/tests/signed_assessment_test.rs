use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, verify_sealed_archive, MmapReader, QuerySieve, SealOptionsV2};
use s3a_harness::{
    append_agent_memory, assessment_signature_key, human_key_record_key, human_registry_path,
    load_agent_assessments, load_human_keys, set_agent_charter, sign_agent_assessment,
    signed_assessment_message, AgentCharterInput, AgentMemoryInput, LocalStore, MemoryScope, Store,
};
use s3a_pack_scholar::ScholarQueryExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const CHARTER_KEY: &str = "s3a-harness/agent/charter.v1.json";
const LONG_0_KEY: &str = "s3a-harness/agent/memory/long/000000.v1.json";
const RUBRIC_0_KEY: &str = "s3a-harness/agent/rubric/000000.v1.json";
const ASSESS_0_KEY: &str = "s3a-harness/agent/assessment/000000.v1.json";
const SIG_0_KEY: &str = "s3a-harness/agent/assessment-signature/000000.v1.json";
const SIG_1_KEY: &str = "s3a-harness/agent/assessment-signature/000001.v1.json";
const REG_0_KEY: &str = "s3a-harness/human/key/000000.v1.json";
const REG_1_KEY: &str = "s3a-harness/human/key/000001.v1.json";

const ASHLEY_SEED: [u8; 32] = [0x11; 32];
const BOB_SEED: [u8; 32] = [0x22; 32];
const ASHLEY_SEED_2: [u8; 32] = [0x33; 32];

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

fn write_keypair_files(dir: &Path, stem: &str, seed: &[u8; 32]) -> (PathBuf, PathBuf, String) {
    let sk = SigningKey::from_bytes(seed);
    let vk_hex = hex::encode(sk.verifying_key().to_bytes());
    let key_path = dir.join(format!("{}.key", stem));
    let pub_path = dir.join(format!("{}.pub", stem));
    std::fs::write(&key_path, format!("{}\n", hex::encode(seed))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    std::fs::write(&pub_path, format!("{}\n", vk_hex)).unwrap();
    (key_path, pub_path, vk_hex)
}

fn init_scholar_agent(root: &Path, name: &str) {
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

fn setup_agent_with_human_assessment(
    root: &Path,
    agent_name: &str,
    human_id: &str,
    session_id: &str,
) {
    init_scholar_agent(root, agent_name);
    let r0 = root.join(format!("{}_r0.json", agent_name));
    write_json(
        &r0,
        &json!({
            "title": "Scholar verification rubric",
            "criteria": [
                { "id": "source_accuracy", "description": "Verifies primary sources", "min": 0, "max": 4 },
                { "id": "asked_human", "description": "Escalates judgment calls", "min": 0, "max": 1 }
            ]
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            agent_name,
            "--from",
            r0.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let a0 = root.join(format!("{}_a0.json", agent_name));
    write_json(
        &a0,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 3, "note": "Checked two DOIs" },
                { "criterion": "asked_human", "score": 1 }
            ],
            "summary": "Reviewed primary evidence"
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "add",
            agent_name,
            "--human",
            human_id,
            "--session",
            session_id,
            "--from",
            a0.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());
}

fn expected_signed_msg(
    agent_name: &str,
    agent_id: &str,
    assessment_seq: usize,
    assessment_sha256: &str,
    human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    format!(
        "s3a.agent.assessment.signature.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         assessment_seq={}\n\
         assessment_sha256={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        agent_name, agent_id, assessment_seq, assessment_sha256, human_id, public_key_hex
    )
    .into_bytes()
}

#[test]
fn case1_registry_round_trip_from_file() {
    let guard = TempDirGuard::new("s3a_sig_case1");
    let root = &guard.path;
    let (_, ashley_pub, ashley_vk_hex) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (_, bob_pub, bob_vk_hex) = write_keypair_files(root, "bob", &BOB_SEED);

    let add_a = Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        add_a.status.success(),
        "{}",
        String::from_utf8_lossy(&add_a.stderr)
    );

    let reg_path = human_registry_path(root);
    assert_eq!(reg_path, root.join("humans").join("registry.s3a"));
    assert_eq!(human_key_record_key(0), REG_0_KEY);
    assert_eq!(assessment_signature_key(0), SIG_0_KEY);

    let raw0 = read_document_record(&reg_path, REG_0_KEY)
        .unwrap()
        .expect("entry 0 in Tile 23");
    let v0: Value = serde_json::from_slice(&raw0).unwrap();
    assert_eq!(v0["schema"], "s3a.human.key");
    assert_eq!(v0["version"], 1);
    assert_eq!(v0["seq"], 0);
    assert_eq!(v0["prev_sha256"], Value::Null);
    assert_eq!(v0["action"], "add");
    assert_eq!(v0["human_id"], "Ashley");
    assert_eq!(v0["public_key_hex"], ashley_vk_hex);

    let add_b = Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Bob",
            "--pub",
            bob_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(add_b.status.success());

    let raw1 = read_document_record(&reg_path, REG_1_KEY)
        .unwrap()
        .expect("entry 1 in Tile 23");
    let v1: Value = serde_json::from_slice(&raw1).unwrap();
    assert_eq!(v1["seq"], 1);
    assert_eq!(v1["prev_sha256"], sha256_hex(&raw0));
    assert_eq!(v1["human_id"], "Bob");
    assert_eq!(v1["public_key_hex"], bob_vk_hex);
    assert_ne!(v1["public_key_hex"], v0["public_key_hex"]);

    let list_json = Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "list",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(list_json.status.success());
    let view: Value = serde_json::from_slice(&list_json.stdout).unwrap();
    let keys = view["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0]["human_id"], "Ashley");
    assert_eq!(keys[0]["public_key_hex"], ashley_vk_hex);
    assert_eq!(keys[0]["status"], "active");
    assert_eq!(keys[1]["human_id"], "Bob");
    assert_eq!(keys[1]["public_key_hex"], bob_vk_hex);
    assert_eq!(keys[1]["status"], "active");

    let docs = list_all_documents(&reg_path).unwrap();
    let doc_keys: Vec<&str> = docs
        .iter()
        .filter(|d| d.key.starts_with("s3a-harness/human/"))
        .map(|d| d.key.as_str())
        .collect();
    assert_eq!(doc_keys.len(), 2);
    assert!(doc_keys.contains(&REG_0_KEY));
    assert!(doc_keys.contains(&REG_1_KEY));
}

#[test]
fn case2_sign_then_verify_independently() {
    let guard = TempDirGuard::new("s3a_sig_case2");
    let root = &guard.path;
    let (ashley_key, ashley_pub, ashley_vk_hex) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let rubric_before = read_document_record(&agent_path, RUBRIC_0_KEY)
        .unwrap()
        .unwrap();
    let assess_before = read_document_record(&agent_path, ASSESS_0_KEY)
        .unwrap()
        .unwrap();

    let sign_out = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        sign_out.status.success(),
        "{}",
        String::from_utf8_lossy(&sign_out.stderr)
    );

    assert_eq!(
        rubric_before,
        read_document_record(&agent_path, RUBRIC_0_KEY)
            .unwrap()
            .unwrap()
    );
    assert_eq!(
        assess_before,
        read_document_record(&agent_path, ASSESS_0_KEY)
            .unwrap()
            .unwrap()
    );

    let tile18_agent_id = {
        let reader = MmapReader::open(&agent_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        format!("0x{:016X}", rec.agent_id)
    };

    let raw_sig = read_document_record(&agent_path, SIG_0_KEY)
        .unwrap()
        .expect("signature 0 in Tile 23");
    let sig_val: Value = serde_json::from_slice(&raw_sig).unwrap();
    assert_eq!(sig_val["schema"], "s3a.agent.assessment.signature");
    assert_eq!(sig_val["version"], 1);
    assert_eq!(sig_val["agent_name"], "ResearchAssistant");
    assert_eq!(sig_val["agent_id"], tile18_agent_id);
    assert_eq!(sig_val["seq"], 0);
    assert_eq!(sig_val["prev_sha256"], Value::Null);
    assert_eq!(sig_val["assessment_seq"], 0);
    assert_eq!(sig_val["assessment_sha256"], sha256_hex(&assess_before));
    assert_eq!(sig_val["human_id"], "Ashley");
    assert_eq!(sig_val["public_key_hex"], ashley_vk_hex);
    assert_eq!(sig_val["registry_key_seq"], 0);

    let msg = expected_signed_msg(
        "ResearchAssistant",
        &tile18_agent_id,
        0,
        &sha256_hex(&assess_before),
        "Ashley",
        &ashley_vk_hex,
    );
    assert_eq!(
        msg,
        signed_assessment_message(
            "ResearchAssistant",
            &tile18_agent_id,
            0,
            &sha256_hex(&assess_before),
            "Ashley",
            &ashley_vk_hex
        )
    );
    let vk_bytes: [u8; 32] = hex::decode(std::fs::read_to_string(&ashley_pub).unwrap().trim())
        .unwrap()
        .try_into()
        .unwrap();
    let vk = VerifyingKey::from_bytes(&vk_bytes).unwrap();
    let sig_bytes: [u8; 64] = hex::decode(sig_val["signature_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    vk.verify(&msg, &Signature::from_bytes(&sig_bytes)).unwrap();

    let show_plain = Command::new(harness_bin())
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
    assert!(show_plain.status.success());
    let plain_str = String::from_utf8_lossy(&show_plain.stdout);
    let expected_line = format!(
        "Assessor: human Ashley (signed; signature verified against registered key {})",
        ashley_vk_hex
    );
    assert!(plain_str.contains(&expected_line), "{}", plain_str);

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
    let jv: Value = serde_json::from_slice(&show_json.stdout).unwrap();
    assert_eq!(jv["signatures"][0]["status"], "verified");
    assert_eq!(jv["signatures"][0]["public_key_hex"], ashley_vk_hex);
}

#[test]
fn case3_refusals_write_nothing() {
    let guard = TempDirGuard::new("s3a_sig_case3");
    let root = &guard.path;
    let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (bob_key, bob_pub, _) = write_keypair_files(root, "bob", &BOB_SEED);
    let (_, ashley2_pub, _) = write_keypair_files(root, "ashley2", &ASHLEY_SEED_2);

    for (hid, p) in [("Ashley", &ashley_pub), ("Bob", &bob_pub)] {
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                hid,
                "--pub",
                p.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);

    // Add a self-assessment (seq 1) and a Bob human assessment (seq 2).
    let a_extra = root.join("a_extra.json");
    write_json(
        &a_extra,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 2 },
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
            a_extra.to_str().unwrap(),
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
            "assess",
            "add",
            "ResearchAssistant",
            "--human",
            "Bob",
            "--session",
            s1,
            "--from",
            a_extra.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    // Sign seq 0 once so duplicate signing can be tested.
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let reg_path = human_registry_path(root);
    let agent_sha = file_sha256(&agent_path);
    let reg_sha = file_sha256(&reg_path);

    let short_key = root.join("short.key");
    std::fs::write(&short_key, "a".repeat(63)).unwrap();
    let badhex_key = root.join("badhex.key");
    std::fs::write(&badhex_key, "z".repeat(64)).unwrap();

    for bad_sign in [
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "1",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "2",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            bob_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Carol",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "7",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "2",
            "--human",
            "Bob",
            "--key",
            short_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "2",
            "--human",
            "Bob",
            "--key",
            badhex_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "2",
            "--human",
            "Bob",
            "--key",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "2",
            "--human",
            "Bob",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--human",
            "Bob",
            "--key",
            bob_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "2",
            "--key",
            bob_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        assert!(
            !Command::new(harness_bin())
                .args(&bad_sign)
                .output()
                .unwrap()
                .status
                .success(),
            "bad sign succeeded: {:?}",
            bad_sign
        );
    }
    assert_eq!(file_sha256(&agent_path), agent_sha);

    let bad_len_pub = root.join("bad_len.pub");
    std::fs::write(&bad_len_pub, "a".repeat(62)).unwrap();
    let bad_point_pub = root.join("bad_point.pub");
    std::fs::write(
        &bad_point_pub,
        "0200000000000000000000000000000000000000000000000000000000000000",
    )
    .unwrap();
    let long_id = "a".repeat(129);
    for bad_id in ["", &long_id, ".hidden", "../x", "a/b", "has space"] {
        assert!(!Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                bad_id,
                "--pub",
                ashley2_pub.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }
    for bad_pub in [&bad_len_pub, &bad_point_pub] {
        assert!(!Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                "Dave",
                "--pub",
                bad_pub.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }
    // Second active key for Ashley, Bob's key under Dave, revoke inactive key.
    assert!(!Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley2_pub.to_str().unwrap(),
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
            "human",
            "add",
            "Dave",
            "--pub",
            bob_pub.to_str().unwrap(),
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
            "human",
            "revoke",
            "Ashley",
            "--pub",
            ashley2_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(file_sha256(&reg_path), reg_sha);
    assert_eq!(file_sha256(&agent_path), agent_sha);
}

#[test]
fn case4_revocation_and_absence_labeled_not_hidden() {
    let guard = TempDirGuard::new("s3a_sig_case4");
    let root = &guard.path;
    let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (_, ashley2_pub, _) = write_keypair_files(root, "ashley2", &ASHLEY_SEED_2);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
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
            "human",
            "revoke",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let assert_no_unqualified_verified = |s: &str| {
        for line in s.lines() {
            if line.contains("verified") {
                assert!(
                    line.contains("not verified"),
                    "line had 'verified' without 'not verified': {}",
                    line
                );
            }
        }
    };

    let show_revoked = Command::new(harness_bin())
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
    assert!(show_revoked.status.success());
    let revoked_str = String::from_utf8_lossy(&show_revoked.stdout);
    assert!(
        revoked_str
            .contains("Assessor: human Ashley (signed; key revoked in registry, not verified)"),
        "{}",
        revoked_str
    );
    assert_no_unqualified_verified(&revoked_str);

    let show_rev_json = Command::new(harness_bin())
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
    assert!(show_rev_json.status.success());
    let jv: Value = serde_json::from_slice(&show_rev_json.stdout).unwrap();
    assert_eq!(jv["signatures"][0]["status"], "key_revoked");

    // Re-adding revoked key fails; adding second key succeeds and old signature stays key_revoked.
    assert!(!Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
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
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley2_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    let view_after_rotate = load_agent_assessments(root, "ResearchAssistant", None).unwrap();
    assert_eq!(view_after_rotate.signatures[0].status, "key_revoked");

    // Remove registry.s3a -> key_not_registered and exits 0.
    std::fs::remove_file(human_registry_path(root)).unwrap();
    let show_absent = Command::new(harness_bin())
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
    assert!(show_absent.status.success());
    let absent_str = String::from_utf8_lossy(&show_absent.stdout);
    assert!(
        absent_str.contains("Assessor: human Ashley (signed; key not in registry, not verified)"),
        "{}",
        absent_str
    );
    assert_no_unqualified_verified(&absent_str);
}

#[test]
fn case5_tampering_fails_closed() {
    let s1 = "11111111-1111-4111-8111-111111111111";

    let assert_agent_tamper_fails =
        |root: &Path, name: &str, agent_path: &Path, key_path: &Path| {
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
            let stdout_s = String::from_utf8_lossy(&show.stdout);
            assert!(!stdout_s.contains("Checked two DOIs"));
            assert!(!stdout_s.contains("Reviewed primary evidence"));

            let sha_before = file_sha256(agent_path);
            let sign_out = Command::new(harness_bin())
                .args([
                    "agent",
                    "assess",
                    "sign",
                    name,
                    "--seq",
                    "0",
                    "--human",
                    "Ashley",
                    "--key",
                    key_path.to_str().unwrap(),
                    "--root",
                    root.to_str().unwrap(),
                ])
                .output()
                .unwrap();
            assert!(!sign_out.status.success());
            assert_eq!(file_sha256(agent_path), sha_before);
        };

    // (a) well-formed next signature with Bob's sig over Ashley's message
    {
        let guard = TempDirGuard::new("s3a_sig_case5a");
        let root = &guard.path;
        let (ashley_key, ashley_pub, ashley_vk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                "Ashley",
                "--pub",
                ashley_pub.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        setup_agent_with_human_assessment(root, "Agent5a", "Ashley", s1);
        let p = root.join("agents").join("Agent5a.s3a");
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "sign",
                "Agent5a",
                "--seq",
                "0",
                "--human",
                "Ashley",
                "--key",
                ashley_key.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let raw0 = read_document_record(&p, SIG_0_KEY).unwrap().unwrap();
        let mut s_bad: Value = serde_json::from_slice(&raw0).unwrap();
        let raw_a0 = read_document_record(&p, ASSESS_0_KEY).unwrap().unwrap();
        let msg = expected_signed_msg(
            "Agent5a",
            s_bad["agent_id"].as_str().unwrap(),
            0,
            &sha256_hex(&raw_a0),
            "Ashley",
            &ashley_vk,
        );
        let bob_sk = SigningKey::from_bytes(&BOB_SEED);
        use ed25519_dalek::Signer;
        let bob_sig_hex = hex::encode(bob_sk.sign(&msg).to_bytes());
        s_bad["seq"] = json!(1);
        s_bad["prev_sha256"] = json!(sha256_hex(&raw0));
        s_bad["signature_hex"] = json!(bob_sig_hex);
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            SIG_1_KEY,
            &serde_json::to_vec(&s_bad).unwrap(),
        )
        .unwrap();
        assert_agent_tamper_fails(root, "Agent5a", &p, &ashley_key);
    }

    // (b) two signature entries, overwrite entry 0 changing human_id -> chain breaks
    {
        let guard = TempDirGuard::new("s3a_sig_case5b");
        let root = &guard.path;
        let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let (ashley2_key, ashley2_pub, _) = write_keypair_files(root, "ashley2", &ASHLEY_SEED_2);
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                "Ashley",
                "--pub",
                ashley_pub.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        setup_agent_with_human_assessment(root, "Agent5b", "Ashley", s1);
        let p = root.join("agents").join("Agent5b.s3a");
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "sign",
                "Agent5b",
                "--seq",
                "0",
                "--human",
                "Ashley",
                "--key",
                ashley_key.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        // Rotate Ashley's key and sign a second assessment so we have 2 signature entries.
        let a1 = root.join("a1.json");
        write_json(
            &a1,
            &json!({
                "rubric_seq": 0,
                "scores": [
                    { "criterion": "source_accuracy", "score": 4 },
                    { "criterion": "asked_human", "score": 1 }
                ]
            }),
        );
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "add",
                "Agent5b",
                "--human",
                "Ashley",
                "--session",
                s1,
                "--from",
                a1.to_str().unwrap(),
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
                "human",
                "revoke",
                "Ashley",
                "--pub",
                ashley_pub.to_str().unwrap(),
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
                "human",
                "add",
                "Ashley",
                "--pub",
                ashley2_pub.to_str().unwrap(),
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
                "assess",
                "sign",
                "Agent5b",
                "--seq",
                "1",
                "--human",
                "Ashley",
                "--key",
                ashley2_key.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let mut s0: Value =
            serde_json::from_slice(&read_document_record(&p, SIG_0_KEY).unwrap().unwrap()).unwrap();
        let old_ts = s0["written_at_ms"].as_u64().unwrap_or(0);
        s0["written_at_ms"] = json!(old_ts + 1);
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            SIG_0_KEY,
            &serde_json::to_vec(&s0).unwrap(),
        )
        .unwrap();
        assert_agent_tamper_fails(root, "Agent5b", &p, &ashley2_key);
    }

    // (c) overwrite assessment tail changing score in range, and update signature's assessment_sha256 without re-signing
    {
        let guard = TempDirGuard::new("s3a_sig_case5c");
        let root = &guard.path;
        let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                "Ashley",
                "--pub",
                ashley_pub.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        setup_agent_with_human_assessment(root, "Agent5c", "Ashley", s1);
        let p = root.join("agents").join("Agent5c.s3a");
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "sign",
                "Agent5c",
                "--seq",
                "0",
                "--human",
                "Ashley",
                "--key",
                ashley_key.to_str().unwrap(),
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
        a0["scores"][0]["score"] = json!(4);
        let new_a0_bytes = serde_json::to_vec(&a0).unwrap();
        write_document_record_kind(&p, DOC_KIND_JSON, ASSESS_0_KEY, &new_a0_bytes).unwrap();
        let mut s0: Value =
            serde_json::from_slice(&read_document_record(&p, SIG_0_KEY).unwrap().unwrap()).unwrap();
        s0["assessment_sha256"] = json!(sha256_hex(&new_a0_bytes));
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            SIG_0_KEY,
            &serde_json::to_vec(&s0).unwrap(),
        )
        .unwrap();
        assert_agent_tamper_fails(root, "Agent5c", &p, &ashley_key);
    }

    // (d) gap: write signature under 000003 when only 000000 exists
    {
        let guard = TempDirGuard::new("s3a_sig_case5d");
        let root = &guard.path;
        let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "human",
                "add",
                "Ashley",
                "--pub",
                ashley_pub.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        setup_agent_with_human_assessment(root, "Agent5d", "Ashley", s1);
        let p = root.join("agents").join("Agent5d.s3a");
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "sign",
                "Agent5d",
                "--seq",
                "0",
                "--human",
                "Ashley",
                "--key",
                ashley_key.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let raw0 = read_document_record(&p, SIG_0_KEY).unwrap().unwrap();
        let mut s3: Value = serde_json::from_slice(&raw0).unwrap();
        s3["seq"] = json!(3);
        s3["prev_sha256"] = json!(sha256_hex(&raw0));
        write_document_record_kind(
            &p,
            DOC_KIND_JSON,
            "s3a-harness/agent/assessment-signature/000003.v1.json",
            &serde_json::to_vec(&s3).unwrap(),
        )
        .unwrap();
        assert_agent_tamper_fails(root, "Agent5d", &p, &ashley_key);
    }

    // (e) two registry entries, overwrite registry entry 0 changing public_key_hex -> list & show fail
    {
        let guard = TempDirGuard::new("s3a_sig_case5e");
        let root = &guard.path;
        let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let (_, bob_pub, _) = write_keypair_files(root, "bob", &BOB_SEED);
        let (_, _, ashley2_vk) = write_keypair_files(root, "ashley2", &ASHLEY_SEED_2);
        for (h, p) in [("Ashley", &ashley_pub), ("Bob", &bob_pub)] {
            assert!(Command::new(harness_bin())
                .args([
                    "agent",
                    "human",
                    "add",
                    h,
                    "--pub",
                    p.to_str().unwrap(),
                    "--root",
                    root.to_str().unwrap()
                ])
                .output()
                .unwrap()
                .status
                .success());
        }
        setup_agent_with_human_assessment(root, "Agent5e", "Ashley", s1);
        assert!(Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "sign",
                "Agent5e",
                "--seq",
                "0",
                "--human",
                "Ashley",
                "--key",
                ashley_key.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
        let reg_path = human_registry_path(root);
        let mut r0: Value =
            serde_json::from_slice(&read_document_record(&reg_path, REG_0_KEY).unwrap().unwrap())
                .unwrap();
        r0["public_key_hex"] = json!(ashley2_vk);
        write_document_record_kind(
            &reg_path,
            DOC_KIND_JSON,
            REG_0_KEY,
            &serde_json::to_vec(&r0).unwrap(),
        )
        .unwrap();

        assert!(load_human_keys(root).is_err());
        assert!(!Command::new(harness_bin())
            .args(["agent", "human", "list", "--root", root.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success());
        assert!(!Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "show",
                "Agent5e",
                "--root",
                root.to_str().unwrap()
            ])
            .output()
            .unwrap()
            .status
            .success());
    }
}

#[test]
fn case6_copied_signatures_fail() {
    let guard = TempDirGuard::new("s3a_sig_case6");
    let root = &guard.path;
    let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);
    setup_agent_with_human_assessment(root, "CitationChecker", "Ashley", s1);

    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let ra_path = root.join("agents").join("ResearchAssistant.s3a");
    let cc_path = root.join("agents").join("CitationChecker.s3a");
    let ra_sig = read_document_record(&ra_path, SIG_0_KEY).unwrap().unwrap();
    write_document_record_kind(&cc_path, DOC_KIND_JSON, SIG_0_KEY, &ra_sig).unwrap();
    assert!(load_agent_assessments(root, "CitationChecker", None).is_err());

    // Rewrite agent_name, agent_id, assessment_sha256, prev_sha256 to CitationChecker's values
    // while keeping ResearchAssistant's signature_hex -> still fails.
    let cc_agent_id = {
        let reader = MmapReader::open(&cc_path).unwrap();
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        format!("0x{:016X}", rec.agent_id)
    };
    let cc_a0 = read_document_record(&cc_path, ASSESS_0_KEY)
        .unwrap()
        .unwrap();
    let mut forged: Value = serde_json::from_slice(&ra_sig).unwrap();
    forged["agent_name"] = json!("CitationChecker");
    forged["agent_id"] = json!(cc_agent_id);
    forged["assessment_sha256"] = json!(sha256_hex(&cc_a0));
    forged["prev_sha256"] = Value::Null;
    write_document_record_kind(
        &cc_path,
        DOC_KIND_JSON,
        SIG_0_KEY,
        &serde_json::to_vec(&forged).unwrap(),
    )
    .unwrap();
    assert!(load_agent_assessments(root, "CitationChecker", None).is_err());

    // Also test a signature entry claiming ResearchAssistant's agent_name/agent_id with a valid
    // cryptographic signature over CitationChecker's assessment_sha256 -> only agent_name/agent_id rejects it.
    let mut cross_agent: Value = serde_json::from_slice(&ra_sig).unwrap();
    let cc_a0_sha = sha256_hex(&cc_a0);
    let ra_id = cross_agent["agent_id"].as_str().unwrap().to_string();
    let pk_hex = cross_agent["public_key_hex"].as_str().unwrap().to_string();
    let msg = expected_signed_msg(
        "ResearchAssistant",
        &ra_id,
        0,
        &cc_a0_sha,
        "Ashley",
        &pk_hex,
    );
    let ashley_sk = SigningKey::from_bytes(&ASHLEY_SEED);
    use ed25519_dalek::Signer;
    cross_agent["assessment_sha256"] = json!(cc_a0_sha);
    cross_agent["signature_hex"] = json!(hex::encode(ashley_sk.sign(&msg).to_bytes()));
    write_document_record_kind(
        &cc_path,
        DOC_KIND_JSON,
        SIG_0_KEY,
        &serde_json::to_vec(&cross_agent).unwrap(),
    )
    .unwrap();
    assert!(load_agent_assessments(root, "CitationChecker", None).is_err());
}

#[test]
fn case7_signatures_grant_nothing() {
    let guard = TempDirGuard::new("s3a_sig_case7");
    let root = &guard.path;
    let (_, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    init_scholar_agent(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    set_agent_charter(
        root,
        "ResearchAssistant",
        &AgentCharterInput {
            principal: "Ashley".to_string(),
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
    append_agent_memory(
        root,
        "ResearchAssistant",
        MemoryScope::LongTerm,
        &AgentMemoryInput {
            text: "Long note".to_string(),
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
            text: "Short note".to_string(),
            tags: vec![],
            session_id: Some(s1.to_string()),
        },
    )
    .unwrap();

    let r0 = root.join("r0.json");
    write_json(
        &r0,
        &json!({
            "title": "Scholar rubric",
            "criteria": [{ "id": "source_accuracy", "description": "d", "min": 0, "max": 4 }]
        }),
    );
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "rubric",
            "add",
            "ResearchAssistant",
            "--from",
            r0.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    let a0 = root.join("a0.json");
    write_json(
        &a0,
        &json!({
            "rubric_seq": 0,
            "scores": [{ "criterion": "source_accuracy", "score": 4 }],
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
            a0.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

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
    let rubric0_before = read_document_record(&agent_path, RUBRIC_0_KEY)
        .unwrap()
        .unwrap();
    let assess0_before = read_document_record(&agent_path, ASSESS_0_KEY)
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
        "id": "eeeeeeee-5555-4555-8555-555555555555",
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

    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    sign_agent_assessment(root, "ResearchAssistant", 0, "Ashley", &sk).unwrap();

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
    assert_eq!(
        rubric0_before,
        read_document_record(&agent_path, RUBRIC_0_KEY)
            .unwrap()
            .unwrap()
    );
    assert_eq!(
        assess0_before,
        read_document_record(&agent_path, ASSESS_0_KEY)
            .unwrap()
            .unwrap()
    );
    let ctx_after = store.get_session_context(s1).unwrap();
    assert_eq!(ctx_before, ctx_after);
    assert_eq!(ctx_after["human_decisions_count"], 0);
    assert_eq!(
        store
            .record_xapi_statement(&rogue_stmt)
            .unwrap_err()
            .to_string(),
        err_before
    );

    // Walk every .rs file under src/ at runtime.
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let allowed = ["human_keys.rs", "agent_assessment.rs", "lib.rs", "main.rs"];
    let mut stack = vec![src_dir];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if allowed.contains(&fname) {
                    continue;
                }
                let content = std::fs::read_to_string(&p).unwrap();
                for token in [
                    "human_keys",
                    "HumanKey",
                    "sign_agent_assessment",
                    "humans/registry.s3a",
                ] {
                    assert!(
                        !content.contains(token),
                        "forbidden token '{}' found in {}",
                        token,
                        p.display()
                    );
                }
            }
        }
    }
}

#[test]
fn case8_no_secrets_stored_or_printed() {
    let guard = TempDirGuard::new("s3a_sig_case8");
    let root = &guard.path;
    let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);

    let add_out = Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(add_out.status.success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);
    let sign_out = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(sign_out.status.success());

    let seed_lower = hex::encode(ASHLEY_SEED);
    let seed_upper = seed_lower.to_uppercase();

    for path in [
        root.join("agents").join("ResearchAssistant.s3a"),
        human_registry_path(root),
    ] {
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(32).any(|w| w == ASHLEY_SEED));
        assert!(!bytes.windows(64).any(|w| w == seed_lower.as_bytes()));
        assert!(!bytes.windows(64).any(|w| w == seed_upper.as_bytes()));
    }
    for out in [add_out, sign_out] {
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!combined.contains(&seed_lower));
        assert!(!combined.contains(&seed_upper));
    }
}

#[test]
fn case9_sealed_files_fail_closed_reads_work() {
    let guard = TempDirGuard::new("s3a_sig_case9");
    let root = &guard.path;
    let (ashley_key, ashley_pub, ashley_vk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (_, bob_pub, _) = write_keypair_files(root, "bob", &BOB_SEED);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());

    // Add a second human assessment before sealing so we can try signing it after sealing.
    let a1 = root.join("a1.json");
    write_json(
        &a1,
        &json!({
            "rubric_seq": 0,
            "scores": [
                { "criterion": "source_accuracy", "score": 4 },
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
            "--human",
            "Ashley",
            "--session",
            s1,
            "--from",
            a1.to_str().unwrap(),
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
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap()
        ])
        .output()
        .unwrap()
        .status
        .success());
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);
    let agent_sha = file_sha256(&agent_path);

    let sign_sealed = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "1",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!sign_sealed.status.success());
    assert!(String::from_utf8_lossy(&sign_sealed.stderr)
        .to_lowercase()
        .contains("sealed"));
    assert_eq!(file_sha256(&agent_path), agent_sha);
    assert!(verify_sealed_archive(&agent_path, None).unwrap().is_sealed);

    let show_sealed = Command::new(harness_bin())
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
    assert!(show_sealed.status.success());
    assert!(
        String::from_utf8_lossy(&show_sealed.stdout).contains(&format!(
            "Assessor: human Ashley (signed; signature verified against registered key {})",
            ashley_vk
        ))
    );

    // Seal the registry in place using SealOptionsV2 matching seal_named_agent_file.
    let reg_path = human_registry_path(root);
    let tmp_reg = reg_path.with_extension("sealed.tmp.s3a");
    let opts = SealOptionsV2 {
        enable_parity: true,
        k: s3a_engine::DEFAULT_SEAL_K,
        m: s3a_engine::DEFAULT_SEAL_M,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: true,
        embed_spec: true,
        title: Some("Human key registry".to_string()),
        creator: Some("s3a-harness".to_string()),
        record_roots: true,
        about: true,
    };
    seal_archive_v2(&reg_path, &tmp_reg, &opts).unwrap();
    std::fs::rename(&tmp_reg, &reg_path).unwrap();
    let reg_sha = file_sha256(&reg_path);

    let add_sealed_reg = Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Bob",
            "--pub",
            bob_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!add_sealed_reg.status.success());
    assert_eq!(file_sha256(&reg_path), reg_sha);

    let list_sealed_reg = Command::new(harness_bin())
        .args(["agent", "human", "list", "--root", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(list_sealed_reg.status.success());
    assert!(String::from_utf8_lossy(&list_sealed_reg.stdout).contains(&ashley_vk));
}

#[test]
fn case10_bad_targets() {
    let guard = TempDirGuard::new("s3a_sig_case10");
    let root = &guard.path;
    let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);

    for target in ["Ghost", "../escape", "foo/bar"] {
        assert!(!Command::new(harness_bin())
            .args([
                "agent",
                "assess",
                "sign",
                target,
                "--seq",
                "0",
                "--human",
                "Ashley",
                "--key",
                ashley_key.to_str().unwrap(),
                "--root",
                root.to_str().unwrap(),
            ])
            .output()
            .unwrap()
            .status
            .success());
    }
    assert!(!root.join("agents").join("Ghost.s3a").exists());

    std::fs::create_dir_all(root.join("agents")).unwrap();
    let junk_agent = root.join("agents").join("Junk.s3a");
    std::fs::write(&junk_agent, b"0123456789").unwrap();
    let junk_agent_sha = file_sha256(&junk_agent);
    assert!(!Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "Junk",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(file_sha256(&junk_agent), junk_agent_sha);

    let reg_path = human_registry_path(root);
    std::fs::create_dir_all(reg_path.parent().unwrap()).unwrap();
    std::fs::write(&reg_path, b"0123456789").unwrap();
    let reg_sha = file_sha256(&reg_path);
    assert!(!Command::new(harness_bin())
        .args(["agent", "human", "list", "--root", root.to_str().unwrap()])
        .output()
        .unwrap()
        .status
        .success());
    assert!(!Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(file_sha256(&reg_path), reg_sha);
}

#[cfg(unix)]
#[test]
fn case11_unix_key_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let guard = TempDirGuard::new("s3a_sig_case11");
    let root = &guard.path;
    let (ashley_key, ashley_pub, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    assert!(Command::new(harness_bin())
        .args([
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap()
        .status
        .success());

    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let agent_sha = file_sha256(&agent_path);

    std::fs::set_permissions(&ashley_key, std::fs::Permissions::from_mode(0o644)).unwrap();
    let out = Command::new(harness_bin())
        .args([
            "agent",
            "assess",
            "sign",
            "ResearchAssistant",
            "--seq",
            "0",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err_s = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        err_s.contains("permission") || err_s.contains("0600"),
        "{}",
        err_s
    );
    assert_eq!(file_sha256(&agent_path), agent_sha);
}

#[test]
fn case12_unsigned_data_unchanged() {
    let guard = TempDirGuard::new("s3a_sig_case12");
    let root = &guard.path;
    let s1 = "11111111-1111-4111-8111-111111111111";
    setup_agent_with_human_assessment(root, "ResearchAssistant", "Ashley", s1);

    let a_self = root.join("a_self.json");
    write_json(
        &a_self,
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
            a_self.to_str().unwrap(),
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
        plain_str.contains("Assessor: human Ashley (attribution recorded, not verified)"),
        "{}",
        plain_str
    );
    assert!(
        plain_str.contains("Assessor: self-assessment by ResearchAssistant (not a human judgment)"),
        "{}",
        plain_str
    );

    let json_out = Command::new(harness_bin())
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
    assert!(json_out.status.success());
    let jv: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(jv["signatures"], json!([]));
}
