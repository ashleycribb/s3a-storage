use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::SigningKey;
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::verify_sealed_archive;
use s3a_harness::named_agent::{agent_file_path, list_named_agent_files, NamedAgentSummary};
use s3a_harness::{
    add_human_key, known_profile_ids, load_human_keys, memory_amendment_key, revoke_human_key,
    set_client_identity, ClientIdentityInput, AGENT_ASSESSMENT_PREFIX,
    AGENT_ASSESSMENT_SIGNATURE_PREFIX, AGENT_CHARTER_KEY, AGENT_LIMITS_PREFIX,
    AGENT_MANIFEST_PREFIX, AGENT_MEMORY_LONG_PREFIX, AGENT_MEMORY_SHORT_PREFIX,
    AGENT_RUBRIC_PREFIX, JOB_CERTIFICATE_PREFIX, JOB_CERTIFICATE_SIGNATURE_PREFIX,
    JOB_CONTRACT_PREFIX, JOB_CONTRACT_SIGNATURE_PREFIX, MEMORY_AMENDMENT_PREFIX,
};
use serde_json::{json, Value};

const REX_SEED: [u8; 32] = [0x41; 32];
const SESSION_A: &str = "22222222-2222-4222-8222-222222222222";
const SESSION_B: &str = "33333333-3333-4333-8333-333333333333";

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("s3a_na09_{}_{}", prefix, unique));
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

fn charter_json() -> Value {
    json!({
        "principal": "Rex",
        "job_description": "Summarizes notes into verified records.",
        "prime_directive": "Never present a claim as verified unless a human approved it.",
        "goals": ["Summarize notes", "Verify fields against the source"],
        "skills": ["summarizing", "checking"],
        "tools": ["read_file", "openalex_query", "crossref_query"]
    })
}

fn rubric_json() -> Value {
    json!({
        "title": "Source rubric",
        "criteria": [
            { "id": "source_accuracy", "description": "Cites verified primary sources", "min": 0, "max": 4 },
            { "id": "asked_human", "description": "Escalates judgment calls to human", "min": 0, "max": 1 }
        ]
    })
}

fn assessment_json() -> Value {
    json!({
        "rubric_seq": 0,
        "scores": [
            { "criterion": "source_accuracy", "score": 3, "note": "Two sources checked" },
            { "criterion": "asked_human", "score": 1 }
        ],
        "summary": "Solid primary check"
    })
}

fn limits_json() -> Value {
    json!({
        "read_paths": ["docs"],
        "write_paths": ["drafts"],
        "egress_hosts": ["api.example.org"]
    })
}

fn contract_json() -> Value {
    json!({
        "job_id": "job-01",
        "scope": "Write summary draft",
        "tools": ["read_file"],
        "data_bounds": {"read_paths": ["docs"], "write_paths": ["drafts"], "egress_hosts": []},
        "involves_live_changes": false,
        "involves_customer_contact": false,
        "involves_personal_data": false,
        "starts_at_ms": 1000,
        "ends_at_ms": 2000
    })
}

fn cert_json() -> Value {
    json!({
        "work_items": [{
            "description": "Drafted summary note",
            "tools_used": ["read_file"],
            "evidence": ["drafts/report.md"]
        }],
        "open_items": ["Needs review"]
    })
}

/// Shared root setup: registers human Rex and a client identity. Returns the
/// Rex key path, pub path, and public key hex.
fn setup_root(root: &Path) -> (PathBuf, PathBuf, String) {
    let (rex_key, rex_pub, rex_pk) = write_keypair_files(root, "rex", &REX_SEED);
    add_human_key(root, "Rex", &rex_pk).unwrap();
    set_client_identity(
        root,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: None,
        },
    )
    .unwrap();
    (rex_key, rex_pub, rex_pk)
}

