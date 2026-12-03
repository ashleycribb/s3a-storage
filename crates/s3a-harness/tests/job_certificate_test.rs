use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, SealOptionsV2};
use s3a_harness::enforcement::{AuditLog, EnforcementGate};
use s3a_harness::permissions::SideEffects;
use s3a_harness::{
    add_job_certificate, certificate_signature_key, certificate_signature_message,
    job_certificate_key, job_contract_key, load_job_certificates, revoke_human_key,
    CertificateAuthor, CertificateWorkItemInput, JobCertificateInput, JOB_CERTIFICATE_PREFIX,
    JOB_CERTIFICATE_SIGNATURE_PREFIX,
};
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
        let path = std::env::temp_dir().join(format!("s3a_na05_{}_{}", prefix, unique));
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
    for word in ["pass", "passed", "accepted", "approved", "complete"] {
        assert!(
            !lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| w == word),
            "forbidden status word '{}' in {}: {}",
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

fn setup_agent_and_contract(root: &Path, name: &str) -> (PathBuf, String, PathBuf, String) {
    let root_str = root.to_str().unwrap();
    let (ok_i, _, err_i) = run_cli(&[
        "agent",
        "init",
        name,
        "--root",
        root_str,
        "--profile",
        "scholar",
    ]);
    assert!(ok_i, "agent init failed: {}", err_i);

    let (ok_c, _, err_c) = run_cli(&[
        "client",
        "set",
        "--name",
        "Client Alpha",
        "--project-number",
        "P-200",
        "--root",
        root_str,
    ]);
    assert!(ok_c, "client set failed: {}", err_c);

    let (ashley_key, ashley_pub, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (bob_key, bob_pub, bob_pk) = write_keypair_files(root, "bob", &BOB_SEED);
    assert!(
        run_cli(&[
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root_str
        ])
        .0
    );
    assert!(
        run_cli(&[
            "agent",
            "human",
            "add",
            "Bob",
            "--pub",
            bob_pub.to_str().unwrap(),
            "--root",
            root_str
        ])
        .0
    );

    let charter_f = write_json_file(
        root,
        "charter.json",
        &json!({
            "principal": "Ashley",
            "job_description": "Draft notes",
            "prime_directive": "Cite verified sources",
            "goals": ["Draft"],
            "skills": ["writing"],
            "tools": ["read_file", "openalex_query"]
        }),
    );
    assert!(
        run_cli(&[
            "agent",
            "charter",
            "set",
            name,
            "--from",
            charter_f.to_str().unwrap(),
            "--root",
            root_str
        ])
        .0
    );

    let limits_f = write_json_file(
        root,
        "limits.json",
        &json!({
            "read_paths": ["docs"],
            "write_paths": ["drafts"],
            "egress_hosts": ["api.example.org"]
        }),
    );
    assert!(
        run_cli(&[
            "agent",
            "limits",
            "set",
            name,
            "--from",
            limits_f.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    let contract_f = write_json_file(
        root,
        "contract.json",
        &json!({
            "job_id": "job-01",
            "scope": "Write summary draft",
            "tools": ["read_file"],
            "data_bounds": {"read_paths": ["docs"], "write_paths": ["drafts"], "egress_hosts": []},
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 1000,
            "ends_at_ms": 2000
        }),
    );
    let (ok_co, _, err_co) = run_cli(&[
        "agent",
        "contract",
        "add",
        name,
        "--from",
        contract_f.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok_co, "contract add failed: {}", err_co);

    fs::create_dir_all(root.join("drafts")).unwrap();
    fs::write(
        root.join("drafts").join("report.md"),
        "# Summary\nFindings.\n",
    )
    .unwrap();

    (ashley_key, ashley_pk, bob_key, bob_pk)
}

fn create_real_audit_log(root: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(root.join("logs")).unwrap();
    let log_path = root.join("logs").join("audit.jsonl");
    let log = Arc::new(AuditLog::file(&log_path).unwrap());
    let gate = EnforcementGate::new();
    gate.set_audit_log(log);
    let _ = gate.check_with(
        name,
        "read_file",
        Some(SideEffects::ReadOnly),
        &json!({"path": "docs/a.txt"}),
        1001,
    );
    let _ = gate.check_with(
        name,
        "write_draft",
        None,
        &json!({"path": "drafts/report.md"}),
        1002,
    );
    log_path
}

#[test]
fn case1_self_report_round_trip() {
    let guard = TempDirGuard::new("c1");
    let root = &guard.path;
    setup_agent_and_contract(root, "ResearchAssistant");

    let cert_f = write_json_file(
        root,
        "cert.json",
        &json!({
            "work_items": [{
                "description": "Drafted summary note",
                "tools_used": ["read_file"],
                "evidence": ["drafts/report.md"]
            }],
            "open_items": ["Needs review"]
        }),
    );

    let (ok, out, err) = run_cli(&[
        "agent",
        "certificate",
        "add",
        "ResearchAssistant",
        "--contract",
        "0",
        "--self",
        "--from",
        cert_f.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "certificate add --self failed: {}", err);
    assert_no_forbidden_wording(&out, "case1 add");

    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let raw_cert = read_document_record(&agent_path, &job_certificate_key(0))
        .unwrap()
        .unwrap();
    let cv: Value = serde_json::from_slice(&raw_cert).unwrap();

    let contract_bytes = read_document_record(&agent_path, &job_contract_key(0))
        .unwrap()
        .unwrap();
    let ev_bytes = fs::read(root.join("drafts").join("report.md")).unwrap();

    assert_eq!(cv["schema"], "s3a.agent.certificate");
    assert_eq!(cv["version"], 1);
    assert_eq!(cv["author_kind"], "self");
    assert_eq!(cv["author_id"], "ResearchAssistant");
    assert_eq!(cv["contract_seq"], 0);
    assert_eq!(cv["contract_sha256"], sha256_hex(&contract_bytes));
    assert_eq!(
        cv["work_items"][0]["evidence"][0]["path"],
        "drafts/report.md"
    );
    assert_eq!(
        cv["work_items"][0]["evidence"][0]["sha256"],
        sha256_hex(&ev_bytes)
    );
    assert_eq!(
        cv["work_items"][0]["evidence"][0]["size_bytes"],
        ev_bytes.len() as u64
    );
    assert!(cv["audit"].is_null());

    let (ok_s, out_s, err_s) = run_cli(&[
        "agent",
        "certificate",
        "show",
        "ResearchAssistant",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_s, "certificate show failed: {}", err_s);
    assert!(out_s.contains("Author: self-reported by ResearchAssistant, not verified"));
    assert!(out_s.contains("Audit log: none given"));
    assert!(out_s.contains(
        "A certificate is a record of what was reported. It is not a verdict; a human decides."
    ));
    assert_no_forbidden_wording(&out_s, "case1 show");
}

#[test]
fn case2_human_certificate_signed_with_audit() {
    let guard = TempDirGuard::new("c2");
    let root = &guard.path;
    let (ashley_key, ashley_pk, _, _) = setup_agent_and_contract(root, "ResearchAssistant");
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    let log_path = create_real_audit_log(root, "ResearchAssistant");

    let cert_f = write_json_file(
        root,
        "cert.json",
        &json!({
            "work_items": [{
                "description": "Reviewed draft",
                "tools_used": ["read_file"],
                "evidence": ["drafts/report.md"]
            }],
            "open_items": []
        }),
    );

    let (ok, out, err) = run_cli(&[
        "agent",
        "certificate",
        "add",
        "ResearchAssistant",
        "--contract",
        "0",
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--from",
        cert_f.to_str().unwrap(),
        "--audit",
        "logs/audit.jsonl",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "human certificate add failed: {}", err);
    assert_no_forbidden_wording(&out, "case2 add");

    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let raw_cert = read_document_record(&agent_path, &job_certificate_key(0))
        .unwrap()
        .unwrap();
    let cert_sha = sha256_hex(&raw_cert);
    let cv: Value = serde_json::from_slice(&raw_cert).unwrap();

    let log_bytes = fs::read(&log_path).unwrap();
    let log_text = String::from_utf8(log_bytes.clone()).unwrap();
    let last_line: Value = serde_json::from_str(log_text.lines().last().unwrap()).unwrap();
    assert_eq!(cv["audit"]["path"], "logs/audit.jsonl");
    assert_eq!(cv["audit"]["file_sha256"], sha256_hex(&log_bytes));
    assert_eq!(cv["audit"]["entries"], 2);
    assert_eq!(cv["audit"]["first_seq"], 1);
    assert_eq!(cv["audit"]["last_seq"], 2);
    assert_eq!(cv["audit"]["last_hash"], last_line["hash"]);

    let raw_sig = read_document_record(&agent_path, &certificate_signature_key(0))
        .unwrap()
        .unwrap();
    let sv: Value = serde_json::from_slice(&raw_sig).unwrap();
    let msg = certificate_signature_message(
        "ResearchAssistant",
        cv["agent_id"].as_str().unwrap(),
        0,
        &cert_sha,
        0,
        "Ashley",
        &ashley_pk,
    );
    let sig_bytes: [u8; 64] = hex::decode(sv["signature_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let sig = Signature::from_bytes(&sig_bytes);
    VerifyingKey::from(&sk).verify(&msg, &sig).unwrap();
}

#[test]
fn case3_no_caller_hashes() {
    let guard = TempDirGuard::new("c3");
    let root = &guard.path;
    setup_agent_and_contract(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let sha_before = file_sha256(&agent_path);

    let bad_jsons = [
        json!({
            "work_items": [{"description": "d", "tools_used": [], "evidence": [{"path": "drafts/report.md", "sha256": "abc"}]}],
            "open_items": []
        }),
        json!({
            "work_items": [{"description": "d", "tools_used": [], "evidence": ["drafts/report.md"]}],
            "open_items": [],
            "sha256": "abc"
        }),
        json!({
            "work_items": [{"description": "d", "tools_used": [], "evidence": ["drafts/report.md"]}],
            "open_items": [],
            "size_bytes": 10
        }),
        json!({
            "work_items": [{"description": "d", "tools_used": [], "evidence": ["drafts/report.md"]}],
            "open_items": [],
            "contract_sha256": "abc"
        }),
        json!({
            "work_items": [{"description": "d", "tools_used": [], "evidence": ["drafts/report.md"]}],
            "open_items": [],
            "audit": null
        }),
    ];

    for (i, bj) in bad_jsons.iter().enumerate() {
        let f = write_json_file(root, &format!("bad_{}.json", i), bj);
        let (ok, _, _) = run_cli(&[
            "agent",
            "certificate",
            "add",
            "ResearchAssistant",
            "--contract",
            "0",
            "--self",
            "--from",
            f.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok, "caller hash/extra field {} should be refused", i);
        assert_eq!(file_sha256(&agent_path), sha_before);
    }
}

#[test]
fn case4_evidence_refusals() {
    let guard = TempDirGuard::new("c4");
    let root = &guard.path;
    let outside_guard = TempDirGuard::new("c4_out");
    let outside_file = outside_guard.path.join("outside.txt");
    fs::write(&outside_file, "secret").unwrap();

    setup_agent_and_contract(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let sha_before = file_sha256(&agent_path);

    let bad_evidences = vec![
        vec!["drafts/missing.md".to_string()],
        vec!["drafts".to_string()],
        vec!["../outside.txt".to_string()],
        vec![outside_file.to_str().unwrap().to_string()],
        vec!["agents/ResearchAssistant.s3a".to_string()],
        vec!["humans/registry.s3a".to_string()],
        vec![
            "drafts/report.md".to_string(),
            "drafts/report.md".to_string(),
        ],
    ];

    for ev in &bad_evidences {
        let input = JobCertificateInput {
            work_items: vec![CertificateWorkItemInput {
                description: "Work".to_string(),
                tools_used: vec![],
                evidence: ev.clone(),
            }],
            open_items: vec![],
        };
        assert!(
            add_job_certificate(
                root,
                "ResearchAssistant",
                0,
                &input,
                CertificateAuthor::SelfReport,
                None
            )
            .is_err(),
            "expected refusal for {:?}",
            ev
        );
        assert_eq!(file_sha256(&agent_path), sha_before);
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_file, root.join("drafts").join("link_out.md")).unwrap();
        let input = JobCertificateInput {
            work_items: vec![CertificateWorkItemInput {
                description: "Work".to_string(),
                tools_used: vec![],
                evidence: vec!["drafts/link_out.md".to_string()],
            }],
            open_items: vec![],
        };
        assert!(add_job_certificate(
            root,
            "ResearchAssistant",
            0,
            &input,
            CertificateAuthor::SelfReport,
            None
        )
        .is_err());
        assert_eq!(file_sha256(&agent_path), sha_before);
    }

    #[cfg(windows)]
    {
        let junc = root.join("drafts").join("junc_out");
        let status = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                junc.to_str().unwrap(),
                outside_guard.path.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(status.status.success(), "mklink /J failed: {:?}", status);
        let input = JobCertificateInput {
            work_items: vec![CertificateWorkItemInput {
                description: "Work".to_string(),
                tools_used: vec![],
                evidence: vec!["drafts/junc_out/outside.txt".to_string()],
            }],
            open_items: vec![],
        };
        assert!(add_job_certificate(
            root,
            "ResearchAssistant",
            0,
            &input,
            CertificateAuthor::SelfReport,
            None
        )
        .is_err());
        assert_eq!(file_sha256(&agent_path), sha_before);
    }
}

#[test]
fn case5_contract_refusals() {
    let guard = TempDirGuard::new("c5");
    let root = &guard.path;
    let (_ashley_key, ashley_pk, _, _) = setup_agent_and_contract(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");

    let base = JobCertificateInput {
        work_items: vec![CertificateWorkItemInput {
            description: "Work".to_string(),
            tools_used: vec!["read_file".to_string()],
            evidence: vec!["drafts/report.md".to_string()],
        }],
        open_items: vec![],
    };

    // Missing contract 7
    let sha0 = file_sha256(&agent_path);
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        7,
        &base,
        CertificateAuthor::SelfReport,
        None
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha0);

    // Tool not in contract (openalex_query is in charter, not in contract 0)
    let bad_tool = JobCertificateInput {
        work_items: vec![CertificateWorkItemInput {
            description: "Work".to_string(),
            tools_used: vec!["openalex_query".to_string()],
            evidence: vec!["drafts/report.md".to_string()],
        }],
        open_items: vec![],
    };
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &bad_tool,
        CertificateAuthor::SelfReport,
        None
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha0);

    // Unsigned contract (write contract seq 1 with no signature)
    let raw0 = read_document_record(&agent_path, &job_contract_key(0))
        .unwrap()
        .unwrap();
    let mut c1: Value = serde_json::from_slice(&raw0).unwrap();
    c1["seq"] = json!(1);
    c1["prev_sha256"] = json!(sha256_hex(&raw0));
    c1["job_id"] = json!("job-unsigned");
    write_document_record_kind(
        &agent_path,
        DOC_KIND_JSON,
        &job_contract_key(1),
        &serde_json::to_vec(&c1).unwrap(),
    )
    .unwrap();
    let sha_after_c1 = file_sha256(&agent_path);
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        1,
        &base,
        CertificateAuthor::SelfReport,
        None
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_after_c1);

    // Duplicate self certificate for contract 0
    add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &base,
        CertificateAuthor::SelfReport,
        None,
    )
    .unwrap();
    let sha_after_cert0 = file_sha256(&agent_path);
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &base,
        CertificateAuthor::SelfReport,
        None
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_after_cert0);

    // Contract whose principal key was revoked
    revoke_human_key(root, "Ashley", &ashley_pk).unwrap();
    let sk_bob = SigningKey::from_bytes(&BOB_SEED);
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &base,
        CertificateAuthor::Human {
            human_id: "Bob",
            signing_key: &sk_bob,
        },
        None,
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_after_cert0);
}

#[test]
fn case6_audit_refusals() {
    let guard = TempDirGuard::new("c6");
    let root = &guard.path;
    setup_agent_and_contract(root, "ResearchAssistant");
    let agent_path = root.join("agents").join("ResearchAssistant.s3a");
    let sha_before = file_sha256(&agent_path);

    let input = JobCertificateInput {
        work_items: vec![CertificateWorkItemInput {
            description: "Work".to_string(),
            tools_used: vec![],
            evidence: vec!["drafts/report.md".to_string()],
        }],
        open_items: vec![],
    };

    // Edited line (chain fails)
    let log_path = create_real_audit_log(root, "ResearchAssistant");
    let orig = fs::read_to_string(&log_path).unwrap();
    fs::write(&log_path, orig.replace("docs/a.txt", "docs/tampered.txt")).unwrap();
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &input,
        CertificateAuthor::SelfReport,
        Some("logs/audit.jsonl")
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Non-JSON line
    fs::write(&log_path, "not-json\n").unwrap();
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &input,
        CertificateAuthor::SelfReport,
        Some("logs/audit.jsonl")
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Path outside root
    assert!(add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &input,
        CertificateAuthor::SelfReport,
        Some("../outside.jsonl")
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_before);
}

#[test]
fn case7_tampering_fails_closed() {
    // (a) overwrite contract tail so certificate's contract_sha256 no longer matches
    {
        let guard = TempDirGuard::new("c7a");
        let root = &guard.path;
        let (_, ashley_pk, _, _) = setup_agent_and_contract(root, "T7a");
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_job_certificate(
            root,
            "T7a",
            0,
            &JobCertificateInput {
                work_items: vec![CertificateWorkItemInput {
                    description: "SecretDescA".to_string(),
                    tools_used: vec![],
                    evidence: vec!["drafts/report.md".to_string()],
                }],
                open_items: vec![],
            },
            CertificateAuthor::SelfReport,
            None,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T7a.s3a");
        let raw_c = read_document_record(&agent_path, &job_contract_key(0))
            .unwrap()
            .unwrap();
        let mut cv: Value = serde_json::from_slice(&raw_c).unwrap();
        cv["scope"] = json!("ModifiedScope");
        let new_c_bytes = serde_json::to_vec(&cv).unwrap();
        let new_c_sha = sha256_hex(&new_c_bytes);
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_contract_key(0),
            &new_c_bytes,
        )
        .unwrap();
        // Re-sign contract 0 so contract stream verifies and only cert's contract_sha256 mismatches.
        let raw_csig = read_document_record(&agent_path, &s3a_harness::contract_signature_key(0))
            .unwrap()
            .unwrap();
        let mut csig: Value = serde_json::from_slice(&raw_csig).unwrap();
        csig["contract_sha256"] = json!(new_c_sha);
        let cmsg = s3a_harness::contract_signature_message(
            "T7a",
            cv["agent_id"].as_str().unwrap(),
            0,
            &new_c_sha,
            cv["job_id"].as_str().unwrap(),
            "Ashley",
            &ashley_pk,
        );
        use ed25519_dalek::Signer;
        csig["signature_hex"] = json!(hex::encode(sk.sign(&cmsg).to_bytes()));
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &s3a_harness::contract_signature_key(0),
            &serde_json::to_vec(&csig).unwrap(),
        )
        .unwrap();

        let (ok, out, _) = run_cli(&[
            "agent",
            "certificate",
            "show",
            "T7a",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok);
        assert!(!out.contains("SecretDescA"));
    }

    // (b) overwrite human certificate 0 changing description (signature fails)
    {
        let guard = TempDirGuard::new("c7b");
        let root = &guard.path;
        setup_agent_and_contract(root, "T7b");
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_job_certificate(
            root,
            "T7b",
            0,
            &JobCertificateInput {
                work_items: vec![CertificateWorkItemInput {
                    description: "OriginalDescB".to_string(),
                    tools_used: vec![],
                    evidence: vec!["drafts/report.md".to_string()],
                }],
                open_items: vec![],
            },
            CertificateAuthor::Human {
                human_id: "Ashley",
                signing_key: &sk,
            },
            None,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T7b.s3a");
        let raw = read_document_record(&agent_path, &job_certificate_key(0))
            .unwrap()
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        v["work_items"][0]["description"] = json!("TamperedDescB");
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_certificate_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();

        let (ok, out, _) = run_cli(&[
            "agent",
            "certificate",
            "show",
            "T7b",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok);
        assert!(!out.contains("TamperedDescB"));

        // (b2) forged certificate signature (signed by Bob carrying Ashley's pubkey)
        let guard2 = TempDirGuard::new("c7b2");
        let root2 = &guard2.path;
        setup_agent_and_contract(root2, "T7b2");
        let sk_a = SigningKey::from_bytes(&ASHLEY_SEED);
        let sk_b = SigningKey::from_bytes(&BOB_SEED);
        add_job_certificate(
            root2,
            "T7b2",
            0,
            &JobCertificateInput {
                work_items: vec![CertificateWorkItemInput {
                    description: "SecretDescB2".to_string(),
                    tools_used: vec![],
                    evidence: vec!["drafts/report.md".to_string()],
                }],
                open_items: vec![],
            },
            CertificateAuthor::Human {
                human_id: "Ashley",
                signing_key: &sk_a,
            },
            None,
        )
        .unwrap();
        let agent_path2 = root2.join("agents").join("T7b2.s3a");
        let raw_s = read_document_record(&agent_path2, &certificate_signature_key(0))
            .unwrap()
            .unwrap();
        let mut sv: Value = serde_json::from_slice(&raw_s).unwrap();
        let msg = certificate_signature_message(
            "T7b2",
            sv["agent_id"].as_str().unwrap(),
            0,
            sv["certificate_sha256"].as_str().unwrap(),
            0,
            "Ashley",
            sv["public_key_hex"].as_str().unwrap(),
        );
        use ed25519_dalek::Signer;
        sv["signature_hex"] = json!(hex::encode(sk_b.sign(&msg).to_bytes()));
        write_document_record_kind(
            &agent_path2,
            DOC_KIND_JSON,
            &certificate_signature_key(0),
            &serde_json::to_vec(&sv).unwrap(),
        )
        .unwrap();
        let (ok2, out2, _) = run_cli(&[
            "agent",
            "certificate",
            "show",
            "T7b2",
            "--root",
            root2.to_str().unwrap(),
        ]);
        assert!(!ok2);
        assert!(!out2.contains("SecretDescB2"));
    }

    // (c) gap in certificate stream
    {
        let guard = TempDirGuard::new("c7c");
        let root = &guard.path;
        setup_agent_and_contract(root, "T7c");
        let c0 = add_job_certificate(
            root,
            "T7c",
            0,
            &JobCertificateInput {
                work_items: vec![CertificateWorkItemInput {
                    description: "SecretDescC".to_string(),
                    tools_used: vec![],
                    evidence: vec!["drafts/report.md".to_string()],
                }],
                open_items: vec![],
            },
            CertificateAuthor::SelfReport,
            None,
        )
        .unwrap();

        let agent_path = root.join("agents").join("T7c.s3a");
        let mut gap = serde_json::to_value(&c0).unwrap();
        gap["seq"] = json!(2);
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_certificate_key(2),
            &serde_json::to_vec(&gap).unwrap(),
        )
        .unwrap();

        let (ok, out, _) = run_cli(&[
            "agent",
            "certificate",
            "show",
            "T7c",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok);
        assert!(!out.contains("SecretDescC"));
    }
}

#[test]
fn case8_read_only_on_evidence_and_log() {
    let guard = TempDirGuard::new("c8");
    let root = &guard.path;
    setup_agent_and_contract(root, "ResearchAssistant");
    let log_path = create_real_audit_log(root, "ResearchAssistant");
    let ev_path = root.join("drafts").join("report.md");

    let ev_bytes_before = fs::read(&ev_path).unwrap();
    let ev_mtime_before = fs::metadata(&ev_path).unwrap().modified().unwrap();
    let log_bytes_before = fs::read(&log_path).unwrap();
    let log_mtime_before = fs::metadata(&log_path).unwrap().modified().unwrap();

    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_job_certificate(
        root,
        "ResearchAssistant",
        0,
        &JobCertificateInput {
            work_items: vec![CertificateWorkItemInput {
                description: "Work".to_string(),
                tools_used: vec![],
                evidence: vec!["drafts/report.md".to_string()],
            }],
            open_items: vec![],
        },
        CertificateAuthor::Human {
            human_id: "Ashley",
            signing_key: &sk,
        },
        Some("logs/audit.jsonl"),
    )
    .unwrap();
    let _ = load_job_certificates(root, "ResearchAssistant").unwrap();

    assert_eq!(fs::read(&ev_path).unwrap(), ev_bytes_before);
    assert_eq!(
        fs::metadata(&ev_path).unwrap().modified().unwrap(),
        ev_mtime_before
    );
    assert_eq!(fs::read(&log_path).unwrap(), log_bytes_before);
    assert_eq!(
        fs::metadata(&log_path).unwrap().modified().unwrap(),
        log_mtime_before
    );
}

#[test]
fn case9_sealed_fails_closed_reads_work() {
    let guard = TempDirGuard::new("c9");
    let root = &guard.path;
    setup_agent_and_contract(root, "SealedCert");
    add_job_certificate(
        root,
        "SealedCert",
        0,
        &JobCertificateInput {
            work_items: vec![CertificateWorkItemInput {
                description: "Sealed work".to_string(),
                tools_used: vec![],
                evidence: vec!["drafts/report.md".to_string()],
            }],
            open_items: vec![],
        },
        CertificateAuthor::SelfReport,
        None,
    )
    .unwrap();

    let agent_path = root.join("agents").join("SealedCert.s3a");
    let tmp = root.join("agents").join("SealedCert.sealed.tmp");
    seal_archive_v2(&agent_path, &tmp, &SealOptionsV2::default()).unwrap();
    fs::rename(&tmp, &agent_path).unwrap();
    let sha_sealed = file_sha256(&agent_path);

    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    assert!(add_job_certificate(
        root,
        "SealedCert",
        0,
        &JobCertificateInput {
            work_items: vec![CertificateWorkItemInput {
                description: "More work".to_string(),
                tools_used: vec![],
                evidence: vec!["drafts/report.md".to_string()],
            }],
            open_items: vec![],
        },
        CertificateAuthor::Human {
            human_id: "Ashley",
            signing_key: &sk,
        },
        None,
    )
    .is_err());
    assert_eq!(file_sha256(&agent_path), sha_sealed);

    let (ok_s, out_s, err_s) = run_cli(&[
        "agent",
        "certificate",
        "show",
        "SealedCert",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_s, "show on sealed failed: {}", err_s);
    assert!(out_s.contains("Sealed work"));
}

#[test]
fn case10_grants_nothing_and_wording() {
    let guard = TempDirGuard::new("c10");
    let root = &guard.path;
    let (ashley_key, _, _, _) = setup_agent_and_contract(root, "CleanCert");
    let agent_path = root.join("agents").join("CleanCert.s3a");

    let docs_before: BTreeMap<String, Vec<u8>> = list_all_documents(&agent_path)
        .unwrap()
        .into_iter()
        .map(|m| {
            let rec = read_document_record(&agent_path, &m.key).unwrap().unwrap();
            (m.key, rec)
        })
        .collect();

    let cert_f = write_json_file(
        root,
        "cert.json",
        &json!({
            "work_items": [{
                "description": "Drafted note",
                "tools_used": ["read_file"],
                "evidence": ["drafts/report.md"]
            }],
            "open_items": ["Pending review"]
        }),
    );

    let (ok_s0, out_s0, _) = run_cli(&[
        "agent",
        "certificate",
        "show",
        "CleanCert",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_s0);
    assert_no_forbidden_wording(&out_s0, "case10 empty show");

    let (ok_a, out_a, err_a) = run_cli(&[
        "agent",
        "certificate",
        "add",
        "CleanCert",
        "--contract",
        "0",
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--from",
        cert_f.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_a, "add failed: {}", err_a);
    assert_no_forbidden_wording(&out_a, "case10 add");

    let (ok_s1, out_s1, _) = run_cli(&[
        "agent",
        "certificate",
        "show",
        "CleanCert",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_s1);
    assert_no_forbidden_wording(&out_s1, "case10 show");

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
            &format!("{}000000.v1.json", JOB_CERTIFICATE_SIGNATURE_PREFIX),
            &format!("{}000000.v1.json", JOB_CERTIFICATE_PREFIX),
        ]
    );

    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    let allowed = ["job_certificate.rs", "lib.rs", "main.rs"];
    for p in rs_files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if allowed.contains(&fname) {
            continue;
        }
        let content = fs::read_to_string(&p).unwrap();
        for token in ["job_certificate", "certificate-signature"] {
            assert!(
                !content.contains(token),
                "forbidden token '{}' found in {}",
                token,
                p.display()
            );
        }
    }
}
