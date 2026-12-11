//! Conformance vectors for named agent files (spec version 1), run
//! through the harness load functions.
//!
//! The same manifests (named-agent-v1 and named-agent-v2) the
//! independent verifier exercises in
//! `crates/s3a-agentfile-verify/tests/` is exercised here through
//! `summarize_named_agent` and the raw stream loaders. Both must
//! agree on every case's outcome and derived facts; a case where the
//! two disagree is a bug in one of them or in the spec.

use s3a_engine::document::{list_all_documents, read_document_record};
use s3a_harness::{
    list_memory_sessions, load_agent_assessments, load_agent_charter_with_manual,
    load_agent_limits, load_agent_manifest, load_agent_memory, load_client_identity,
    load_human_keys, load_install_receipts, load_job_certificates, load_job_contracts,
    summarize_named_agent, StoreError,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    // tests/ lives at crates/s3a-harness/tests/.
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn version_dir(version: &str) -> PathBuf {
    repo_root().join("conformance").join(version)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create temp case dir");
    for entry in fs::read_dir(src).expect("read case dir") {
        let entry = entry.expect("case dir entry");
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let ft = entry.file_type().expect("case entry type");
        if ft.is_dir() {
            copy_dir_recursive(&from, &to);
        } else {
            fs::copy(&from, &to).expect("copy case file");
        }
    }
}

fn temp_root(version: &str, case_id: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "s3a-harness-agentfile-vectors-{}-{}-{}",
        std::process::id(),
        version,
        case_id
    ));
    let _ = fs::remove_dir_all(&root);
    root
}

fn manifest_cases(version: &str) -> Vec<Value> {
    let manifest = fs::read_to_string(version_dir(version).join("manifest.json"))
        .unwrap_or_else(|e| panic!("read {version} manifest.json: {e}"));
    let parsed: Value = serde_json::from_str(&manifest).expect("parse manifest.json");
    parsed["cases"]
        .as_array()
        .expect("manifest cases is an array")
        .clone()
}

/// Maps a harness load error to the spec's error class by its message.
/// Strict: an unclassified message panics, so a new failure mode is
/// never silently folded into a class.
fn classify_error(err: &StoreError) -> &'static str {
    let msg = format!("{err}");
    // Seal first: a seal that cannot be verified is bad_seal, never
    // a signature or schema failure (NA-15).
    if msg.contains("sealed verification failed") {
        return "bad_seal";
    }
    // Chain first: a prev_sha256 mismatch is a chain break, never a pin.
    if msg.contains("prev_sha256 mismatch") {
        return "chain_broken";
    }
    if msg.contains("Duplicate signature") {
        return "bad_schema";
    }
    if msg.contains("Duplicate") && msg.contains("seq") {
        return "seq_gap";
    }
    if msg.contains("gap detected")
        || msg.contains("sequence gap")
        || msg.contains("Sequence gap")
        || msg.contains("seq mismatch")
        || msg.contains("record key")
        || msg.contains("memory key")
        || msg.contains("rubric key")
        || msg.contains("assessment key")
        || msg.contains("signature key")
        || msg.contains("limits key")
        || msg.contains("manifest key")
        || msg.contains("contract key")
        || msg.contains("certificate key")
        || msg.contains("client identity key")
        || msg.contains("install receipt key")
    {
        return "seq_gap";
    }
    if msg.contains("Tile 18") {
        return "tile18_mismatch";
    }
    if msg.contains("signature verification failed")
        || msg.contains("Invalid signature in")
        || msg.contains("Verification equation was not satisfied")
    {
        return "bad_signature";
    }
    if msg.contains("contract_sha256 mismatch")
        || msg.contains("assessment_sha256 mismatch")
        || msg.contains("certificate_sha256 mismatch")
        || msg.contains("rubric_sha256 mismatch")
        || msg.contains("job_id mismatch")
        || msg.contains("contract_seq mismatch")
        || msg.contains("author mismatch")
        || msg.contains("Target hash mismatch")
        || msg.contains("Job manual")
    {
        return "pin_mismatch";
    }
    if msg.contains("signature_hex")
        || msg.contains("public_key_hex")
        || msg.contains("Public key must be")
        || msg.contains("Invalid public key")
        || msg.contains("Invalid Ed25519")
        || msg.contains("Non-canonical")
    {
        return "bad_key_shape";
    }
    if msg.contains("does not belong to agent")
        || msg.contains("belongs to")
        || msg.contains("agent mismatch")
        || msg.contains("does not match agent")
        || msg.contains("session_id mismatch")
    {
        return "wrong_agent";
    }
    if msg.contains("schema/version")
        || msg.contains("Invalid human key action")
        || msg.contains("Invalid criterion")
        || msg.contains("Unknown tool")
        || msg.contains("Duplicate")
        || msg.contains("JSON")
        || msg.contains("missing field")
        || msg.contains("invalid type")
        || msg.contains("Second active key")
        || msg.contains("Revoked public key")
        || msg.contains("Revoke of inactive")
    {
        return "bad_schema";
    }
    panic!("unclassified harness load error: {msg}");
}

