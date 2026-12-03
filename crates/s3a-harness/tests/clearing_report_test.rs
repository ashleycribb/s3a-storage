use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ed25519_dalek::SigningKey;
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{read_document_record, write_document_record_kind};
use s3a_harness::enforcement::{AuditLog, EnforcementGate};
use s3a_harness::permissions::SideEffects;
use s3a_harness::{
    add_job_certificate, clear_job, client_identity_path, human_registry_path, job_certificate_key,
    job_contract_key, revoke_human_key, CertificateAuthor, CertificateWorkItemInput,
    ClearingReport, Finding, JobCertificateInput,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const ASHLEY_SEED: [u8; 32] = [0x11; 32];

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("s3a_na06_{}_{}", prefix, unique));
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

fn setup_base(root: &Path, name: &str, contract_tools: &[&str]) -> (PathBuf, String) {
    let root_str = root.to_str().unwrap();
    assert!(
        run_cli(&[
            "agent",
            "init",
            name,
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    assert!(
        run_cli(&[
            "client",
            "set",
            "--name",
            "Client Alpha",
            "--project-number",
            "P-300",
            "--root",
            root_str,
        ])
        .0
    );

    let (ashley_key, ashley_pub, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    assert!(
        run_cli(&[
            "agent",
            "human",
            "add",
            "Ashley",
            "--pub",
            ashley_pub.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );

    let charter_f = write_json_file(
        root,
        "charter.json",
        &json!({
            "principal": "Ashley",
            "job_description": "Verify records",
            "prime_directive": "Report only verified records",
            "goals": ["Reconcile"],
            "skills": ["reading"],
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
            root_str,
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
            "job_id": "job-clear-01",
            "scope": "Review docs and draft report",
            "tools": contract_tools,
            "data_bounds": {"read_paths": ["docs"], "write_paths": ["drafts"], "egress_hosts": []},
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 1_700_000_000_000u64,
            "ends_at_ms": 1_700_010_000_000u64
        }),
    );
    assert!(
        run_cli(&[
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
        ])
        .0
    );

    fs::create_dir_all(root.join("drafts")).unwrap();
    fs::write(root.join("drafts").join("report.md"), "Draft output\n").unwrap();

    (ashley_key, ashley_pk)
}

fn write_consistent_audit(root: &Path, agent_id: &str) -> PathBuf {
    fs::create_dir_all(root.join("logs")).unwrap();
    let log_path = root.join("logs").join("audit.jsonl");
    let log = Arc::new(AuditLog::file(&log_path).unwrap());
    let gate = EnforcementGate::new();
    gate.set_audit_log(log);
    // 1_700_001_000 secs = 1_700_001_000_000 ms (inside 1_700_000_000_000..1_700_010_000_000)
    gate.check_with(
        agent_id,
        "read_file",
        Some(SideEffects::ReadOnly),
        &json!({"path": "docs/a.txt"}),
        1_700_001_000,
    )
    .unwrap();
    gate.check_with(
        agent_id,
        "openalex_query",
        Some(SideEffects::ReadOnly),
        &json!({"query": "s3a"}),
        1_700_002_000,
    )
    .unwrap();
    // One denied write entry for this agent (should be info-only, NOT counted as done)
    let _ = gate.check_with(
        agent_id,
        "write_draft",
        None,
        &json!({"path": "drafts/x.md"}),
        1_700_003_000,
    );
    // One entry for another agent (must be ignored by --audit-agent-id)
    gate.check_with(
        "other-agent-99",
        "unexpected_other_tool",
        Some(SideEffects::ReadOnly),
        &json!({"path": "docs/b.txt"}),
        1_700_004_000,
    )
    .unwrap();
    log_path
}

fn add_human_cert(
    root: &Path,
    name: &str,
    ashley_key: &Path,
    tools_used: &[&str],
    open_items: &[&str],
    audit_rel: Option<&str>,
) {
    let cert_f = write_json_file(
        root,
        "cert.json",
        &json!({
            "work_items": [{
                "description": "Reviewed docs and queried OpenAlex",
                "tools_used": tools_used,
                "evidence": ["drafts/report.md"]
            }],
            "open_items": open_items
        }),
    );
    let mut args = vec![
        "agent",
        "certificate",
        "add",
        name,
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
    ];
    if let Some(a) = audit_rel {
        args.push("--audit");
        args.push(a);
    }
    let (ok, _, err) = run_cli(&args);
    assert!(ok, "certificate add failed: {}", err);
}

#[test]
fn case1_consistent_job() {
    let guard = TempDirGuard::new("c1");
    let root = &guard.path;
    let (ashley_key, _) = setup_base(root, "ClearAgent", &["read_file", "openalex_query"]);
    write_consistent_audit(root, "mcp-agent-1");
    add_human_cert(
        root,
        "ClearAgent",
        &ashley_key,
        &["read_file", "openalex_query"],
        &[],
        Some("logs/audit.jsonl"),
    );

    let (ok_j, out_j, err_j) = run_cli(&[
        "agent",
        "clear",
        "ClearAgent",
        "--job",
        "job-clear-01",
        "--audit-agent-id",
        "mcp-agent-1",
        "--json",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_j, "agent clear --json failed: {}", err_j);
    let report: Value = serde_json::from_str(&out_j).unwrap();
    let kinds: Vec<&str> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["audit_denied_entries"]);
    assert_eq!(report["matched"]["tools_matched"], 2);
    assert_eq!(report["matched"]["evidence_unchanged"], 1);
    assert_eq!(report["matched"]["audit_entries_considered"], 3);

    let (ok_p, out_p, err_p) = run_cli(&[
        "agent",
        "clear",
        "ClearAgent",
        "--job",
        "job-clear-01",
        "--audit-agent-id",
        "mcp-agent-1",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_p, "agent clear plain failed: {}", err_p);
    assert!(out_p.contains("Findings:"));
    assert!(out_p
        .trim_end()
        .ends_with("This report compares records. It is not a decision; a human decides."));
}

#[test]
fn case2_each_finding_kind_fires_on_its_own() {
    let kind_list = |r: &ClearingReport| -> Vec<String> {
        r.findings
            .iter()
            .map(|f: &Finding| f.kind.clone())
            .collect()
    };

    // 1. evidence_missing
    {
        let g = TempDirGuard::new("c2_ev_miss");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        fs::remove_file(root.join("drafts").join("report.md")).unwrap();
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"evidence_missing".to_string()));
    }

    // 2. evidence_changed
    {
        let g = TempDirGuard::new("c2_ev_chg");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        fs::write(
            root.join("drafts").join("report.md"),
            "Draft output\nModified\n",
        )
        .unwrap();
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"evidence_changed".to_string()));
    }

    // 3. audit_action_outside_contract_tools
    {
        let g = TempDirGuard::new("c2_act_out");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file"]);
        write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(root, "A", &k, &["read_file"], &[], Some("logs/audit.jsonl"));
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"audit_action_outside_contract_tools".to_string()));
    }

    // 4. certificate_tool_without_audit_entry
    {
        let g = TempDirGuard::new("c2_cert_no_aud");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        fs::create_dir_all(root.join("logs")).unwrap();
        let log_path = root.join("logs").join("audit.jsonl");
        let log = Arc::new(AuditLog::file(&log_path).unwrap());
        let gate = EnforcementGate::new();
        gate.set_audit_log(log);
        gate.check_with(
            "mcp-agent-1",
            "read_file",
            Some(SideEffects::ReadOnly),
            &json!({"path": "docs/a.txt"}),
            1_700_001_000,
        )
        .unwrap();
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"certificate_tool_without_audit_entry".to_string()));
    }

    // 5. audit_action_not_in_certificate
    {
        let g = TempDirGuard::new("c2_aud_no_cert");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(root, "A", &k, &["read_file"], &[], Some("logs/audit.jsonl"));
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"audit_action_not_in_certificate".to_string()));
    }

    // 6. audit_outside_time_window
    {
        let g = TempDirGuard::new("c2_time");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file"]);
        fs::create_dir_all(root.join("logs")).unwrap();
        let log_path = root.join("logs").join("audit.jsonl");
        let log = Arc::new(AuditLog::file(&log_path).unwrap());
        let gate = EnforcementGate::new();
        gate.set_audit_log(log);
        gate.check_with(
            "mcp-agent-1",
            "read_file",
            Some(SideEffects::ReadOnly),
            &json!({"path": "docs/a.txt"}),
            1_700_050_000,
        )
        .unwrap();
        add_human_cert(root, "A", &k, &["read_file"], &[], Some("logs/audit.jsonl"));
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"audit_outside_time_window".to_string()));
    }

    // 7. audit_human_only_actions
    {
        let g = TempDirGuard::new("c2_human_only");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file"]);
        fs::create_dir_all(root.join("logs")).unwrap();
        let log_path = root.join("logs").join("audit.jsonl");
        let log = Arc::new(AuditLog::file(&log_path).unwrap());
        let gate = EnforcementGate::new();
        gate.set_audit_log(log);
        let _ = gate.check_with(
            "mcp-agent-1",
            "approve_publish",
            None,
            &json!({"target": "paper1"}),
            1_700_001_000,
        );
        add_human_cert(root, "A", &k, &["read_file"], &[], Some("logs/audit.jsonl"));
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"audit_human_only_actions".to_string()));
    }

    // 8. client_identity_changed, charter_changed, limits_changed
    {
        let g = TempDirGuard::new("c2_pins");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        assert!(
            run_cli(&[
                "client",
                "set",
                "--name",
                "Client Alpha",
                "--project-number",
                "P-301",
                "--root",
                root.to_str().unwrap()
            ])
            .0
        );
        let charter2 = write_json_file(
            root,
            "charter2.json",
            &json!({"principal": "Ashley", "job_description": "Updated", "prime_directive": "Report only verified records", "goals": ["Reconcile"], "skills": ["reading"], "tools": ["read_file", "openalex_query"]}),
        );
        assert!(
            run_cli(&[
                "agent",
                "charter",
                "set",
                "A",
                "--from",
                charter2.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .0
        );
        let limits2 = write_json_file(
            root,
            "limits2.json",
            &json!({"read_paths": ["docs"], "write_paths": ["drafts"], "egress_hosts": []}),
        );
        assert!(
            run_cli(&[
                "agent",
                "limits",
                "set",
                "A",
                "--from",
                limits2.to_str().unwrap(),
                "--human",
                "Ashley",
                "--key",
                k.to_str().unwrap(),
                "--root",
                root.to_str().unwrap()
            ])
            .0
        );
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        let kinds = kind_list(&r);
        assert!(kinds.contains(&"client_identity_changed".to_string()));
        assert!(kinds.contains(&"charter_changed".to_string()));
        assert!(kinds.contains(&"limits_changed".to_string()));
    }

    // 9. contract_signature_not_verified
    {
        let g = TempDirGuard::new("c2_revoked");
        let root = &g.path;
        let (k, pk) = setup_base(root, "A", &["read_file", "openalex_query"]);
        write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        revoke_human_key(root, "Ashley", &pk).unwrap();
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"contract_signature_not_verified".to_string()));
    }

    // 10. no_certificate & no_audit_log
    {
        let g = TempDirGuard::new("c2_nocert");
        let root = &g.path;
        setup_base(root, "A", &["read_file"]);
        let r = clear_job(root, "A", "job-clear-01", None, &[]).unwrap();
        let kinds = kind_list(&r);
        assert!(kinds.contains(&"no_certificate".to_string()));
        assert!(kinds.contains(&"no_audit_log".to_string()));
    }

    // 11. certificate_self_reported & open_items_reported
    {
        let g = TempDirGuard::new("c2_self");
        let root = &g.path;
        setup_base(root, "A", &["read_file"]);
        add_job_certificate(
            root,
            "A",
            0,
            &JobCertificateInput {
                work_items: vec![CertificateWorkItemInput {
                    description: "Self work".to_string(),
                    tools_used: vec!["read_file".to_string()],
                    evidence: vec!["drafts/report.md".to_string()],
                }],
                open_items: vec!["Needs human review".to_string()],
            },
            CertificateAuthor::SelfReport,
            None,
        )
        .unwrap();
        let r = clear_job(root, "A", "job-clear-01", None, &[]).unwrap();
        let kinds = kind_list(&r);
        assert!(kinds.contains(&"certificate_self_reported".to_string()));
        assert!(kinds.contains(&"open_items_reported".to_string()));
    }

    // 12. audit_log_changed_since_certificate
    {
        let g = TempDirGuard::new("c2_log_chg");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        let log_path = write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        // Append another valid entry via AuditLog::file
        let log2 = Arc::new(AuditLog::file(&log_path).unwrap());
        let gate2 = EnforcementGate::new();
        gate2.set_audit_log(log2);
        gate2
            .check_with(
                "mcp-agent-1",
                "read_file",
                Some(SideEffects::ReadOnly),
                &json!({"path": "docs/c.txt"}),
                1_700_004_000,
            )
            .unwrap();
        let r = clear_job(
            root,
            "A",
            "job-clear-01",
            None,
            &["mcp-agent-1".to_string()],
        )
        .unwrap();
        assert!(kind_list(&r).contains(&"audit_log_changed_since_certificate".to_string()));
    }
}

