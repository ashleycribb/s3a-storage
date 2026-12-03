use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, SigningKey, Verifier};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_harness::named_agent::agent_file_path;
use s3a_harness::{
    amend_agent_memory, append_agent_memory, known_profile_ids, load_effective_agent_memory,
    memory_amendment_key, memory_amendment_message, profile_for, revoke_human_key,
    AgentMemoryInput, AmendmentAction, AmendmentTargetInput, MemoryAmendmentInput, MemoryScope,
};
use sha2::{Digest, Sha256};

const ASHLEY_SEED: [u8; 32] = [0x11u8; 32];
const BOB_SEED: [u8; 32] = [0x22u8; 32];
const S1_UUID: &str = "11111111-2222-4333-8444-555555555555";
const S2_UUID: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

fn temp_root(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("s3a_na02_{}_{}_{}", tag, std::process::id(), nanos));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn file_sha256(path: &Path) -> String {
    sha256_bytes(&fs::read(path).unwrap())
}

fn run_cli(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(harness_bin()).args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn write_key_pair(dir: &Path, label: &str, seed: &[u8; 32]) -> (PathBuf, PathBuf, SigningKey) {
    let sk = SigningKey::from_bytes(seed);
    let pk_hex = hex::encode(sk.verifying_key().to_bytes());
    let sk_hex = hex::encode(seed);
    let sk_path = dir.join(format!("{}.key", label));
    let pub_path = dir.join(format!("{}.pub", label));
    fs::write(&sk_path, &sk_hex).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sk_path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    fs::write(&pub_path, &pk_hex).unwrap();
    (sk_path, pub_path, sk)
}

fn setup_agent_and_keys(
    tag: &str,
    profile: &str,
) -> (PathBuf, PathBuf, PathBuf, SigningKey, PathBuf, PathBuf) {
    let root = temp_root(tag);
    let root_str = root.to_str().unwrap();

    let (ok, _, err) = run_cli(&[
        "agent",
        "init",
        "ResearchAssistant",
        "--profile",
        profile,
        "--root",
        root_str,
    ]);
    assert!(ok, "agent init failed: {}", err);

    let keys_dir = root.join("_keys");
    fs::create_dir_all(&keys_dir).unwrap();
    let (ash_key, ash_pub, ash_sk) = write_key_pair(&keys_dir, "ashley", &ASHLEY_SEED);
    let (bob_key, bob_pub, _bob_sk) = write_key_pair(&keys_dir, "bob", &BOB_SEED);

    let (ok_a, _, err_a) = run_cli(&[
        "agent",
        "human",
        "add",
        "Ashley",
        "--pub",
        ash_pub.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok_a, "human add Ashley failed: {}", err_a);

    let (ok_b, _, err_b) = run_cli(&[
        "agent",
        "human",
        "add",
        "Bob",
        "--pub",
        bob_pub.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok_b, "human add Bob failed: {}", err_b);

    (root, ash_key, ash_pub, ash_sk, bob_key, bob_pub)
}

fn seed_three_long_memories(root: &Path) {
    for idx in 0..3 {
        append_agent_memory(
            root,
            "ResearchAssistant",
            MemoryScope::LongTerm,
            &AgentMemoryInput {
                text: format!("Long-term note number {}", idx),
                tags: vec![format!("t{}", idx)],
                session_id: None,
            },
        )
        .unwrap();
    }
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn case1_forget_round_trip_and_non_scholar_profile() {
    let (root, ash_key, _, ash_sk, _, _) = setup_agent_and_keys("c1", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    let agent_path = agent_file_path(&root, "ResearchAssistant").unwrap();
    let target_raw =
        read_document_record(&agent_path, "s3a-harness/agent/memory/long/000001.v1.json")
            .unwrap()
            .unwrap();
    let target_sha = sha256_bytes(&target_raw);

    let (ok, _, err) = run_cli(&[
        "agent",
        "memory",
        "forget",
        "ResearchAssistant",
        "--target",
        "long:1",
        "--reason",
        "stale",
        "--human",
        "Ashley",
        "--key",
        ash_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "memory forget failed: {}", err);

    let amend_raw = read_document_record(&agent_path, &memory_amendment_key(0))
        .unwrap()
        .expect("amendment 0 missing");
    let v: serde_json::Value = serde_json::from_slice(&amend_raw).unwrap();
    assert_eq!(v["schema"], "s3a.agent.memory.amendment");
    assert_eq!(v["version"], 1);
    assert_eq!(v["action"], "forget");
    assert!(v["text"].is_null());
    assert!(v["prev_sha256"].is_null());
    assert_eq!(v["targets"][0]["scope"], "long_term");
    assert_eq!(v["targets"][0]["seq"], 1);
    assert_eq!(v["targets"][0]["sha256"], target_sha);

    // Independently rebuild signed message and verify signature
    let pk_hex = hex::encode(ash_sk.verifying_key().to_bytes());
    let targets_canonical = format!("long_term||1|{}\n", target_sha);
    let targets_sha = sha256_bytes(targets_canonical.as_bytes());
    let reason_sha = sha256_bytes(b"stale");
    let msg = format!(
        "s3a.agent.memory.amendment.v1\nagent_name=ResearchAssistant\nagent_id={}\nseq=0\nprev_sha256=null\naction=forget\ntargets_sha256={}\ntext_sha256=null\nreason_sha256={}\nhuman_id=Ashley\npublic_key_hex={}\n",
        v["agent_id"].as_str().unwrap(),
        targets_sha,
        reason_sha,
        pk_hex
    );
    assert_eq!(
        msg.as_bytes(),
        memory_amendment_message(
            "ResearchAssistant",
            v["agent_id"].as_str().unwrap(),
            0,
            None,
            AmendmentAction::Forget,
            &targets_sha,
            None,
            &reason_sha,
            "Ashley",
            &pk_hex
        )
        .as_slice()
    );
    let sig_bytes = hex::decode(v["signature_hex"].as_str().unwrap()).unwrap();
    let sig = Signature::from_slice(&sig_bytes).unwrap();
    ash_sk.verifying_key().verify(msg.as_bytes(), &sig).unwrap();
    let _ = fs::remove_dir_all(&root);

    // Repeat case 1 with a non-scholar profile id discovered at runtime
    let non_scholar = known_profile_ids()
        .iter()
        .copied()
        .find(|id| profile_for(*id).tool_name_map().is_empty())
        .expect("non-scholar profile missing");
    let (r2, ash2, _, _, _, _) = setup_agent_and_keys("c1_ns", non_scholar.as_str());
    seed_three_long_memories(&r2);
    let (ok2, _, err2) = run_cli(&[
        "agent",
        "memory",
        "forget",
        "ResearchAssistant",
        "--target",
        "long:1",
        "--reason",
        "stale",
        "--human",
        "Ashley",
        "--key",
        ash2.to_str().unwrap(),
        "--root",
        r2.to_str().unwrap(),
    ]);
    assert!(ok2, "non-scholar forget failed: {}", err2);
    let _ = fs::remove_dir_all(&r2);
}

#[test]
fn case2_nothing_is_deleted() {
    let (root, ash_key, _, _, _, _) = setup_agent_and_keys("c2", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);
    for idx in 0..2 {
        append_agent_memory(
            &root,
            "ResearchAssistant",
            MemoryScope::ShortTerm,
            &AgentMemoryInput {
                text: format!("Short note {}", idx),
                tags: vec![],
                session_id: Some(S1_UUID.to_string()),
            },
        )
        .unwrap();
    }

    let agent_path = agent_file_path(&root, "ResearchAssistant").unwrap();
    let docs_before = list_all_documents(&agent_path).unwrap();
    let keys_before: Vec<String> = docs_before.iter().map(|d| d.key.clone()).collect();
    let raw_before: Vec<Vec<u8>> = keys_before
        .iter()
        .map(|k| read_document_record(&agent_path, k).unwrap().unwrap())
        .collect();

    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "stale",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "correct",
            "ResearchAssistant",
            "--target",
            "long:2",
            "--text",
            "Corrected note 2",
            "--reason",
            "typo",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "summarize",
            "ResearchAssistant",
            "--target",
            &format!("short:{}:0", S1_UUID),
            "--target",
            &format!("short:{}:1", S1_UUID),
            "--text",
            "Combined short summary",
            "--reason",
            "rollup",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    for (k, before) in keys_before.iter().zip(raw_before.iter()) {
        let after = read_document_record(&agent_path, k).unwrap().unwrap();
        assert_eq!(before, &after, "key {} bytes changed", k);
    }
    let docs_after = list_all_documents(&agent_path).unwrap();
    let keys_after: Vec<String> = docs_after.iter().map(|d| d.key.clone()).collect();
    for k in &keys_before {
        assert!(keys_after.contains(k));
    }
    assert!(keys_after.contains(&memory_amendment_key(0)));
    assert!(keys_after.contains(&memory_amendment_key(1)));
    assert!(keys_after.contains(&memory_amendment_key(2)));
    assert_eq!(keys_after.len(), keys_before.len() + 3);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case3_effective_view_hides_forgotten_text() {
    let (root, ash_key, _, _, _, _) = setup_agent_and_keys("c3", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "stale",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    let (ok_p, out_p, _) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--root",
        root_str,
    ]);
    assert!(ok_p);
    assert!(!out_p.contains("Long-term note number 1"));
    assert!(
        out_p.contains("[forgotten: amendment 0 by Ashley (verified): stale]"),
        "got:\n{}",
        out_p
    );

    let (ok_j, out_j, _) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--json",
        "--root",
        root_str,
    ]);
    assert!(ok_j);
    assert!(!out_j.contains("Long-term note number 1"));

    let (ok_r, out_r, _) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--raw",
        "--root",
        root_str,
    ]);
    assert!(ok_r);
    assert!(out_r.contains("Raw view: includes forgotten and replaced text kept in the file."));
    assert!(out_r.contains("Long-term note number 1"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case4_correct_and_summarize() {
    let (root, ash_key, _, _, _, _) = setup_agent_and_keys("c4", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);
    for idx in 0..2 {
        append_agent_memory(
            &root,
            "ResearchAssistant",
            MemoryScope::ShortTerm,
            &AgentMemoryInput {
                text: format!("Short secret {}", idx),
                tags: vec![],
                session_id: Some(S1_UUID.to_string()),
            },
        )
        .unwrap();
    }

    assert!(
        run_cli(&[
            "agent",
            "memory",
            "correct",
            "ResearchAssistant",
            "--target",
            "long:2",
            "--text",
            "First correction",
            "--reason",
            "fix1",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "correct",
            "ResearchAssistant",
            "--target",
            "long:2",
            "--text",
            "Second correction",
            "--reason",
            "fix2",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "summarize",
            "ResearchAssistant",
            "--target",
            &format!("short:{}:0", S1_UUID),
            "--target",
            &format!("short:{}:1", S1_UUID),
            "--text",
            "Human written summary",
            "--reason",
            "rollup",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    let (ok, out, _) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--session",
        S1_UUID,
        "--root",
        root_str,
    ]);
    assert!(ok);
    assert!(out.contains("Second correction"));
    assert!(out.contains("(corrected: amendment 1 by Ashley (verified); original kept in file)"));
    assert!(!out.contains("First correction"));
    assert!(!out.contains("Short secret 0"));
    assert!(!out.contains("Short secret 1"));
    assert!(out.contains("[summarized in amendment 2]"));
    assert_eq!(out.matches("Human written summary").count(), 1);
    assert!(out.contains("(summary by Ashley (verified))"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case5_refusals_write_nothing() {
    let (root, ash_key, _, ash_sk, bob_key, _) = setup_agent_and_keys("c5", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);
    append_agent_memory(
        &root,
        "ResearchAssistant",
        MemoryScope::ShortTerm,
        &AgentMemoryInput {
            text: "S1 note 0".to_string(),
            tags: vec![],
            session_id: Some(S1_UUID.to_string()),
        },
    )
    .unwrap();
    append_agent_memory(
        &root,
        "ResearchAssistant",
        MemoryScope::ShortTerm,
        &AgentMemoryInput {
            text: "S2 note 0".to_string(),
            tags: vec![],
            session_id: Some(S2_UUID.to_string()),
        },
    )
    .unwrap();

    // Forget long:0 legitimately first
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:0",
            "--reason",
            "init forget",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    // Revoke Bob
    revoke_human_key(
        &root,
        "Bob",
        &hex::encode(SigningKey::from_bytes(&BOB_SEED).verifying_key().to_bytes()),
    )
    .unwrap();

    let agent_path = agent_file_path(&root, "ResearchAssistant").unwrap();
    let sha_before = file_sha256(&agent_path);

    let s1_0 = format!("short:{}:0", S1_UUID);
    let s2_0 = format!("short:{}:0", S2_UUID);
    let ak = ash_key.to_str().unwrap();
    let bk = bob_key.to_str().unwrap();

    let bad_cmds: Vec<Vec<&str>> = vec![
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--human",
            "Carol",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--human",
            "Bob",
            "--key",
            bk,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            bk,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:99",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:0",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "correct",
            "ResearchAssistant",
            "--target",
            "long:0",
            "--text",
            "x",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "summarize",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--text",
            "x",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "summarize",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--target",
            &s1_0,
            "--text",
            "x",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "summarize",
            "ResearchAssistant",
            "--target",
            &s1_0,
            "--target",
            &s2_0,
            "--text",
            "x",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "correct",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "summarize",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--target",
            "long:2",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--text",
            "nope",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "r",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:x",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "short:not-a-uuid:0",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
        vec![
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "mid:0",
            "--reason",
            "r",
            "--human",
            "Ashley",
            "--key",
            ak,
            "--root",
            root_str,
        ],
    ];

    for cmd in &bad_cmds {
        let (ok, _, _) = run_cli(cmd);
        assert!(!ok, "expected failure for {:?}", cmd);
        assert_eq!(
            sha_before,
            file_sha256(&agent_path),
            "bytes changed for {:?}",
            cmd
        );
    }

    // Also verify library API refuses summarize with no text
    let res = amend_agent_memory(
        &root,
        "ResearchAssistant",
        &MemoryAmendmentInput {
            action: AmendmentAction::Summarize,
            targets: vec![
                AmendmentTargetInput {
                    scope: MemoryScope::LongTerm,
                    session_id: None,
                    seq: 1,
                },
                AmendmentTargetInput {
                    scope: MemoryScope::LongTerm,
                    session_id: None,
                    seq: 2,
                },
            ],
            text: None,
            reason: "r".to_string(),
        },
        "Ashley",
        &ash_sk,
    );
    assert!(res.is_err());
    assert_eq!(sha_before, file_sha256(&agent_path));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case6_tampering_fails_closed() {
    // (a) overwrite amendment 0 changing only reason
    let (r_a, ak_a, _, _, _, _) = setup_agent_and_keys("c6a", "scholar");
    seed_three_long_memories(&r_a);
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:0",
            "--reason",
            "reasonA",
            "--human",
            "Ashley",
            "--key",
            ak_a.to_str().unwrap(),
            "--root",
            r_a.to_str().unwrap(),
        ])
        .0
    );
    let p_a = agent_file_path(&r_a, "ResearchAssistant").unwrap();
    let raw0 = read_document_record(&p_a, &memory_amendment_key(0))
        .unwrap()
        .unwrap();
    let tamp = String::from_utf8(raw0)
        .unwrap()
        .replace("reasonA", "reasonB");
    write_document_record_kind(
        &p_a,
        DOC_KIND_JSON,
        &memory_amendment_key(0),
        tamp.as_bytes(),
    )
    .unwrap();
    assert!(load_effective_agent_memory(&r_a, "ResearchAssistant", None).is_err());
    let (ok_sa, out_sa, _) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--root",
        r_a.to_str().unwrap(),
    ]);
    assert!(!ok_sa);
    assert!(!out_sa.contains("Long-term note"));
    let _ = fs::remove_dir_all(&r_a);

    // (b) overwrite target memory tail entry so bytes no longer match targets[].sha256
    let (r_b, ak_b, _, _, _, _) = setup_agent_and_keys("c6b", "scholar");
    seed_three_long_memories(&r_b);
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:2",
            "--reason",
            "stale",
            "--human",
            "Ashley",
            "--key",
            ak_b.to_str().unwrap(),
            "--root",
            r_b.to_str().unwrap(),
        ])
        .0
    );
    let p_b = agent_file_path(&r_b, "ResearchAssistant").unwrap();
    let mem2_raw = read_document_record(&p_b, "s3a-harness/agent/memory/long/000002.v1.json")
        .unwrap()
        .unwrap();
    let mem2_tamp = String::from_utf8(mem2_raw)
        .unwrap()
        .replace("Long-term note number 2", "Tampered note number 2");
    write_document_record_kind(
        &p_b,
        DOC_KIND_JSON,
        "s3a-harness/agent/memory/long/000002.v1.json",
        mem2_tamp.as_bytes(),
    )
    .unwrap();
    assert!(load_effective_agent_memory(&r_b, "ResearchAssistant", None).is_err());
    let _ = fs::remove_dir_all(&r_b);

    // (c) well-formed next amendment signed by Bob's key but carrying Ashley's public_key_hex
    let (r_c, ak_c, _, ash_sk, _, _) = setup_agent_and_keys("c6c", "scholar");
    seed_three_long_memories(&r_c);
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:0",
            "--reason",
            "ok",
            "--human",
            "Ashley",
            "--key",
            ak_c.to_str().unwrap(),
            "--root",
            r_c.to_str().unwrap(),
        ])
        .0
    );
    let p_c = agent_file_path(&r_c, "ResearchAssistant").unwrap();
    let mut entry: serde_json::Value = serde_json::from_slice(
        &read_document_record(&p_c, &memory_amendment_key(0))
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let bob_sk = SigningKey::from_bytes(&BOB_SEED);
    use ed25519_dalek::Signer;
    let fake_sig = bob_sk.sign(b"wrong key");
    entry["signature_hex"] = serde_json::Value::String(hex::encode(fake_sig.to_bytes()));
    let _ = ash_sk;
    write_document_record_kind(
        &p_c,
        DOC_KIND_JSON,
        &memory_amendment_key(0),
        serde_json::to_vec(&entry).unwrap().as_slice(),
    )
    .unwrap();
    assert!(load_effective_agent_memory(&r_c, "ResearchAssistant", None).is_err());
    let _ = fs::remove_dir_all(&r_c);

    // (d) gap: 000003 when only 000000 exists
    let (r_d, ak_d, _, _, _, _) = setup_agent_and_keys("c6d", "scholar");
    seed_three_long_memories(&r_d);
    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:0",
            "--reason",
            "ok",
            "--human",
            "Ashley",
            "--key",
            ak_d.to_str().unwrap(),
            "--root",
            r_d.to_str().unwrap(),
        ])
        .0
    );
    let p_d = agent_file_path(&r_d, "ResearchAssistant").unwrap();
    let raw_d0 = read_document_record(&p_d, &memory_amendment_key(0))
        .unwrap()
        .unwrap();
    write_document_record_kind(&p_d, DOC_KIND_JSON, &memory_amendment_key(3), &raw_d0).unwrap();
    assert!(load_effective_agent_memory(&r_d, "ResearchAssistant", None).is_err());
    let _ = fs::remove_dir_all(&r_d);
}