/// Amendment signature statuses, read from the raw amendment records
/// in the agent file and resolved against the registry view. The
/// summary carries amendment counts by action but no signature
/// statuses, so this is the harness-side source for them.
fn amendment_signature_statuses(root: &Path, agent_name: &str) -> (usize, usize, usize) {
    let agent_path = root.join("agents").join(format!("{agent_name}.s3a"));
    let registry = load_human_keys(root).expect("load registry for amendment statuses");
    let mut verified = 0usize;
    let mut key_revoked = 0usize;
    let mut key_not_registered = 0usize;
    let docs = list_all_documents(&agent_path).expect("list agent documents");
    for meta in &docs {
        if !meta.key.starts_with("s3a-harness/agent/memory-amendment/") {
            continue;
        }
        let bytes = read_document_record(&agent_path, &meta.key)
            .expect("read amendment record")
            .expect("amendment record present");
        let entry: Value = serde_json::from_slice(&bytes).expect("parse amendment record");
        let human_id = entry["human_id"].as_str().expect("amendment human_id");
        let public_key_hex = entry["public_key_hex"]
            .as_str()
            .expect("amendment public_key_hex");
        let registry_key_seq = entry["registry_key_seq"]
            .as_u64()
            .expect("amendment registry_key_seq") as usize;
        let found = registry.keys.iter().find(|k| {
            k.human_id == human_id
                && k.public_key_hex == public_key_hex
                && k.add_seq == registry_key_seq
        });
        match found {
            Some(k) if k.status == "active" => verified += 1,
            Some(_) => key_revoked += 1,
            None => key_not_registered += 1,
        }
    }
    (verified, key_revoked, key_not_registered)
}

/// Builds the derived-facts report for an ok case from the raw harness
/// loaders, in the same shape as the verifier's report.
fn build_report(root: &Path, agent_name: &str) -> Value {
    let summary = summarize_named_agent(root, agent_name).expect("summarize for report");
    let charter_pair =
        load_agent_charter_with_manual(root, agent_name).expect("load charter for report");
    let (charter_present, charter_tools, charter_agent_id, has_job_manual) = match charter_pair {
        Some((c, m)) => (true, c.tools.len(), c.agent_id, m.is_some()),
        None => (false, 0, String::new(), false),
    };
    let memory = load_agent_memory(root, agent_name, None).expect("load memory for report");
    let sessions = list_memory_sessions(root, agent_name).expect("list sessions for report");
    let mut memory_short: BTreeMap<String, usize> = BTreeMap::new();
    for (session, count) in sessions {
        memory_short.insert(session, count);
    }
    let (amend_verified, amend_revoked, amend_not_registered) =
        amendment_signature_statuses(root, agent_name);
    let assessments =
        load_agent_assessments(root, agent_name, None).expect("load assessments for report");
    let self_count = assessments
        .assessments
        .iter()
        .filter(|a| a.assessor_kind == "self")
        .count();
    let human_count = assessments
        .assessments
        .iter()
        .filter(|a| a.assessor_kind == "human")
        .count();
    let sig_verified = assessments
        .signatures
        .iter()
        .filter(|s| s.status == "verified")
        .count();
    let sig_revoked = assessments
        .signatures
        .iter()
        .filter(|s| s.status == "key_revoked")
        .count();
    let sig_not_registered = assessments
        .signatures
        .iter()
        .filter(|s| s.status == "key_not_registered")
        .count();
    let signed_seqs: std::collections::BTreeSet<usize> = assessments
        .signatures
        .iter()
        .map(|s| s.assessment_seq)
        .collect();
    let unsigned_human = assessments
        .assessments
        .iter()
        .filter(|a| a.assessor_kind == "human" && !signed_seqs.contains(&a.seq))
        .count();
    let limits = load_agent_limits(root, agent_name).expect("load limits for report");
    let contracts = load_job_contracts(root, agent_name).expect("load contracts for report");
    let contract_facts: Vec<Value> = contracts
        .contracts
        .iter()
        .map(|c| {
            json!({
                "job_id": c.entry.job_id,
                "signature_status": c.signature_status,
                "client_pin_current": c.client_identity_current,
                "charter_current": c.charter_current,
                "limits_current": c.limits_current,
            })
        })
        .collect();
    let certificates =
        load_job_certificates(root, agent_name).expect("load certificates for report");
    let certificate_facts: Vec<Value> = certificates
        .certificates
        .iter()
        .map(|c| {
            json!({
                "job_id": c.entry.job_id,
                "signature_status": c.signature_status,
            })
        })
        .collect();
    let manifest = load_agent_manifest(root, agent_name).expect("load manifest for report");
    let registry = load_human_keys(root).expect("load registry for report");
    let client = load_client_identity(root).expect("load client identity for report");
    let receipts = load_install_receipts(root).expect("load receipts for report");
    let receipt_facts: Vec<Value> = receipts
        .history
        .iter()
        .map(|r| {
            json!({
                "signature_status": r.signature_status,
                "installed_file_matches_source": r.installed_file_matches_source,
            })
        })
        .collect();
    json!({
        "outcome": "ok",
        "agent_id": charter_agent_id,
        "agent_name": summary.name,
        "sealed": summary.sealed,
        "charter": {
            "present": charter_present,
            "tools": charter_tools,
            "has_job_manual": has_job_manual,
        },
        "memory_long": memory.long_term.len(),
        "memory_short": memory_short,
        "amendments": {
            "forget": summary.memory.amendments.forget,
            "correct": summary.memory.amendments.correct,
            "summarize": summary.memory.amendments.summarize,
            "signatures": {
                "verified": amend_verified,
                "key_revoked": amend_revoked,
                "key_not_registered": amend_not_registered,
            },
        },
        "rubrics": assessments.rubrics.len(),
        "assessments": {
            "self": self_count,
            "human": human_count,
        },
        "assessment_signatures": {
            "verified": sig_verified,
            "key_revoked": sig_revoked,
            "key_not_registered": sig_not_registered,
            "unsigned_human": unsigned_human,
        },
        "limits": {
            "present": limits.current.is_some(),
            "current_seq": limits.current_seq,
            "signature_status": limits.current_signature_status,
        },
        "contracts": contract_facts,
        "certificates": certificate_facts,
        "manifest": {
            "present": manifest.current.is_some(),
            "profile_id": manifest.current.as_ref().map(|e| e.profile_id.clone()),
            "signature_status": manifest.current_signature_status,
        },
        "registry": {
            "entries": registry.entries.len(),
        },
        "client_identity": {
            "present": client.current.is_some(),
            "current_seq": client.current_seq,
        },
        "install_receipts": receipt_facts,
    })
}