fn init_agent(root: &Path, name: &str, profile: &str) {
    let (ok, _, err) = run_cli(&[
        "agent",
        "init",
        name,
        "--profile",
        profile,
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "agent init {} failed: {}", name, err);
}

fn set_charter(root: &Path, name: &str, with_manual: bool) {
    let root_str = root.to_str().unwrap();
    let charter_f = write_json_file(root, &format!("charter-{}.json", name), &charter_json());
    let mut args: Vec<&str> = vec![
        "agent",
        "charter",
        "set",
        name,
        "--from",
        charter_f.to_str().unwrap(),
        "--root",
        root_str,
    ];
    let manual_path;
    if with_manual {
        manual_path = root.join(format!("manual-{}.md", name));
        fs::write(&manual_path, "# Job manual\nFollow the charter.\n").unwrap();
        args.push("--manual");
        args.push(manual_path.to_str().unwrap());
    }
    let (ok, _, err) = run_cli(&args);
    assert!(ok, "charter set {} failed: {}", name, err);
}

/// Builds the fully populated agent from the prompt: charter + manual,
/// 4 long memories with one forgotten, 2 short sessions (2 + 1 entries),
/// 1 rubric, self + human assessments with the human one signed, limits,
/// signed contract, human certificate, manifest.
fn build_populated(root: &Path, name: &str, rex_key: &Path) {
    let root_str = root.to_str().unwrap();
    init_agent(root, name, "scholar");
    set_charter(root, name, true);

    for idx in 0..4 {
        let (ok, _, err) = run_cli(&[
            "agent",
            "memory",
            "add",
            name,
            "--long",
            "--text",
            &format!("Long note number {}", idx),
            "--root",
            root_str,
        ]);
        assert!(ok, "memory add long {} failed: {}", idx, err);
    }
    for (sess, count) in [(SESSION_A, 2), (SESSION_B, 1)] {
        for idx in 0..count {
            let (ok, _, err) = run_cli(&[
                "agent",
                "memory",
                "add",
                name,
                "--short",
                "--session",
                sess,
                "--text",
                &format!("Short note {} in {}", idx, sess),
                "--root",
                root_str,
            ]);
            assert!(ok, "memory add short {} failed: {}", sess, err);
        }
    }
    let (ok, _, err) = run_cli(&[
        "agent",
        "memory",
        "forget",
        name,
        "--target",
        "long:1",
        "--reason",
        "stale",
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "memory forget failed: {}", err);

    let rubric_f = write_json_file(root, &format!("rubric-{}.json", name), &rubric_json());
    let (ok, _, err) = run_cli(&[
        "agent",
        "rubric",
        "add",
        name,
        "--from",
        rubric_f.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "rubric add failed: {}", err);

    let assess_self_f = write_json_file(
        root,
        &format!("assess-self-{}.json", name),
        &assessment_json(),
    );
    let (ok, _, err) = run_cli(&[
        "agent",
        "assess",
        "add",
        name,
        "--self",
        "--session",
        SESSION_A,
        "--from",
        assess_self_f.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "self assess add failed: {}", err);
    let assess_human_f = write_json_file(
        root,
        &format!("assess-human-{}.json", name),
        &assessment_json(),
    );
    let (ok, _, err) = run_cli(&[
        "agent",
        "assess",
        "add",
        name,
        "--human",
        "Rex",
        "--session",
        SESSION_A,
        "--from",
        assess_human_f.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "human assess add failed: {}", err);
    let (ok, _, err) = run_cli(&[
        "agent",
        "assess",
        "sign",
        name,
        "--seq",
        "1",
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "assess sign failed: {}", err);

    let limits_f = write_json_file(root, &format!("limits-{}.json", name), &limits_json());
    let (ok, _, err) = run_cli(&[
        "agent",
        "limits",
        "set",
        name,
        "--from",
        limits_f.to_str().unwrap(),
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "limits set failed: {}", err);

    let contract_f = write_json_file(root, &format!("contract-{}.json", name), &contract_json());
    let (ok, _, err) = run_cli(&[
        "agent",
        "contract",
        "add",
        name,
        "--from",
        contract_f.to_str().unwrap(),
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "contract add failed: {}", err);

    fs::create_dir_all(root.join("drafts")).unwrap();
    fs::write(
        root.join("drafts").join("report.md"),
        "# Summary\nFindings.\n",
    )
    .unwrap();
    let cert_f = write_json_file(root, &format!("cert-{}.json", name), &cert_json());
    let (ok, _, err) = run_cli(&[
        "agent",
        "certificate",
        "add",
        name,
        "--contract",
        "0",
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--from",
        cert_f.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "certificate add failed: {}", err);

    let (ok, _, err) = run_cli(&[
        "agent",
        "manifest",
        "set",
        name,
        "--profile",
        "scholar",
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "manifest set failed: {}", err);
}

/// Builds the tampered agent: init + charter + 2 long memories + 1 forget,
/// then flips one byte inside the forget amendment's reason so its signature
/// no longer verifies.
fn build_tampered(root: &Path, name: &str, rex_key: &Path) {
    let root_str = root.to_str().unwrap();
    init_agent(root, name, "scholar");
    set_charter(root, name, false);
    for idx in 0..2 {
        let (ok, _, err) = run_cli(&[
            "agent",
            "memory",
            "add",
            name,
            "--long",
            "--text",
            &format!("Tampered agent note {}", idx),
            "--root",
            root_str,
        ]);
        assert!(ok, "memory add failed: {}", err);
    }
    let (ok, _, err) = run_cli(&[
        "agent",
        "memory",
        "forget",
        name,
        "--target",
        "long:0",
        "--reason",
        "stale",
        "--human",
        "Rex",
        "--key",
        rex_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "memory forget failed: {}", err);

    let agent_path = agent_file_path(root, name).unwrap();
    let key = memory_amendment_key(0);
    let mut raw = read_document_record(&agent_path, &key)
        .unwrap()
        .expect("amendment 0 missing");
    let pos = raw
        .windows(5)
        .position(|w| w == b"stale")
        .expect("reason 'stale' not found in amendment bytes");
    raw[pos] = b't';
    write_document_record_kind(&agent_path, DOC_KIND_JSON, &key, &raw).unwrap();
}

fn non_scholar_profile() -> String {
    known_profile_ids()
        .iter()
        .copied()
        .find(|id| s3a_harness::profile_for(*id).tool_name_map().is_empty())
        .expect("expected a non-scholar profile id")
        .as_str()
        .to_string()
}

fn doc_map(path: &Path) -> BTreeMap<String, Vec<u8>> {
    list_all_documents(path)
        .unwrap()
        .into_iter()
        .map(|m| {
            let rec = read_document_record(path, &m.key).unwrap().unwrap();
            (m.key, rec)
        })
        .collect()
}

fn parse_seq_filename(rest: &str) -> Option<usize> {
    rest.strip_suffix(".v1.json")?.parse().ok()
}

/// Computes the expected summary for an agent by reading its documents
/// directly (never by calling the summary code).
fn expected_summary(root: &Path, name: &str) -> Value {
    let agent_path = agent_file_path(root, name).unwrap();
    let docs = doc_map(&agent_path);
    let sealed = verify_sealed_archive(&agent_path, None)
        .map(|r| r.is_sealed)
        .unwrap_or(false);

    let (charter_present, tools_count, has_manual) = match docs.get(AGENT_CHARTER_KEY) {
        Some(raw) => {
            let v: Value = serde_json::from_slice(raw).unwrap();
            (
                true,
                v["tools"].as_array().map(|a| a.len()).unwrap_or(0),
                !v["job_manual"].is_null(),
            )
        }
        None => (false, 0, false),
    };

    // Memory: raw docs, then apply forget/correct/summarize amendments.
    let mut long_seqs: BTreeSet<usize> = BTreeSet::new();
    let mut short_by_session: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for key in docs.keys() {
        if let Some(rest) = key.strip_prefix(AGENT_MEMORY_LONG_PREFIX) {
            if let Some(seq) = parse_seq_filename(rest) {
                long_seqs.insert(seq);
            }
        } else if let Some(rest) = key.strip_prefix(AGENT_MEMORY_SHORT_PREFIX) {
            if let Some((sess, seq_part)) = rest.split_once('/') {
                if let Some(seq) = parse_seq_filename(seq_part) {
                    short_by_session
                        .entry(sess.to_string())
                        .or_default()
                        .insert(seq);
                }
            }
        }
    }
    let mut amend_forget = 0usize;
    let mut amend_correct = 0usize;
    let mut amend_summarize = 0usize;
    let mut forgotten_long: BTreeSet<usize> = BTreeSet::new();
    let mut forgotten_short: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (key, raw) in &docs {
        if let Some(rest) = key.strip_prefix(MEMORY_AMENDMENT_PREFIX) {
            if parse_seq_filename(rest).is_none() {
                continue;
            }
            let v: Value = serde_json::from_slice(raw).unwrap();
            match v["action"].as_str().unwrap_or("") {
                "forget" => {
                    amend_forget += 1;
                    for t in v["targets"].as_array().cloned().unwrap_or_default() {
                        if t["scope"].as_str() == Some("long_term") {
                            if let Some(seq) = t["seq"].as_u64() {
                                forgotten_long.insert(seq as usize);
                            }
                        } else if t["scope"].as_str() == Some("short_term") {
                            if let (Some(sess), Some(seq)) =
                                (t["session_id"].as_str(), t["seq"].as_u64())
                            {
                                forgotten_short
                                    .entry(sess.to_string())
                                    .or_default()
                                    .insert(seq as usize);
                            }
                        }
                    }
                }
                "correct" => amend_correct += 1,
                "summarize" => amend_summarize += 1,
                _ => {}
            }
        }
    }
    let long_term_entries = long_seqs.difference(&forgotten_long).count();
    let short_term_sessions = short_by_session.len();
    let short_term_entries: usize = short_by_session
        .iter()
        .map(|(sess, seqs)| {
            let forgotten = forgotten_short.get(sess);
            seqs.iter()
                .filter(|s| !forgotten.map(|f| f.contains(s)).unwrap_or(false))
                .count()
        })
        .sum();

    let rubric_versions = docs
        .keys()
        .filter(|k| k.starts_with(AGENT_RUBRIC_PREFIX))
        .count();

    // Assessments and their signatures, with status from the registry.
    let registry = load_human_keys(root).unwrap();
    let sig_status = |human_id: &str, pubkey: &str, reg_seq: u64| -> &'static str {
        match registry.keys.iter().find(|k| {
            k.human_id == human_id && k.public_key_hex == pubkey && k.add_seq as u64 == reg_seq
        }) {
            Some(k) if k.status == "active" => "verified",
            Some(_) => "key_revoked",
            None => "key_not_registered",
        }
    };
    let mut self_count = 0usize;
    let mut human_count = 0usize;
    let mut human_seqs: Vec<u64> = Vec::new();
    for (key, raw) in &docs {
        if key.starts_with(AGENT_ASSESSMENT_PREFIX)
            && parse_seq_filename(&key[AGENT_ASSESSMENT_PREFIX.len()..]).is_some()
        {
            let v: Value = serde_json::from_slice(raw).unwrap();
            match v["assessor_kind"].as_str().unwrap_or("") {
                "self" => self_count += 1,
                "human" => {
                    human_count += 1;
                    human_seqs.push(v["seq"].as_u64().unwrap());
                }
                _ => {}
            }
        }
    }
    let mut human_signed_verified = 0usize;
    let mut human_signed_key_revoked = 0usize;
    let mut human_signed_key_not_registered = 0usize;
    let mut signed_assessment_seqs: BTreeSet<u64> = BTreeSet::new();
    for (key, raw) in &docs {
        if key.starts_with(AGENT_ASSESSMENT_SIGNATURE_PREFIX) {
            let v: Value = serde_json::from_slice(raw).unwrap();
            let aseq = v["assessment_seq"].as_u64().unwrap();
            signed_assessment_seqs.insert(aseq);
            let st = sig_status(
                v["human_id"].as_str().unwrap(),
                v["public_key_hex"].as_str().unwrap(),
                v["registry_key_seq"].as_u64().unwrap(),
            );
            match st {
                "verified" => human_signed_verified += 1,
                "key_revoked" => human_signed_key_revoked += 1,
                _ => human_signed_key_not_registered += 1,
            }
        }
    }
    let human_unsigned = human_seqs
        .iter()
        .filter(|s| !signed_assessment_seqs.contains(s))
        .count();

    // Limits: current is the highest seq.
    let mut limit_seqs: Vec<usize> = docs
        .keys()
        .filter_map(|k| {
            k.strip_prefix(AGENT_LIMITS_PREFIX)
                .and_then(parse_seq_filename)
        })
        .collect();
    limit_seqs.sort_unstable();
    let (limits_present, limits_seq) = match limit_seqs.last() {
        Some(seq) => (true, json!(*seq)),
        None => (false, Value::Null),
    };

    // Contracts and their signatures.
    let contract_count = docs
        .keys()
        .filter(|k| {
            k.starts_with(JOB_CONTRACT_PREFIX)
                && parse_seq_filename(&k[JOB_CONTRACT_PREFIX.len()..]).is_some()
        })
        .count();
    let mut contract_seqs: BTreeSet<u64> = BTreeSet::new();
    for key in docs.keys() {
        if let Some(rest) = key.strip_prefix(JOB_CONTRACT_PREFIX) {
            if let Some(seq) = parse_seq_filename(rest) {
                contract_seqs.insert(seq as u64);
            }
        }
    }
    let mut principal_verified = 0usize;
    let mut principal_not_verified = 0usize;
    let mut contract_unsigned = 0usize;
    let mut signed_contract_seqs: BTreeSet<u64> = BTreeSet::new();
    for (key, raw) in &docs {
        if key.starts_with(JOB_CONTRACT_SIGNATURE_PREFIX) {
            let v: Value = serde_json::from_slice(raw).unwrap();
            let cseq = v["contract_seq"].as_u64().unwrap();
            signed_contract_seqs.insert(cseq);
            let st = sig_status(
                v["human_id"].as_str().unwrap(),
                v["public_key_hex"].as_str().unwrap(),
                v["registry_key_seq"].as_u64().unwrap(),
            );
            match st {
                "verified" => principal_verified += 1,
                _ => principal_not_verified += 1,
            }
        }
    }
    for seq in &contract_seqs {
        if !signed_contract_seqs.contains(seq) {
            contract_unsigned += 1;
        }
    }

    // Certificates and their signatures.
    let mut cert_count = 0usize;
    let mut cert_self = 0usize;
    let mut cert_human_seqs: Vec<u64> = Vec::new();
    for (key, raw) in &docs {
        if key.starts_with(JOB_CERTIFICATE_PREFIX)
            && parse_seq_filename(&key[JOB_CERTIFICATE_PREFIX.len()..]).is_some()
        {
            cert_count += 1;
            let v: Value = serde_json::from_slice(raw).unwrap();
            if v["author_kind"].as_str() == Some("self") {
                cert_self += 1;
            } else {
                cert_human_seqs.push(v["seq"].as_u64().unwrap());
            }
        }
    }
    let mut cert_human_verified = 0usize;
    let mut cert_human_not_verified = 0usize;
    let mut signed_cert_seqs: BTreeSet<u64> = BTreeSet::new();
    for (key, raw) in &docs {
        if key.starts_with(JOB_CERTIFICATE_SIGNATURE_PREFIX) {
            let v: Value = serde_json::from_slice(raw).unwrap();
            let cseq = v["certificate_seq"].as_u64().unwrap();
            signed_cert_seqs.insert(cseq);
            let st = sig_status(
                v["human_id"].as_str().unwrap(),
                v["public_key_hex"].as_str().unwrap(),
                v["registry_key_seq"].as_u64().unwrap(),
            );
            if st == "verified" {
                cert_human_verified += 1;
            } else {
                cert_human_not_verified += 1;
            }
        }
    }
    for seq in &cert_human_seqs {
        if !signed_cert_seqs.contains(seq) {
            cert_human_not_verified += 1;
        }
    }

    // Manifest: current is the highest seq.
    let mut manifest_profile: Option<String> = None;
    let mut manifest_seqs: Vec<usize> = docs
        .keys()
        .filter_map(|k| {
            k.strip_prefix(AGENT_MANIFEST_PREFIX)
                .and_then(parse_seq_filename)
        })
        .collect();
    manifest_seqs.sort_unstable();
    if let Some(seq) = manifest_seqs.last() {
        let key = format!("{}{:06}.v1.json", AGENT_MANIFEST_PREFIX, seq);
        let v: Value = serde_json::from_slice(&docs[&key]).unwrap();
        manifest_profile = v["profile_id"].as_str().map(|s| s.to_string());
    }

    json!({
        "name": name,
        "sealed": sealed,
        "charter": {"present": charter_present, "tools_count": tools_count, "has_job_manual": has_manual},
        "memory": {
            "long_term_entries": long_term_entries,
            "short_term_sessions": short_term_sessions,
            "short_term_entries": short_term_entries,
            "amendments": {"forget": amend_forget, "correct": amend_correct, "summarize": amend_summarize}
        },
        "rubric_versions": rubric_versions,
        "assessments": {
            "self_count": self_count,
            "human_count": human_count,
            "human_signed_verified": human_signed_verified,
            "human_signed_key_revoked": human_signed_key_revoked,
            "human_signed_key_not_registered": human_signed_key_not_registered,
            "human_unsigned": human_unsigned
        },
        "limits": {"present": limits_present, "current_seq": limits_seq},
        "contracts": {
            "count": contract_count,
            "principal_verified": principal_verified,
            "principal_not_verified": principal_not_verified,
            "unsigned": contract_unsigned
        },
        "certificates": {
            "count": cert_count,
            "self_reported": cert_self,
            "human_verified": cert_human_verified,
            "human_not_verified": cert_human_not_verified
        },
        "manifest": {"present": manifest_profile.is_some(), "profile_id": manifest_profile}
    })
}

fn expected_first_line(s: &NamedAgentSummary) -> String {
    let mut labels = Vec::new();
    if s.active {
        labels.push("active");
    }
    if s.disabled {
        labels.push("disabled");
    }
    if s.requires_human_gate {
        labels.push("requires-human-gate");
    }
    format!(
        "{}\tagent_id=0x{:016X}\tflags=[{}]\tversion={}",
        s.name,
        s.agent_id,
        labels.join(","),
        s.version
    )
}

fn list_json(root: &Path) -> Value {
    let (_ok, out, _err) = run_cli(&["agent", "list", "--json", "--root", root.to_str().unwrap()]);
    serde_json::from_str(&out).unwrap()
}

fn base_by_name(root: &Path) -> HashMap<String, NamedAgentSummary> {
    list_named_agent_files(root)
        .unwrap()
        .into_iter()
        .map(|s| (s.name.clone(), s))
        .collect()
}

/// Shared three-agent root: SumPop (fully populated), SumBare (bare,
/// non-scholar), SumBad (amendment stream tampered).
fn build_three_agent_root() -> (TempDirGuard, PathBuf, PathBuf) {
    let guard = TempDirGuard::new("three");
    let root = guard.path.clone();
    let (rex_key, _rex_pub, _) = setup_root(&root);
    build_populated(&root, "SumPop", &rex_key);
    let bare_profile = non_scholar_profile();
    init_agent(&root, "SumBare", &bare_profile);
    build_tampered(&root, "SumBad", &rex_key);
    (guard, root, rex_key)
}

fn expected_pop_line() -> &'static str {
    "  sealed=no charter=yes(3 tools) manual=yes memory=long:3 short:2/3 amend:1/0/0 rubrics=1 assess=self:1 human:1(signed-verified:1) limits=v0 contracts=1(verified:1) certs=1(human-verified:1) manifest=scholar"
}

fn expected_bare_line() -> &'static str {
    "  sealed=no charter=no manual=no memory=long:0 short:0/0 amend:0/0/0 rubrics=0 assess=self:0 human:0 limits=none contracts=0 certs=0 manifest=none"
}

#[test]
fn case1_counts_match_the_file() {
    let (_guard, root, _) = build_three_agent_root();
    let root_str = root.to_str().unwrap();

    let (ok, out, err) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(
        !ok,
        "agent list must exit 1 with the tampered file present: {}",
        err
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 6, "expected 2 lines per agent, got:\n{}", out);
    let by_name: HashMap<String, (String, String)> = lines
        .chunks(2)
        .map(|c| {
            let name = c[0].split('\t').next().unwrap().to_string();
            (name, (c[0].to_string(), c[1].to_string()))
        })
        .collect();

    let (pop_first, pop_line) = by_name.get("SumPop").expect("SumPop missing");
    assert_eq!(pop_line, expected_pop_line(), "SumPop summary line");
    let base = base_by_name(&root);
    assert_eq!(pop_first, &expected_first_line(&base["SumPop"]));

    let (bare_first, bare_line) = by_name.get("SumBare").expect("SumBare missing");
    assert_eq!(bare_line, expected_bare_line(), "SumBare summary line");
    assert_eq!(bare_first, &expected_first_line(&base["SumBare"]));

    // Every summary field equals the documents-direct computation.
    let elements = list_json(&root);
    let arr = elements.as_array().expect("list --json is an array");
    assert_eq!(arr.len(), 3, "expected 3 agents in --json");
    for el in arr {
        let name = el["name"].as_str().unwrap();
        if name == "SumBad" {
            continue;
        }
        let expected = expected_summary(&root, name);
        assert_eq!(el["summary"], expected, "summary mismatch for {}", name);
    }
}

#[test]
fn case2_first_line_unchanged() {
    let (_guard, root, _) = build_three_agent_root();
    let root_str = root.to_str().unwrap();

    let (ok, out, err) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(
        !ok,
        "agent list must exit 1 with the tampered file present: {}",
        err
    );
    let base = base_by_name(&root);
    // First lines are today's lines; second lines are the summaries.
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 6, "got:\n{}", out);
    for chunk in lines.chunks(2) {
        let name = chunk[0].split('\t').next().unwrap();
        assert_eq!(
            chunk[0],
            expected_first_line(&base[name]),
            "first line changed for {}",
            name
        );
        assert!(chunk[1].starts_with("  "), "summary line not indented");
    }

    // --no-summary prints exactly today's output.
    let (ok_ns, out_ns, err_ns) = run_cli(&["agent", "list", "--no-summary", "--root", root_str]);
    assert!(ok_ns, "agent list --no-summary failed: {}", err_ns);
    let expected_today: Vec<String> = ["SumBad", "SumBare", "SumPop"]
        .iter()
        .map(|n| expected_first_line(&base[*n]))
        .collect();
    assert_eq!(
        out_ns.lines().collect::<Vec<&str>>(),
        expected_today,
        "--no-summary output differs from today's output"
    );
}

#[test]
fn case3_json_keeps_old_keys() {
    let (_guard, root, _) = build_three_agent_root();
    let elements = list_json(&root);
    let arr = elements.as_array().expect("list --json is an array");
    assert_eq!(arr.len(), 3);
    let base = base_by_name(&root);
    for el in arr {
        let name = el["name"].as_str().unwrap();
        let b = &base[name];
        assert_eq!(el["name"], b.name);
        assert_eq!(el["path"], b.path.to_string_lossy().as_ref());
        assert_eq!(el["agent_id"], b.agent_id);
        assert_eq!(el["agent_kind"], b.agent_kind);
        assert_eq!(el["flags"], b.flags);
        assert_eq!(el["active"], b.active);
        assert_eq!(el["disabled"], b.disabled);
        assert_eq!(el["requires_human_gate"], b.requires_human_gate);
        assert_eq!(el["version"], b.version);
        if name == "SumBad" {
            assert!(el.get("summary").is_none(), "SumBad must not have summary");
            assert!(
                el.get("integrity_error").is_some(),
                "SumBad needs integrity_error"
            );
        } else {
            assert!(el.get("summary").is_some(), "{} needs summary", name);
            assert_eq!(el["summary"], expected_summary(&root, name));
        }
    }
}

#[test]
fn case4_one_bad_file_does_not_hide_others() {
    let (_guard, root, _) = build_three_agent_root();
    let root_str = root.to_str().unwrap();

    let (ok, out, err) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(!ok, "agent list must exit 1 with a tampered file");
    assert!(
        err.is_empty() || !err.contains("Error listing agents"),
        "list must not abort wholesale: {}",
        err
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines.len(),
        6,
        "all three agents must still be listed:\n{}",
        out
    );
    let joined = lines.join("\n");
    assert!(joined.contains("SumPop"), "SumPop hidden");
    assert!(joined.contains("SumBare"), "SumBare hidden");
    assert!(
        joined.contains("integrity=unverifiable ("),
        "SumBad must show integrity=unverifiable, got:\n{}",
        out
    );
    // The integrity line belongs to SumBad.
    let bad_idx = lines.iter().position(|l| l.starts_with("SumBad")).unwrap();
    assert!(
        lines[bad_idx + 1].starts_with("  integrity=unverifiable ("),
        "bad line: {}",
        lines[bad_idx + 1]
    );
    // Good agents still carry their summaries.
    assert!(joined.contains(expected_pop_line()));
    assert!(joined.contains(expected_bare_line()));

    let elements = list_json(&root);
    let arr = elements.as_array().expect("list --json is an array");
    assert_eq!(arr.len(), 3);
    let bad = arr
        .iter()
        .find(|el| el["name"] == "SumBad")
        .expect("SumBad missing from --json");
    assert!(
        bad["integrity_error"]
            .as_str()
            .unwrap()
            .contains("amendment"),
        "integrity_error should name the amendment stream, got: {}",
        bad["integrity_error"]
    );
}

#[test]
fn case5_signature_statuses() {
    let guard = TempDirGuard::new("revoke");
    let root = guard.path.clone();
    let (rex_key, _rex_pub, rex_pk) = setup_root(&root);
    build_populated(&root, "SumPop", &rex_key);

    let before = list_json(&root);
    let before_sum = before[0]["summary"].clone();
    assert_eq!(before_sum["assessments"]["human_signed_verified"], 1);
    assert_eq!(before_sum["contracts"]["principal_verified"], 1);
    assert_eq!(before_sum["certificates"]["human_verified"], 1);

    revoke_human_key(&root, "Rex", &rex_pk).unwrap();

    let after = list_json(&root);
    let after_sum = after[0]["summary"].clone();
    assert_eq!(after_sum["assessments"]["human_signed_verified"], 0);
    assert_eq!(after_sum["assessments"]["human_signed_key_revoked"], 1);
    assert_eq!(after_sum["contracts"]["principal_verified"], 0);
    assert_eq!(after_sum["contracts"]["principal_not_verified"], 1);
    assert_eq!(after_sum["certificates"]["human_verified"], 0);
    assert_eq!(after_sum["certificates"]["human_not_verified"], 1);

    // Nothing else changes: strip the six moved counts and compare.
    let mut b = before_sum.clone();
    let mut a = after_sum.clone();
    let strip = |v: &mut Value| {
        v["assessments"]["human_signed_verified"] = json!(0);
        v["assessments"]["human_signed_key_revoked"] = json!(0);
        v["contracts"]["principal_verified"] = json!(0);
        v["contracts"]["principal_not_verified"] = json!(0);
        v["certificates"]["human_verified"] = json!(0);
        v["certificates"]["human_not_verified"] = json!(0);
    };
    strip(&mut b);
    strip(&mut a);
    assert_eq!(b, a, "revocation changed more than the signature statuses");
}

#[test]
fn case6_read_only() {
    let guard = TempDirGuard::new("readonly");
    let root = guard.path.clone();
    let (rex_key, _, _) = setup_root(&root);
    build_populated(&root, "SumPop", &rex_key);

    let watched: Vec<PathBuf> = vec![
        root.join("agents").join("SumPop.s3a"),
        root.join("humans").join("registry.s3a"),
        root.join("client").join("identity.s3a"),
    ];
    let snapshot: Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> = watched
        .iter()
        .map(|p| {
            let meta = fs::metadata(p).unwrap();
            (p.clone(), fs::read(p).unwrap(), meta.modified().unwrap())
        })
        .collect();

    for args in [
        vec!["agent", "list", "--root", root.to_str().unwrap()],
        vec!["agent", "list", "--json", "--root", root.to_str().unwrap()],
        vec![
            "agent",
            "list",
            "--no-summary",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let (ok, _, err) = run_cli(&args);
        assert!(ok, "agent list {:?} failed: {}", args, err);
    }

    for (p, bytes, mtime) in &snapshot {
        assert_eq!(
            &fs::read(p).unwrap(),
            bytes,
            "bytes changed: {}",
            p.display()
        );
        assert_eq!(
            &fs::metadata(p).unwrap().modified().unwrap(),
            mtime,
            "mtime changed: {}",
            p.display()
        );
    }
}

#[test]
fn case7_no_verdict() {
    let (_guard, root, _) = build_three_agent_root();
    let root_str = root.to_str().unwrap();
    let (ok, out, _) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(!ok, "list must exit 1 with the tampered file present");
    let (ok_j, out_j, _) = run_cli(&["agent", "list", "--json", "--root", root_str]);
    assert!(
        !ok_j,
        "list --json must exit 1 with the tampered file present"
    );
    for (label, text) in [("text", out.clone()), ("json", out_j.clone())] {
        let lower = text.to_lowercase();
        for word in ["score", "overall", "average", "pass", "approved", "healthy"] {
            assert!(
                !lower.contains(word),
                "{} output contains forbidden word '{}':\n{}",
                label,
                word,
                text
            );
        }
    }
}

#[test]
fn case8_bare_agent() {
    let (_guard, root, _) = build_three_agent_root();
    let root_str = root.to_str().unwrap();
    let (ok, out, err) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(!ok, "agent list failed: {}", err);
    let lines: Vec<&str> = out.lines().collect();
    let bare_idx = lines.iter().position(|l| l.starts_with("SumBare")).unwrap();
    assert_eq!(lines[bare_idx + 1], expected_bare_line(), "SumBare line");
    let elements = list_json(&root);
    let bare = elements
        .as_array()
        .unwrap()
        .iter()
        .find(|el| el["name"] == "SumBare")
        .unwrap();
    assert_eq!(bare["summary"], expected_summary(&root, "SumBare"));
}

#[test]
fn case9_tile18_unreadable() {
    let guard = TempDirGuard::new("bad18");
    let root = guard.path.clone();
    let agents_dir = root.join("agents");
    fs::create_dir_all(&agents_dir).unwrap();
    fs::write(
        agents_dir.join("Garbage.s3a"),
        b"not a sealed archive at all",
    )
    .unwrap();

    let (ok, out, _err) = run_cli(&["agent", "list", "--root", root.to_str().unwrap()]);
    assert!(!ok, "agent list must exit 1 with an unreadable agent file");
    assert!(
        out.contains("Garbage\tTile 18 unreadable"),
        "expected Tile 18 unreadable first line, got:\n{}",
        out
    );
    assert!(
        out.contains("integrity=unverifiable ("),
        "expected integrity line, got:\n{}",
        out
    );

    // --no-summary keeps today's behavior: the whole list errors.
    let (ok_ns, _, _) = run_cli(&[
        "agent",
        "list",
        "--no-summary",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_ns, "--no-summary must still fail on an unreadable file");
}