#[test]
fn case7_revocation_is_labeled_not_hidden() {
    let (root, ash_key, _, ash_sk, _, _) = setup_agent_and_keys("c7", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "stale",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );
    revoke_human_key(
        &root,
        "Ashley",
        &hex::encode(ash_sk.verifying_key().to_bytes()),
    )
    .unwrap();

    let (ok, out, err) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--root",
        root_str,
    ]);
    assert!(ok, "show after revocation failed: {}", err);
    assert!(!out.contains("Long-term note number 1"));
    assert!(
        out.contains("(key_revoked)"),
        "expected key_revoked, got:\n{}",
        out
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case8_022_behavior_unchanged_without_amendments() {
    let (root, _, _, _, _, _) = setup_agent_and_keys("c8", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    let (ok_p, out_p, err_p) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--root",
        root_str,
    ]);
    assert!(ok_p, "{}", err_p);
    assert!(out_p.contains("Long-term note number 0"));
    assert!(out_p.contains("Long-term note number 1"));
    assert!(out_p.contains("Long-term note number 2"));
    assert!(!out_p.contains("amendment"));

    let (ok_j, out_j, err_j) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--json",
        "--root",
        root_str,
    ]);
    assert!(ok_j, "{}", err_j);
    let vj: serde_json::Value = serde_json::from_str(&out_j).unwrap();
    assert_eq!(vj["long_term"].as_array().unwrap().len(), 3);
    assert_eq!(vj["long_term"][0]["text"], "Long-term note number 0");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case9_sealed_fails_closed_reads_work() {
    let (root, ash_key, _, _, _, _) = setup_agent_and_keys("c9", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    assert!(run_cli(&["agent", "seal", "ResearchAssistant", "--root", root_str]).0);
    let agent_path = agent_file_path(&root, "ResearchAssistant").unwrap();
    let sealed_sha = file_sha256(&agent_path);

    let (ok_f, _, err_f) = run_cli(&[
        "agent",
        "memory",
        "forget",
        "ResearchAssistant",
        "--target",
        "long:1",
        "--reason",
        "stale",
        "--human",
        "Ashley",
        "--key",
        ash_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(!ok_f);
    assert!(err_f.to_lowercase().contains("sealed"), "got: {}", err_f);
    assert_eq!(sealed_sha, file_sha256(&agent_path));

    let (ok_s, out_s, err_s) = run_cli(&[
        "agent",
        "memory",
        "show",
        "ResearchAssistant",
        "--root",
        root_str,
    ]);
    assert!(ok_s, "show on sealed failed: {}", err_s);
    assert!(out_s.contains("Long-term note number 1"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case10_grants_nothing_and_no_agent_path() {
    let (root, ash_key, _, _, _, _) = setup_agent_and_keys("c10", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    let agent_path = agent_file_path(&root, "ResearchAssistant").unwrap();
    let reg_path = root.join("humans").join("registry.s3a");
    let reg_sha_before = file_sha256(&reg_path);
    let tile18_before =
        s3a_harness::named_agent::load_matching_tile18_record(&agent_path, "ResearchAssistant")
            .unwrap();

    assert!(
        run_cli(&[
            "agent",
            "memory",
            "forget",
            "ResearchAssistant",
            "--target",
            "long:1",
            "--reason",
            "stale",
            "--human",
            "Ashley",
            "--key",
            ash_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    assert_eq!(reg_sha_before, file_sha256(&reg_path));
    let tile18_after =
        s3a_harness::named_agent::load_matching_tile18_record(&agent_path, "ResearchAssistant")
            .unwrap();
    assert_eq!(
        bytemuck::bytes_of(&tile18_before),
        bytemuck::bytes_of(&tile18_after)
    );

    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    for f in rs_files {
        let name = f.file_name().unwrap().to_string_lossy();
        if matches!(name.as_ref(), "memory_amendment.rs" | "lib.rs" | "main.rs") {
            continue;
        }
        let body = fs::read_to_string(&f).unwrap();
        assert!(
            !body.contains("memory_amendment")
                && !body.contains("amend_agent_memory")
                && !body.contains("load_effective_agent_memory"),
            "unexpected memory_amendment reference in {}",
            f.display()
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case11_no_secrets() {
    let (root, ash_key, _, _, _, _) = setup_agent_and_keys("c11", "scholar");
    let root_str = root.to_str().unwrap();
    seed_three_long_memories(&root);

    let (ok, out, _) = run_cli(&[
        "agent",
        "memory",
        "forget",
        "ResearchAssistant",
        "--target",
        "long:1",
        "--reason",
        "stale",
        "--human",
        "Ashley",
        "--key",
        ash_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok);
    let seed_lower = hex::encode(ASHLEY_SEED);
    let seed_upper = seed_lower.to_ascii_uppercase();
    assert!(!out.contains(&seed_lower) && !out.contains(&seed_upper));

    let agent_path = agent_file_path(&root, "ResearchAssistant").unwrap();
    let bytes = fs::read(&agent_path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains(&seed_lower) && !text.contains(&seed_upper));
    assert!(!bytes.windows(32).any(|w| w == ASHLEY_SEED));

    let _ = fs::remove_dir_all(&root);
}