#[test]
fn case3_fail_closed_on_bad_records() {
    // Tampered contract
    {
        let g = TempDirGuard::new("c3_contract");
        let root = &g.path;
        setup_base(root, "A", &["read_file"]);
        let agent_path = root.join("agents").join("A.s3a");
        let raw = read_document_record(&agent_path, &job_contract_key(0))
            .unwrap()
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        v["scope"] = json!("Tampered");
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_contract_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();
        let (ok, out, _) = run_cli(&[
            "agent",
            "clear",
            "A",
            "--job",
            "job-clear-01",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok);
        assert!(!out.contains("Findings:"));
    }

    // Tampered certificate
    {
        let g = TempDirGuard::new("c3_cert");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file"]);
        add_human_cert(root, "A", &k, &["read_file"], &[], None);
        let agent_path = root.join("agents").join("A.s3a");
        let raw = read_document_record(&agent_path, &job_certificate_key(0))
            .unwrap()
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        v["work_items"][0]["description"] = json!("Tampered");
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &job_certificate_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();
        let (ok, out, _) = run_cli(&[
            "agent",
            "clear",
            "A",
            "--job",
            "job-clear-01",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok);
        assert!(!out.contains("Findings:"));
    }

    // Broken audit chain
    {
        let g = TempDirGuard::new("c3_audit");
        let root = &g.path;
        let (k, _) = setup_base(root, "A", &["read_file", "openalex_query"]);
        let log_path = write_consistent_audit(root, "mcp-agent-1");
        add_human_cert(
            root,
            "A",
            &k,
            &["read_file", "openalex_query"],
            &[],
            Some("logs/audit.jsonl"),
        );
        let orig = fs::read_to_string(&log_path).unwrap();
        fs::write(&log_path, orig.replace("docs/a.txt", "docs/tampered.txt")).unwrap();
        let (ok, out, _) = run_cli(&[
            "agent",
            "clear",
            "A",
            "--job",
            "job-clear-01",
            "--audit-agent-id",
            "mcp-agent-1",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok);
        assert!(!out.contains("Findings:"));
    }
}

#[test]
fn case4_read_only() {
    let g = TempDirGuard::new("c4");
    let root = &g.path;
    let (k, _) = setup_base(root, "ReadOnlyAgent", &["read_file", "openalex_query"]);
    let log_path = write_consistent_audit(root, "mcp-agent-1");
    add_human_cert(
        root,
        "ReadOnlyAgent",
        &k,
        &["read_file", "openalex_query"],
        &[],
        Some("logs/audit.jsonl"),
    );

    let paths = vec![
        root.join("agents").join("ReadOnlyAgent.s3a"),
        human_registry_path(root),
        client_identity_path(root),
        root.join("drafts").join("report.md"),
        log_path,
    ];
    let before: Vec<(String, std::time::SystemTime)> = paths
        .iter()
        .map(|p| (file_sha256(p), fs::metadata(p).unwrap().modified().unwrap()))
        .collect();

    assert!(
        run_cli(&[
            "agent",
            "clear",
            "ReadOnlyAgent",
            "--job",
            "job-clear-01",
            "--audit-agent-id",
            "mcp-agent-1",
            "--root",
            root.to_str().unwrap()
        ])
        .0
    );
    assert!(
        run_cli(&[
            "agent",
            "clear",
            "ReadOnlyAgent",
            "--job",
            "job-clear-01",
            "--audit-agent-id",
            "mcp-agent-1",
            "--json",
            "--root",
            root.to_str().unwrap()
        ])
        .0
    );

    for (p, (sha, mtime)) in paths.iter().zip(before.iter()) {
        assert_eq!(&file_sha256(p), sha, "file modified: {}", p.display());
        assert_eq!(
            &fs::metadata(p).unwrap().modified().unwrap(),
            mtime,
            "mtime modified: {}",
            p.display()
        );
    }

    let clearing_src = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("clearing.rs"),
    )
    .unwrap();
    for forbidden in [
        "write_document_record",
        "ensure_agent_file_writable",
        "File::create",
        "OpenOptions",
        "fs::write",
        "remove_file",
        "rename",
        "TcpStream",
        "reqwest",
        "ureq",
        "Command::new",
    ] {
        assert!(
            !clearing_src.contains(forbidden),
            "forbidden '{}' in clearing.rs",
            forbidden
        );
    }
}

#[test]
fn case5_no_verdict_no_money() {
    let g = TempDirGuard::new("c5");
    let root = &g.path;
    let (k, _) = setup_base(root, "CleanClear", &["read_file", "openalex_query"]);
    write_consistent_audit(root, "mcp-agent-1");
    add_human_cert(
        root,
        "CleanClear",
        &k,
        &["read_file", "openalex_query"],
        &[],
        Some("logs/audit.jsonl"),
    );

    let (ok_p, out_p, _) = run_cli(&[
        "agent",
        "clear",
        "CleanClear",
        "--job",
        "job-clear-01",
        "--audit-agent-id",
        "mcp-agent-1",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_p);
    let (ok_j, out_j, _) = run_cli(&[
        "agent",
        "clear",
        "CleanClear",
        "--job",
        "job-clear-01",
        "--audit-agent-id",
        "mcp-agent-1",
        "--json",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_j);

    let forbidden = [
        "pass", "clear", "cleared", "settled", "ok", "approved", "accepted", "complete", "score",
        "overall", "total", "price", "payment", "invoice", "balance", "currency", "payout",
        "amount",
    ];
    for text in [&out_p, &out_j] {
        let lower = text.to_ascii_lowercase();
        for w in forbidden {
            assert!(
                !lower
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|tok| tok == w),
                "forbidden word '{}' in output:\n{}",
                w,
                text
            );
        }
    }
}

#[test]
fn case6_deterministic() {
    let g = TempDirGuard::new("c6");
    let root = &g.path;
    let (k, _) = setup_base(root, "DetAgent", &["read_file"]);
    write_consistent_audit(root, "mcp-agent-1");
    add_human_cert(
        root,
        "DetAgent",
        &k,
        &["read_file"],
        &["Open 1"],
        Some("logs/audit.jsonl"),
    );
    fs::remove_file(root.join("drafts").join("report.md")).unwrap();

    let (ok1, out1, _) = run_cli(&[
        "agent",
        "clear",
        "DetAgent",
        "--job",
        "job-clear-01",
        "--audit-agent-id",
        "mcp-agent-1",
        "--json",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok1);
    for _ in 0..5 {
        let (ok2, out2, _) = run_cli(&[
            "agent",
            "clear",
            "DetAgent",
            "--job",
            "job-clear-01",
            "--audit-agent-id",
            "mcp-agent-1",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(ok2);
        assert_eq!(out1, out2);
    }
}

#[test]
fn case7_never_guesses_agent_ids() {
    let g = TempDirGuard::new("c7");
    let root = &g.path;
    let (k, _) = setup_base(root, "NoGuess", &["read_file", "openalex_query"]);
    write_consistent_audit(root, "mcp-agent-1");
    add_human_cert(
        root,
        "NoGuess",
        &k,
        &["read_file", "openalex_query"],
        &[],
        Some("logs/audit.jsonl"),
    );

    let (ok, out, err) = run_cli(&[
        "agent",
        "clear",
        "NoGuess",
        "--job",
        "job-clear-01",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok);
    assert!(!out.contains("Findings:"));
    let combined = format!("{}\n{}", out, err);
    assert!(
        combined.contains("--audit-agent-id"),
        "expected --audit-agent-id prompt, got: {}",
        combined
    );
}

#[test]
fn case8_separate_from_agent() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    let allowed = ["clearing.rs", "lib.rs", "main.rs"];
    for p in rs_files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if allowed.contains(&fname) {
            continue;
        }
        let content = fs::read_to_string(&p).unwrap();
        for token in ["clear_job", "ClearingReport"] {
            assert!(
                !content.contains(token),
                "forbidden token '{}' found in {}",
                token,
                p.display()
            );
        }
    }
}
