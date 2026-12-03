use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, MmapReader, QuerySieve, SealOptionsV2};
use s3a_harness::enforcement::EnforcementGate;
use s3a_harness::{
    add_human_key, add_job_contract, client_identity_path, contract_signature_key,
    contract_signature_message, find_job_contract, human_registry_path, job_contract_key,
    known_profile_ids, load_job_contracts, revoke_human_key, set_agent_charter, set_agent_limits,
    set_client_identity, AgentCharterInput, AgentLimitsInput, ClientIdentityInput,
    JobContractDataBounds, JobContractInput, AGENT_CHARTER_KEY, JOB_CONTRACT_PREFIX,
    JOB_CONTRACT_SIGNATURE_PREFIX,
};
use s3a_pack_scholar::ScholarQueryExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const ASHLEY_SEED: [u8; 32] = [0x11; 32];
const BOB_SEED: [u8; 32] = [0x22; 32];

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("s3a_na04_{}_{}", prefix, unique));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn file_sha256(path: &Path) -> String {
    sha256_hex(&fs::read(path).unwrap())
}

fn run_cli(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(harness_bin()).args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn assert_no_forbidden_wording(s: &str, context: &str) {
    let lower = s.to_ascii_lowercase();
    for word in ["approved", "authorized", "accepted"] {
        assert!(
            !lower.contains(word),
            "forbidden word '{}' in {}: {}",
            word,
            context,
            s
        );
    }
}

fn write_keypair_files(dir: &Path, stem: &str, seed: &[u8; 32]) -> (PathBuf, PathBuf, String) {
    let sk = SigningKey::from_bytes(seed);
    let vk_hex = hex::encode(sk.verifying_key().to_bytes());
    let key_path = dir.join(format!("{}.key", stem));
    let pub_path = dir.join(format!("{}.pub", stem));
    fs::write(&key_path, format!("{}\n", hex::encode(seed))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    fs::write(&pub_path, format!("{}\n", vk_hex)).unwrap();
    (key_path, pub_path, vk_hex)
}

fn non_scholar_profile() -> &'static str {
    known_profile_ids()
        .iter()
        .copied()
        .find(|id| id.as_str() != "scholar")
        .expect("at least one non-scholar profile id must exist")
        .as_str()
}

fn init_agent_cli(root: &Path, name: &str, profile: &str) {
    let (ok, _out, err) = run_cli(&[
        "agent",
        "init",
        name,
        "--root",
        root.to_str().unwrap(),
        "--profile",
        profile,
    ]);
    assert!(ok, "agent init failed: {}", err);
}

fn setup_prereqs(
    root: &Path,
    agent_name: &str,
    profile: &str,
    tools: Vec<String>,
) -> (PathBuf, String) {
    init_agent_cli(root, agent_name, profile);
    let root_str = root.to_str().unwrap();

    let (ok_c, _, err_c) = run_cli(&[
        "client",
        "set",
        "--name",
        "Client Alpha",
        "--project-number",
        "P-100",
        "--project-name",
        "Proj Alpha",
        "--root",
        root_str,
    ]);
    assert!(ok_c, "client set failed: {}", err_c);

    let (ashley_key, ashley_pub, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (ok_h, _, err_h) = run_cli(&[
        "agent",
        "human",
        "add",
        "Ashley",
        "--pub",
        ashley_pub.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok_h, "human add failed: {}", err_h);

    let charter_file = root.join("charter.json");
    fs::write(
        &charter_file,
        serde_json::to_vec_pretty(&json!({
            "principal": "Ashley",
            "job_description": "Literature synthesis",
            "prime_directive": "Report only verified sources",
            "goals": ["Summarize"],
            "skills": ["reading"],
            "tools": tools,
        }))
        .unwrap(),
    )
    .unwrap();
    let (ok_ch, _, err_ch) = run_cli(&[
        "agent",
        "charter",
        "set",
        agent_name,
        "--from",
        charter_file.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok_ch, "charter set failed: {}", err_ch);

    let limits_file = root.join("limits.json");
    fs::write(
        &limits_file,
        serde_json::to_vec_pretty(&json!({
            "read_paths": ["docs", "inbox"],
            "write_paths": ["drafts"],
            "egress_hosts": ["api.example.org", "a.example.net"],
        }))
        .unwrap(),
    )
    .unwrap();
    let (ok_lim, _, err_lim) = run_cli(&[
        "agent",
        "limits",
        "set",
        agent_name,
        "--from",
        limits_file.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok_lim, "limits set failed: {}", err_lim);

    (ashley_key, ashley_pk)
}

fn write_json_file(dir: &Path, name: &str, v: &Value) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    p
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
fn case1_round_trip_from_file_and_non_scholar_profile() {
    // Scholar profile
    {
        let guard = TempDirGuard::new("c1_scholar");
        let root = &guard.path;
        let (ashley_key, ashley_pk) = setup_prereqs(
            root,
            "ResearchAssistant",
            "scholar",
            vec!["read_file".to_string(), "openalex_query".to_string()],
        );
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);

        // Update client identity so current (seq 1) differs from first (seq 0).
        let (ok_c2, _, err_c2) = run_cli(&[
            "client",
            "set",
            "--name",
            "Client Alpha",
            "--project-number",
            "P-101",
            "--project-name",
            "Proj Alpha v2",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(ok_c2, "second client set failed: {}", err_c2);

        let contract_file = write_json_file(
            root,
            "c.json",
            &json!({
                "job_id": "job-2026-01",
                "scope": "Review docs and draft notes",
                "tools": ["read_file"],
                "data_bounds": {
                    "read_paths": ["docs"],
                    "write_paths": ["drafts"],
                    "egress_hosts": ["api.example.org"]
                },
                "involves_live_changes": false,
                "involves_customer_contact": false,
                "involves_personal_data": false,
                "starts_at_ms": 1_700_000_000_000u64,
                "ends_at_ms": 1_700_086_400_000u64
            }),
        );

        let (ok, out, err) = run_cli(&[
            "agent",
            "contract",
            "add",
            "ResearchAssistant",
            "--from",
            contract_file.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(ok, "contract add failed: {}", err);
        assert!(out.contains("job-2026-01"));
        assert_no_forbidden_wording(&out, "case1 add stdout");

        let agent_path = root.join("agents").join("ResearchAssistant.s3a");
        let raw_c = read_document_record(&agent_path, &job_contract_key(0))
            .unwrap()
            .unwrap();
        let contract_sha = sha256_hex(&raw_c);
        let cv: Value = serde_json::from_slice(&raw_c).unwrap();

        let id_bytes = read_document_record(
            &client_identity_path(root),
            &s3a_harness::client_identity_record_key(1),
        )
        .unwrap()
        .unwrap();
        let id_sha = sha256_hex(&id_bytes);
        let charter_bytes = read_document_record(&agent_path, AGENT_CHARTER_KEY)
            .unwrap()
            .unwrap();
        let charter_sha = sha256_hex(&charter_bytes);
        let limits_bytes = read_document_record(&agent_path, &s3a_harness::agent_limits_key(0))
            .unwrap()
            .unwrap();
        let limits_sha = sha256_hex(&limits_bytes);

        assert_eq!(cv["schema"], "s3a.agent.contract");
        assert_eq!(cv["version"], 1);
        assert_eq!(cv["job_id"], "job-2026-01");
        assert_eq!(cv["scope"], "Review docs and draft notes");
        assert_eq!(cv["tools"], json!(["read_file"]));
        assert_eq!(cv["client"]["client_name"], "Client Alpha");
        assert_eq!(cv["client"]["project_number"], "P-101");
        assert_eq!(cv["client"]["project_name"], "Proj Alpha v2");
        assert_eq!(cv["client"]["identity_seq"], 1);
        assert_eq!(cv["client"]["identity_sha256"], id_sha);
        assert_eq!(cv["charter_sha256"], charter_sha);
        assert_eq!(cv["limits_seq"], 0);
        assert_eq!(cv["limits_sha256"], limits_sha);

        let raw_s = read_document_record(&agent_path, &contract_signature_key(0))
            .unwrap()
            .unwrap();
        let sv: Value = serde_json::from_slice(&raw_s).unwrap();
        assert_eq!(sv["contract_seq"], 0);
        assert_eq!(sv["contract_sha256"], contract_sha);
        assert_eq!(sv["job_id"], "job-2026-01");
        assert_eq!(sv["human_id"], "Ashley");
        assert_eq!(sv["public_key_hex"], ashley_pk);

        let msg = format!(
            "s3a.agent.contract.signature.v1\n\
             agent_name={}\n\
             agent_id={}\n\
             contract_seq=0\n\
             contract_sha256={}\n\
             job_id=job-2026-01\n\
             human_id=Ashley\n\
             public_key_hex={}\n",
            cv["agent_name"].as_str().unwrap(),
            cv["agent_id"].as_str().unwrap(),
            contract_sha,
            ashley_pk
        );
        let sig_bytes: [u8; 64] = hex::decode(sv["signature_hex"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let sig = Signature::from_bytes(&sig_bytes);
        VerifyingKey::from(&sk)
            .verify(msg.as_bytes(), &sig)
            .unwrap();

        let view = load_job_contracts(root, "ResearchAssistant").unwrap();
        let found = find_job_contract(&view, "job-2026-01").unwrap();
        assert_eq!(found.signature_status, "verified");
        assert!(found.client_identity_current);
        assert!(found.charter_current);
        assert!(found.limits_current);

        let (ok_show, out_show, err_show) = run_cli(&[
            "agent",
            "contract",
            "show",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(ok_show, "contract show failed: {}", err_show);
        assert!(out_show
            .contains("Principal: Ashley (signed; signature verified against registered key"));
        assert!(out_show.contains("A contract is a record of what was agreed. It grants no permission and does not replace any human gate."));
        assert_no_forbidden_wording(&out_show, "case1 show stdout");
    }

    // Non-scholar profile with tools: []
    {
        let guard = TempDirGuard::new("c1_nonscholar");
        let root = &guard.path;
        let profile = non_scholar_profile();
        let (ashley_key, _pk) = setup_prereqs(root, "NonScholar", profile, vec![]);
        let contract_file = write_json_file(
            root,
            "c.json",
            &json!({
                "job_id": "job-ns-01",
                "scope": "No tools job",
                "tools": [],
                "data_bounds": {
                    "read_paths": ["docs"],
                    "write_paths": [],
                    "egress_hosts": []
                },
                "involves_live_changes": false,
                "involves_customer_contact": false,
                "involves_personal_data": false,
                "starts_at_ms": 1000,
                "ends_at_ms": 2000
            }),
        );
        let (ok, _out, err) = run_cli(&[
            "agent",
            "contract",
            "add",
            "NonScholar",
            "--from",
            contract_file.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(ok, "non-scholar contract add failed: {}", err);
    }
}

#[test]
fn case2_narrowing_only() {
    let guard = TempDirGuard::new("c2");
    let root = &guard.path;
    let (_key, _pk) = setup_prereqs(root, "Narrow", "scholar", vec!["read_file".to_string()]);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    let agent_path = root.join("agents").join("Narrow.s3a");
    let sha_before = file_sha256(&agent_path);

    let bad_cases = vec![
        // Tool not in charter
        JobContractInput {
            job_id: "j1".to_string(),
            scope: "bad tool".to_string(),
            tools: vec!["openalex_query".to_string()],
            data_bounds: JobContractDataBounds {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        // Read path outside limits
        JobContractInput {
            job_id: "j2".to_string(),
            scope: "bad read".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec!["other".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        // docs-old when limits say docs
        JobContractInput {
            job_id: "j3".to_string(),
            scope: "docs-old prefix".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec!["docs-old".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        // Write path only in limits read_paths
        JobContractInput {
            job_id: "j4".to_string(),
            scope: "write in read".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec![],
                write_paths: vec!["docs".to_string()],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        // Egress host not covered
        JobContractInput {
            job_id: "j5".to_string(),
            scope: "bad host".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec!["www.example.org".to_string()],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        // *.example.net when limits only list a.example.net
        JobContractInput {
            job_id: "j6".to_string(),
            scope: "wildcard wider".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec!["*.example.net".to_string()],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
    ];

    for bad in &bad_cases {
        assert!(
            add_job_contract(root, "Narrow", bad, "Ashley", &sk).is_err(),
            "expected refusal for {}",
            bad.job_id
        );
        assert_eq!(file_sha256(&agent_path), sha_before);
    }
}

#[test]
fn case3_prerequisites() {
    let base_input = JobContractInput {
        job_id: "j0".to_string(),
        scope: "Scope".to_string(),
        tools: vec![],
        data_bounds: JobContractDataBounds {
            read_paths: vec![],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        involves_live_changes: false,
        involves_customer_contact: false,
        involves_personal_data: false,
        starts_at_ms: 10,
        ends_at_ms: 20,
    };

    // No client identity (message names client set)
    {
        let guard = TempDirGuard::new("c3_noclient");
        let root = &guard.path;
        init_agent_cli(root, "A", "scholar");
        let (_k, _p, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "Ashley", &pk).unwrap();
        set_agent_charter(
            root,
            "A",
            &AgentCharterInput {
                principal: "Ashley".to_string(),
                job_description: "d".to_string(),
                prime_directive: "p".to_string(),
                goals: vec!["g".to_string()],
                skills: vec!["s".to_string()],
                tools: vec![],
            },
            None,
            false,
        )
        .unwrap();
        set_agent_limits(
            root,
            "A",
            &AgentLimitsInput {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            "Ashley",
            &sk,
        )
        .unwrap();
        let sha_before = file_sha256(&root.join("agents").join("A.s3a"));
        let err = add_job_contract(root, "A", &base_input, "Ashley", &sk)
            .unwrap_err()
            .to_string();
        assert!(err.contains("client set"), "err: {}", err);
        assert_eq!(file_sha256(&root.join("agents").join("A.s3a")), sha_before);
    }

    // No charter
    {
        let guard = TempDirGuard::new("c3_nocharter");
        let root = &guard.path;
        init_agent_cli(root, "A", "scholar");
        set_client_identity(
            root,
            &ClientIdentityInput {
                client_name: "C".to_string(),
                project_number: Some("P-1".to_string()),
                project_name: None,
            },
        )
        .unwrap();
        let (_k, _p, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "Ashley", &pk).unwrap();
        set_agent_limits(
            root,
            "A",
            &AgentLimitsInput {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            "Ashley",
            &sk,
        )
        .unwrap();
        let sha_before = file_sha256(&root.join("agents").join("A.s3a"));
        assert!(add_job_contract(root, "A", &base_input, "Ashley", &sk).is_err());
        assert_eq!(file_sha256(&root.join("agents").join("A.s3a")), sha_before);
    }

    // No limits
    {
        let guard = TempDirGuard::new("c3_nolimits");
        let root = &guard.path;
        init_agent_cli(root, "A", "scholar");
        set_client_identity(
            root,
            &ClientIdentityInput {
                client_name: "C".to_string(),
                project_number: Some("P-1".to_string()),
                project_name: None,
            },
        )
        .unwrap();
        let (_k, _p, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "Ashley", &pk).unwrap();
        set_agent_charter(
            root,
            "A",
            &AgentCharterInput {
                principal: "Ashley".to_string(),
                job_description: "d".to_string(),
                prime_directive: "p".to_string(),
                goals: vec!["g".to_string()],
                skills: vec!["s".to_string()],
                tools: vec![],
            },
            None,
            false,
        )
        .unwrap();
        let sha_before = file_sha256(&root.join("agents").join("A.s3a"));
        assert!(add_job_contract(root, "A", &base_input, "Ashley", &sk).is_err());
        assert_eq!(file_sha256(&root.join("agents").join("A.s3a")), sha_before);
    }

    // Principal not registered & key mismatch
    {
        let guard = TempDirGuard::new("c3_badkey");
        let root = &guard.path;
        let (_ashley_key, _pk) = setup_prereqs(root, "A", "scholar", vec![]);
        let sk_bob = SigningKey::from_bytes(&BOB_SEED);
        let sha_before = file_sha256(&root.join("agents").join("A.s3a"));
        assert!(add_job_contract(root, "A", &base_input, "Bob", &sk_bob).is_err());
        assert_eq!(file_sha256(&root.join("agents").join("A.s3a")), sha_before);
        assert!(add_job_contract(root, "A", &base_input, "Ashley", &sk_bob).is_err());
        assert_eq!(file_sha256(&root.join("agents").join("A.s3a")), sha_before);
    }
}

#[test]
fn case4_input_refusals() {
    let guard = TempDirGuard::new("c4");
    let root = &guard.path;
    let (ashley_key, _pk) = setup_prereqs(root, "A", "scholar", vec!["read_file".to_string()]);
    let agent_path = root.join("agents").join("A.s3a");

    // Add one valid contract first so duplicate job_id can be tested
    let valid = write_json_file(
        root,
        "valid.json",
        &json!({
            "job_id": "job-1",
            "scope": "Valid scope",
            "tools": ["read_file"],
            "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []},
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 100,
            "ends_at_ms": 200
        }),
    );
    let (ok0, _, err0) = run_cli(&[
        "agent",
        "contract",
        "add",
        "A",
        "--from",
        valid.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok0, "valid contract add failed: {}", err0);
    let sha_before = file_sha256(&agent_path);

    let long_id = "a".repeat(65);
    let bad_jsons = vec![
        json!({"job_id": "x1", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2, "price": 10}),
        json!({"job_id": "x2", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2, "client": {"client_name": "X"}}),
        json!({"job_id": "x3", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2, "charter_sha256": "abc"}),
        json!({"job_id": "job-1", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
        json!({"job_id": "", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
        json!({"job_id": "../x", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
        json!({"job_id": long_id, "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
        json!({"job_id": "x4", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 200, "ends_at_ms": 200}),
        json!({"job_id": "x5", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 0, "ends_at_ms": 200}),
        json!({"job_id": "x6", "scope": "s", "tools": ["read_file", "read_file"], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
        json!({"job_id": "x7", "scope": "", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
        json!({"job_id": "x8", "scope": " padded ", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 1, "ends_at_ms": 2}),
    ];

    for (idx, bj) in bad_jsons.iter().enumerate() {
        let p = write_json_file(root, &format!("bad_{}.json", idx), bj);
        let (ok, _, _) = run_cli(&[
            "agent",
            "contract",
            "add",
            "A",
            "--from",
            p.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok, "bad json {} should have been refused", idx);
        assert_eq!(file_sha256(&agent_path), sha_before);
    }
}

#[test]
fn case5_pins_report_change_not_error() {
    let guard = TempDirGuard::new("c5");
    let root = &guard.path;
    let (ashley_key, _pk) = setup_prereqs(root, "Pinned", "scholar", vec!["read_file".to_string()]);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);

    add_job_contract(
        root,
        "Pinned",
        &JobContractInput {
            job_id: "pin-1".to_string(),
            scope: "Pinned job".to_string(),
            tools: vec!["read_file".to_string()],
            data_bounds: JobContractDataBounds {
                read_paths: vec!["docs".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 100,
            ends_at_ms: 200,
        },
        "Ashley",
        &sk,
    )
    .unwrap();

    let agent_path = root.join("agents").join("Pinned.s3a");
    let contract_bytes_before = read_document_record(&agent_path, &job_contract_key(0))
        .unwrap()
        .unwrap();

    // Update client identity and limits
    let (ok_c, _, err_c) = run_cli(&[
        "client",
        "set",
        "--name",
        "Client Alpha",
        "--project-number",
        "P-100",
        "--project-name",
        "Proj Beta",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_c, "client set failed: {}", err_c);

    let limits2 = write_json_file(
        root,
        "limits2.json",
        &json!({"read_paths": ["inbox"], "write_paths": [], "egress_hosts": []}),
    );
    let (ok_l, _, err_l) = run_cli(&[
        "agent",
        "limits",
        "set",
        "Pinned",
        "--from",
        limits2.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_l, "limits set v1 failed: {}", err_l);

    let (ok_show, out_show, err_show) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Pinned",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_show, "contract show failed: {}", err_show);
    assert!(out_show.contains("Pinned client identity: changed since signing"));
    assert!(out_show.contains("Pinned limits: changed since signing"));

    let (ok_j, out_j, err_j) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Pinned",
        "--json",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_j, "contract show --json failed: {}", err_j);
    let vj: Value = serde_json::from_str(&out_j).unwrap();
    assert_eq!(vj["contracts"][0]["client_identity_current"], false);
    assert_eq!(vj["contracts"][0]["limits_current"], false);
    assert_eq!(vj["contracts"][0]["charter_current"], true);

    let contract_bytes_after = read_document_record(&agent_path, &job_contract_key(0))
        .unwrap()
        .unwrap();
    assert_eq!(contract_bytes_before, contract_bytes_after);
}

#[test]
fn case6_tampering_fails_closed() {
    // (a) overwrite contract 0 changing scope -> signature contract_sha256 no longer matches
    {
        let guard = TempDirGuard::new("c6a");
        let root = &guard.path;
        let (ashley_key, _) = setup_prereqs(root, "T6a", "scholar", vec![]);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_job_contract(
            root,
            "T6a",
            &JobContractInput {
                job_id: "j1".to_string(),
                scope: "OriginalSecretScope".to_string(),
                tools: vec![],
                data_bounds: JobContractDataBounds {
                    read_paths: vec![],
                    write_paths: vec![],
                    egress_hosts: vec![],
                },
                involves_live_changes: false,
                involves_customer_contact: false,
                involves_personal_data: false,
                starts_at_ms: 10,
                ends_at_ms: 20,
            },
            "Ashley",
            &sk,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T6a.s3a");
        let raw = read_document_record(&agent_path, &job_contract_key(0))
            .unwrap()
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        v["scope"] = json!("TamperedScope");
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_contract_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();

        let (ok_s, out_s, _) = run_cli(&[
            "agent",
            "contract",
            "show",
            "T6a",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        assert!(!out_s.contains("TamperedScope"));
        let f = write_json_file(
            root,
            "c2.json",
            &json!({"job_id": "j2", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 10, "ends_at_ms": 20}),
        );
        let (ok_a, _, _) = run_cli(&[
            "agent",
            "contract",
            "add",
            "T6a",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_a);
    }

    // (b) signature entry signed by Bob's key carrying Ashley's public_key_hex
    {
        let guard = TempDirGuard::new("c6b");
        let root = &guard.path;
        let (ashley_key, _) = setup_prereqs(root, "T6b", "scholar", vec![]);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        let sk_bob = SigningKey::from_bytes(&BOB_SEED);
        let (_, sig0) = add_job_contract(
            root,
            "T6b",
            &JobContractInput {
                job_id: "j1".to_string(),
                scope: "SecretScopeB".to_string(),
                tools: vec![],
                data_bounds: JobContractDataBounds {
                    read_paths: vec![],
                    write_paths: vec![],
                    egress_hosts: vec![],
                },
                involves_live_changes: false,
                involves_customer_contact: false,
                involves_personal_data: false,
                starts_at_ms: 10,
                ends_at_ms: 20,
            },
            "Ashley",
            &sk,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T6b.s3a");
        let msg = contract_signature_message(
            "T6b",
            &sig0.agent_id,
            0,
            &sig0.contract_sha256,
            "j1",
            "Ashley",
            &sig0.public_key_hex,
        );
        let mut forged = serde_json::to_value(&sig0).unwrap();
        forged["signature_hex"] = json!(hex::encode(sk_bob.sign(&msg).to_bytes()));
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &contract_signature_key(0),
            &serde_json::to_vec(&forged).unwrap(),
        )
        .unwrap();

        let (ok_s, out_s, _) = run_cli(&[
            "agent",
            "contract",
            "show",
            "T6b",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        assert!(!out_s.contains("SecretScopeB"));
        let f = write_json_file(
            root,
            "c2.json",
            &json!({"job_id": "j2", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 10, "ends_at_ms": 20}),
        );
        let (ok_a, _, _) = run_cli(&[
            "agent",
            "contract",
            "add",
            "T6b",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_a);
    }

    // (c) gap in stream
    {
        let guard = TempDirGuard::new("c6c");
        let root = &guard.path;
        let (ashley_key, _) = setup_prereqs(root, "T6c", "scholar", vec![]);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        let (c0, _) = add_job_contract(
            root,
            "T6c",
            &JobContractInput {
                job_id: "j1".to_string(),
                scope: "SecretScopeC".to_string(),
                tools: vec![],
                data_bounds: JobContractDataBounds {
                    read_paths: vec![],
                    write_paths: vec![],
                    egress_hosts: vec![],
                },
                involves_live_changes: false,
                involves_customer_contact: false,
                involves_personal_data: false,
                starts_at_ms: 10,
                ends_at_ms: 20,
            },
            "Ashley",
            &sk,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T6c.s3a");
        let mut gap = serde_json::to_value(&c0).unwrap();
        gap["seq"] = json!(2);
        gap["job_id"] = json!("j-gap");
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_contract_key(2),
            &serde_json::to_vec(&gap).unwrap(),
        )
        .unwrap();

        let (ok_s, out_s, _) = run_cli(&[
            "agent",
            "contract",
            "show",
            "T6c",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        assert!(!out_s.contains("SecretScopeC"));
        let f = write_json_file(
            root,
            "c2.json",
            &json!({"job_id": "j2", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 10, "ends_at_ms": 20}),
        );
        let (ok_a, _, _) = run_cli(&[
            "agent",
            "contract",
            "add",
            "T6c",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_a);
    }

    // (d) signature whose job_id differs from its contract
    {
        let guard = TempDirGuard::new("c6d");
        let root = &guard.path;
        let (ashley_key, _) = setup_prereqs(root, "T6d", "scholar", vec![]);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        let (_, sig0) = add_job_contract(
            root,
            "T6d",
            &JobContractInput {
                job_id: "j1".to_string(),
                scope: "SecretScopeD".to_string(),
                tools: vec![],
                data_bounds: JobContractDataBounds {
                    read_paths: vec![],
                    write_paths: vec![],
                    egress_hosts: vec![],
                },
                involves_live_changes: false,
                involves_customer_contact: false,
                involves_personal_data: false,
                starts_at_ms: 10,
                ends_at_ms: 20,
            },
            "Ashley",
            &sk,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T6d.s3a");
        let msg = contract_signature_message(
            "T6d",
            &sig0.agent_id,
            0,
            &sig0.contract_sha256,
            "j-other",
            "Ashley",
            &sig0.public_key_hex,
        );
        let mut bad_sig = serde_json::to_value(&sig0).unwrap();
        bad_sig["job_id"] = json!("j-other");
        bad_sig["signature_hex"] = json!(hex::encode(sk.sign(&msg).to_bytes()));
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &contract_signature_key(0),
            &serde_json::to_vec(&bad_sig).unwrap(),
        )
        .unwrap();

        let (ok_s, out_s, _) = run_cli(&[
            "agent",
            "contract",
            "show",
            "T6d",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        assert!(!out_s.contains("SecretScopeD"));
        let f = write_json_file(
            root,
            "c2.json",
            &json!({"job_id": "j2", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 10, "ends_at_ms": 20}),
        );
        let (ok_a, _, _) = run_cli(&[
            "agent",
            "contract",
            "add",
            "T6d",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_a);
    }
}

#[test]
fn case7_revocation_labeled() {
    let guard = TempDirGuard::new("c7");
    let root = &guard.path;
    let (_ashley_key, ashley_pk) = setup_prereqs(root, "Revoked", "scholar", vec![]);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);

    add_job_contract(
        root,
        "Revoked",
        &JobContractInput {
            job_id: "j1".to_string(),
            scope: "Scope".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        "Ashley",
        &sk,
    )
    .unwrap();

    revoke_human_key(root, "Ashley", &ashley_pk).unwrap();

    let (ok, out, err) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Revoked",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "contract show failed after revocation: {}", err);
    assert!(out.contains("key_revoked"), "out: {}", out);
}

#[test]
fn case8_sealed_fails_closed_reads_work() {
    let guard = TempDirGuard::new("c8");
    let root = &guard.path;
    let (ashley_key, _) = setup_prereqs(root, "Sealed", "scholar", vec![]);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);

    add_job_contract(
        root,
        "Sealed",
        &JobContractInput {
            job_id: "j1".to_string(),
            scope: "Sealed scope".to_string(),
            tools: vec![],
            data_bounds: JobContractDataBounds {
                read_paths: vec![],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            involves_live_changes: false,
            involves_customer_contact: false,
            involves_personal_data: false,
            starts_at_ms: 10,
            ends_at_ms: 20,
        },
        "Ashley",
        &sk,
    )
    .unwrap();

    let agent_path = root.join("agents").join("Sealed.s3a");
    let sealed_tmp = root.join("agents").join("Sealed.sealed.tmp");
    seal_archive_v2(&agent_path, &sealed_tmp, &SealOptionsV2::default()).unwrap();
    fs::rename(&sealed_tmp, &agent_path).unwrap();
    let sha_sealed = file_sha256(&agent_path);

    let f = write_json_file(
        root,
        "c2.json",
        &json!({"job_id": "j2", "scope": "s", "tools": [], "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []}, "involves_live_changes": false, "involves_customer_contact": false, "involves_personal_data": false, "starts_at_ms": 10, "ends_at_ms": 20}),
    );
    let (ok_add, _, _) = run_cli(&[
        "agent",
        "contract",
        "add",
        "Sealed",
        "--from",
        f.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_add, "contract add on sealed file must fail");
    assert_eq!(file_sha256(&agent_path), sha_sealed);

    let (ok_show, out_show, err_show) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Sealed",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_show, "contract show on sealed file failed: {}", err_show);
    assert!(out_show.contains("Sealed scope"));
}

#[test]
fn case9_grants_nothing() {
    let guard = TempDirGuard::new("c9");
    let root = &guard.path;
    let (_ashley_key, _) = setup_prereqs(root, "NoGrant", "scholar", vec!["read_file".to_string()]);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    let agent_path = root.join("agents").join("NoGrant.s3a");

    let gate = EnforcementGate::new();
    let before_err = gate
        .check(
            "NoGrant",
            "approve_publish",
            &json!({"target": "paper1"}),
            100,
        )
        .unwrap_err();

    let docs_before: BTreeMap<String, Vec<u8>> = list_all_documents(&agent_path)
        .unwrap()
        .into_iter()
        .map(|m| {
            let rec = read_document_record(&agent_path, &m.key).unwrap().unwrap();
            (m.key, rec)
        })
        .collect();
    let mmap_before = MmapReader::open(&agent_path).unwrap();
    let tile18_before = QuerySieve::new(&mmap_before).query_agent_registry(None);
    assert_eq!(tile18_before.len(), 1);
    let mask_before = tile18_before[0].0.allowed_tool_mask;
    let reg_sha_before = file_sha256(&human_registry_path(root));
    let client_sha_before = file_sha256(&client_identity_path(root));

    add_job_contract(
        root,
        "NoGrant",
        &JobContractInput {
            job_id: "j1".to_string(),
            scope: "Live + customer + personal".to_string(),
            tools: vec!["read_file".to_string()],
            data_bounds: JobContractDataBounds {
                read_paths: vec!["docs".to_string()],
                write_paths: vec!["drafts".to_string()],
                egress_hosts: vec!["api.example.org".to_string()],
            },
            involves_live_changes: true,
            involves_customer_contact: true,
            involves_personal_data: true,
            starts_at_ms: 100,
            ends_at_ms: 200,
        },
        "Ashley",
        &sk,
    )
    .unwrap();

    let after_err = gate
        .check(
            "NoGrant",
            "approve_publish",
            &json!({"target": "paper1"}),
            101,
        )
        .unwrap_err();
    assert_eq!(before_err, after_err);

    assert_eq!(file_sha256(&human_registry_path(root)), reg_sha_before);
    assert_eq!(file_sha256(&client_identity_path(root)), client_sha_before);

    let mmap_after = MmapReader::open(&agent_path).unwrap();
    let tile18_after = QuerySieve::new(&mmap_after).query_agent_registry(None);
    assert_eq!(tile18_after.len(), 1);
    assert_eq!(tile18_after[0].0.allowed_tool_mask, mask_before);

    let docs_after: BTreeMap<String, Vec<u8>> = list_all_documents(&agent_path)
        .unwrap()
        .into_iter()
        .map(|m| {
            let rec = read_document_record(&agent_path, &m.key).unwrap().unwrap();
            (m.key, rec)
        })
        .collect();
    for (k, v) in &docs_before {
        assert_eq!(docs_after.get(k), Some(v), "existing doc '{}' changed", k);
    }
    let new_keys: Vec<&String> = docs_after
        .keys()
        .filter(|k| !docs_before.contains_key(*k))
        .collect();
    assert_eq!(
        new_keys,
        vec![
            &format!("{}000000.v1.json", JOB_CONTRACT_SIGNATURE_PREFIX),
            &format!("{}000000.v1.json", JOB_CONTRACT_PREFIX),
        ]
    );

    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    let allowed = ["job_contract.rs", "lib.rs", "main.rs"];
    for p in rs_files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if allowed.contains(&fname) {
            continue;
        }
        let content = fs::read_to_string(&p).unwrap();
        for token in ["job_contract", "contract-signature"] {
            assert!(
                !content.contains(token),
                "forbidden token '{}' found in {}",
                token,
                p.display()
            );
        }
    }
}

#[test]
fn case10_no_secrets_and_wording() {
    let guard = TempDirGuard::new("c10");
    let root = &guard.path;
    let (ashley_key, _) = setup_prereqs(root, "Clean", "scholar", vec![]);
    let seed_hex = hex::encode(ASHLEY_SEED);

    let f = write_json_file(
        root,
        "c.json",
        &json!({
            "job_id": "j1",
            "scope": "Plain scope",
            "tools": [],
            "data_bounds": {"read_paths": [], "write_paths": [], "egress_hosts": []},
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 10,
            "ends_at_ms": 20
        }),
    );

    let (ok_s0, out_s0, err_s0) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Clean",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_s0, "empty show failed: {}", err_s0);
    assert!(out_s0.contains("No contracts recorded for Clean"));
    assert_no_forbidden_wording(&out_s0, "case10 empty show");

    let (ok_a, out_a, err_a) = run_cli(&[
        "agent",
        "contract",
        "add",
        "Clean",
        "--from",
        f.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_a, "add failed: {}", err_a);
    assert!(!out_a.contains(&seed_hex));
    assert!(!err_a.contains(&seed_hex));
    assert_no_forbidden_wording(&out_a, "case10 add");

    let (ok_s1, out_s1, err_s1) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Clean",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_s1, "show failed: {}", err_s1);
    assert!(!out_s1.contains(&seed_hex));
    assert_no_forbidden_wording(&out_s1, "case10 show");

    let (ok_sj, out_sj, _) = run_cli(&[
        "agent",
        "contract",
        "show",
        "Clean",
        "--json",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_sj);
    assert!(!out_sj.contains(&seed_hex));
    assert_no_forbidden_wording(&out_sj, "case10 show --json");

    let agent_bytes = fs::read(root.join("agents").join("Clean.s3a")).unwrap();
    let agent_text = String::from_utf8_lossy(&agent_bytes);
    assert!(!agent_text.contains(&seed_hex));
    assert!(!agent_bytes.windows(32).any(|w| w == ASHLEY_SEED));
}