/// Every manifest case in one version directory through the harness
/// loaders: file hashes first, then the expected outcome and derived
/// facts.
fn run_manifest_cases_harness(version: &str) {
    let cases = manifest_cases(version);
    assert!(!cases.is_empty(), "manifest has no cases");
    for case in &cases {
        let id = case["id"].as_str().expect("case id");
        let agent_name = case["agent_name"].as_str().expect("case agent_name");
        let expect = &case["expect"];
        // Vector integrity: SHA-256 and size against the manifest.
        for file in case["files"].as_array().expect("case files") {
            let rel = file["path"].as_str().expect("file path");
            let bytes = fs::read(version_dir(version).join(rel))
                .unwrap_or_else(|e| panic!("case {id}: read {rel}: {e}"));
            assert_eq!(
                sha256_hex(&bytes),
                file["sha256"].as_str().expect("file sha256"),
                "case {id}: SHA-256 mismatch for {rel}"
            );
            assert_eq!(
                bytes.len() as u64,
                file["size"].as_u64().expect("file size"),
                "case {id}: size mismatch for {rel}"
            );
        }
        let case_dir = version_dir(version).join("files").join(id);
        let root = temp_root(version, id);
        copy_dir_recursive(&case_dir, &root);
        // First failure in the spec's check order: the agent streams
        // (via summarize), then the registry, client identity, and
        // install receipts.
        let first_err: Option<StoreError> = summarize_named_agent(&root, agent_name)
            .err()
            .or_else(|| load_human_keys(&root).err())
            .or_else(|| load_client_identity(&root).err())
            .or_else(|| load_install_receipts(&root).err());
        let outcome = expect["outcome"].as_str().expect("expect outcome");
        match outcome {
            "ok" => {
                if let Some(err) = first_err {
                    panic!(
                        "case {id}: expected ok, harness failed with {}",
                        classify_error(&err)
                    );
                }
                let report = build_report(&root, agent_name);
                for (key, want) in expect.as_object().expect("expect object") {
                    assert_eq!(
                        &report[key], want,
                        "case {id}: harness report[{key}] mismatch"
                    );
                }
            }
            "error" => {
                let want_class = expect["error_class"].as_str().expect("expect error_class");
                match first_err {
                    Some(err) => {
                        let got = classify_error(&err);
                        assert_eq!(got, want_class, "case {id}: error class mismatch");
                    }
                    None => panic!("case {id}: expected error {want_class}, harness loaded ok"),
                }
            }
            other => panic!("case {id}: unknown outcome {other}"),
        }
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn named_agent_v1_vectors_harness() {
    run_manifest_cases_harness("named-agent-v1");
}

#[test]
fn named_agent_v2_vectors_harness() {
    run_manifest_cases_harness("named-agent-v2");
}
