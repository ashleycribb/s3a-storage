//! NA-12 fail-first tests: registry-backed human sign-offs (v2), bound to exact
//! call arguments, with durable single-use nonces and CLI issuance.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::{SigningKey, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{
    seal_archive_v2, verify_sealed_archive, ConcurrentTileWriter, SealOptionsV2, DEFAULT_SEAL_K,
    DEFAULT_SEAL_M,
};
use s3a_harness::enforcement::{
    canonical_args_sha256, AuditLog, EnforcementGate, GateDecision, SignOff, SIGNOFF_ARG,
};
use s3a_harness::permissions::{PermissionMode, PermissionPolicy};
use s3a_harness::signoff_nonces::{
    load_signoff_nonces, signoff_nonce_record_key, signoff_nonces_path, SIGNOFF_NONCE_PREFIX,
    SIGNOFF_NONCE_SCHEMA, SIGNOFF_NONCE_VERSION,
};
use s3a_harness::{compute_sha256, PROFILE_ID_SCHOLAR};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const JUDGMENT_TOOL: &str = "na12_judgment_action";
const ASHLEY_SEED: [u8; 32] = [0xA1; 32];
const BOB_SEED: [u8; 32] = [0xB2; 32];
const UNREG_SEED: [u8; 32] = [0xC3; 32];

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("{}_{}_{}_{}", prefix, std::process::id(), ts, id));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn open_policy() -> PermissionPolicy {
    let mut p = PermissionPolicy::new(PermissionMode::Auto);
    p.require_pass = false;
    p
}

fn sha256_file(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("read file for sha256");
    compute_sha256(&bytes)
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn write_keypair_files(dir: &Path, label: &str, seed: &[u8; 32]) -> (PathBuf, PathBuf, SigningKey) {
    let sk = SigningKey::from_bytes(seed);
    let pk_hex = hex::encode(sk.verifying_key().to_bytes());
    let sk_hex = hex::encode(seed);

    let key_path = dir.join(format!("{label}.key"));
    let pub_path = dir.join(format!("{label}.pub"));
    std::fs::write(&key_path, format!("{sk_hex}\n")).expect("write key file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
            .expect("chmod 0600 key file");
    }
    std::fs::write(&pub_path, format!("{pk_hex}\n")).expect("write pub file");
    (key_path, pub_path, sk)
}

fn cli_add_human(root: &Path, human_id: &str, pub_path: &Path) {
    let out = Command::new(bin_path())
        .args([
            "agent",
            "human",
            "add",
            human_id,
            "--pub",
            pub_path.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run agent human add");
    assert!(
        out.status.success(),
        "agent human add {} failed: {}",
        human_id,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn cli_revoke_human(root: &Path, human_id: &str, pub_path: &Path) {
    let out = Command::new(bin_path())
        .args([
            "agent",
            "human",
            "revoke",
            human_id,
            "--pub",
            pub_path.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run agent human revoke");
    assert!(
        out.status.success(),
        "agent human revoke {} failed: {}",
        human_id,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn build_registry_gate(root: &Path) -> (EnforcementGate, usize) {
    let gate = EnforcementGate::new();
    gate.set_policy(open_policy());
    let count = gate
        .load_humans_from_registry(root)
        .expect("load_humans_from_registry");
    (gate, count)
}

fn seal_empty_doc_archive(dest: &Path, temp_dir: &Path) {
    let unsealed = temp_dir.join("nonce_seed_unsealed.s3a");
    let _writer = ConcurrentTileWriter::create(&unsealed).expect("create unsealed archive");
    drop(_writer);
    write_document_record_kind(
        &unsealed,
        DOC_KIND_JSON,
        "s3a-harness/human/seed.v1.json",
        br#"{"seed":true}"#,
    )
    .expect("write seed doc");
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).expect("create parent dir");
    }
    let options = SealOptionsV2 {
        enable_parity: true,
        k: DEFAULT_SEAL_K,
        m: DEFAULT_SEAL_M,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: true,
        embed_spec: false,
        title: Some("Sealed Nonce Test".to_string()),
        creator: Some("s3a-harness-test".to_string()),
        record_roots: true,
        about: true,
    };
    seal_archive_v2(&unsealed, dest, &options).expect("seal_archive_v2");
    assert!(
        verify_sealed_archive(dest, None)
            .expect("verify sealed")
            .is_sealed
    );
}

#[test]
fn case1_registry_keys_trusted_unregistered_denied() {
    let guard = TempDirGuard::new("na12_case1");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    let (_bob_key, bob_pub, _bob_sk) = write_keypair_files(&keys_dir, "bob", &BOB_SEED);
    let unreg_sk = SigningKey::from_bytes(&UNREG_SEED);

    cli_add_human(&root, "Ashley", &ashley_pub);
    cli_add_human(&root, "Bob", &bob_pub);

    let (gate, count) = build_registry_gate(&root);
    assert_eq!(
        count, 2,
        "expected 2 active human keys loaded from registry"
    );

    let now = now_secs();
    let args = json!({ "target": "na12-target-1", "body": "ok" });
    let token = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-1",
        now + 60,
        "na12-nonce-c1-1",
        &args,
    );
    let mut call_args = args.clone();
    call_args[SIGNOFF_ARG] = token.to_value();

    let entry = gate
        .check("na12-agent", JUDGMENT_TOOL, &call_args, now)
        .expect("registered human v2 sign-off must be allowed");
    assert_eq!(entry.decision, GateDecision::Allow);
    assert_eq!(entry.signed_off_by.as_deref(), Some("Ashley"));

    let forged_token = SignOff::sign_v2(
        &unreg_sk,
        "UnregisteredHuman",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-1",
        now + 60,
        "na12-nonce-c1-2",
        &args,
    );
    let mut forged_args = args.clone();
    forged_args[SIGNOFF_ARG] = forged_token.to_value();

    let err = gate
        .check("na12-agent", JUDGMENT_TOOL, &forged_args, now)
        .expect_err("unregistered human sign-off must be denied");
    assert!(
        err.contains("unregistered human"),
        "expected 'unregistered human' in error, got: {err}"
    );

    let audit = gate.audit_log().entries();
    assert_eq!(audit.len(), 2);
    assert!(AuditLog::verify_chain(&audit).is_ok());
}

#[test]
fn case2_revocation_denies_after_reload() {
    let guard = TempDirGuard::new("na12_case2");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    let (_bob_key, bob_pub, bob_sk) = write_keypair_files(&keys_dir, "bob", &BOB_SEED);

    cli_add_human(&root, "Ashley", &ashley_pub);
    cli_add_human(&root, "Bob", &bob_pub);

    let (gate, count) = build_registry_gate(&root);
    assert_eq!(count, 2);

    let now = now_secs();
    let args = json!({ "target": "na12-target-2", "note": "before revoke" });
    let mut before_args = args.clone();
    before_args[SIGNOFF_ARG] = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-2",
        now + 60,
        "na12-nonce-c2-1",
        &args,
    )
    .to_value();
    gate.check("na12-agent", JUDGMENT_TOOL, &before_args, now)
        .expect("Ashley sign-off must succeed before revocation");

    cli_revoke_human(&root, "Ashley", &ashley_pub);
    let reloaded = gate
        .load_humans_from_registry(&root)
        .expect("reload after revoke");
    assert_eq!(
        reloaded, 1,
        "only Bob should remain active after revocation"
    );

    let mut after_args = args.clone();
    after_args[SIGNOFF_ARG] = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-2",
        now + 60,
        "na12-nonce-c2-2",
        &args,
    )
    .to_value();
    let err = gate
        .check("na12-agent", JUDGMENT_TOOL, &after_args, now)
        .expect_err("revoked Ashley sign-off must be denied");
    assert!(
        err.contains("unregistered human"),
        "expected 'unregistered human' after revocation, got: {err}"
    );

    // Control: Bob's active key still works.
    let mut bob_args = args.clone();
    bob_args[SIGNOFF_ARG] = SignOff::sign_v2(
        &bob_sk,
        "Bob",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-2",
        now + 60,
        "na12-nonce-c2-3",
        &args,
    )
    .to_value();
    let bob_entry = gate
        .check("na12-agent", JUDGMENT_TOOL, &bob_args, now)
        .expect("Bob's active key must still be trusted");
    assert_eq!(bob_entry.signed_off_by.as_deref(), Some("Bob"));
}

#[test]
fn case3_bound_to_arguments_and_canonical_key_order() {
    let guard = TempDirGuard::new("na12_case3");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    cli_add_human(&root, "Ashley", &ashley_pub);
    let (gate, _) = build_registry_gate(&root);

    let now = now_secs();
    let args_a = json!({ "target": "t", "body": "A" });
    let args_b = json!({ "target": "t", "body": "B" });

    let token_a = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "t",
        now + 60,
        "na12-nonce-c3-1",
        &args_a,
    );
    let mut call_b = args_b.clone();
    call_b[SIGNOFF_ARG] = token_a.to_value();
    let err = gate
        .check("na12-agent", JUDGMENT_TOOL, &call_b, now)
        .expect_err("token signed for body A must be denied for body B");
    assert!(
        err.contains("does not verify"),
        "expected signature mismatch for tampered args, got: {err}"
    );

    // Independent canonical JSON SHA-256 check (reordered nested object keys, no whitespace).
    let expected_canonical = r#"{"body":"A","meta":{"a":2,"z":1},"target":"t"}"#;
    let expected_sha = sha256_bytes(expected_canonical.as_bytes());
    let nested_1: Value =
        serde_json::from_str(r#"{"target": "t", "meta": {"z": 1, "a": 2}, "body": "A"}"#).unwrap();
    let nested_2: Value =
        serde_json::from_str(r#"{"meta": {"a": 2, "z": 1}, "body": "A", "target": "t"}"#).unwrap();

    assert_eq!(canonical_args_sha256(&nested_1), expected_sha);
    assert_eq!(canonical_args_sha256(&nested_2), expected_sha);

    let token_nested = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "t",
        now + 60,
        "na12-nonce-c3-2",
        &nested_1,
    );
    let mut call_nested_reordered = nested_2.clone();
    call_nested_reordered[SIGNOFF_ARG] = token_nested.to_value();
    assert_eq!(
        canonical_args_sha256(&call_nested_reordered),
        expected_sha,
        "human_signoff key must be excluded from canonical_args_sha256"
    );

    let entry = gate
        .check("na12-agent", JUDGMENT_TOOL, &call_nested_reordered, now)
        .expect("token must match when object keys are reordered");
    assert_eq!(entry.signed_off_by.as_deref(), Some("Ashley"));
}

#[test]
fn case4_single_use_across_restarts_and_nonce_chain() {
    let guard = TempDirGuard::new("na12_case4");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    cli_add_human(&root, "Ashley", &ashley_pub);

    let now = now_secs();
    let expires_at = now + 120;
    let args = json!({ "target": "na12-target-4", "payload": "once" });
    let expected_args_sha = canonical_args_sha256(&args);
    let token = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-4",
        expires_at,
        "na12-nonce-c4-1",
        &args,
    );
    let mut call_args = args.clone();
    call_args[SIGNOFF_ARG] = token.to_value();

    {
        let (gate1, _) = build_registry_gate(&root);
        let entry = gate1
            .check("na12-agent", JUDGMENT_TOOL, &call_args, now)
            .expect("first use must succeed");
        assert_eq!(entry.signed_off_by.as_deref(), Some("Ashley"));
    }

    // Drop gate1 and construct a fresh gate on the same root.
    let (gate2, _) = build_registry_gate(&root);
    let err = gate2
        .check("na12-agent", JUDGMENT_TOOL, &call_args, now)
        .expect_err("replaying sign-off after restart must be denied");
    assert!(
        err.contains("already used"),
        "expected 'already used', got: {err}"
    );

    // Inspect Tile 23 nonce store directly.
    let nonce_path = signoff_nonces_path(&root);
    assert!(nonce_path.exists(), "signoff-nonces.s3a must exist");
    let docs = list_all_documents(&nonce_path).expect("list nonce docs");
    let nonce_keys: Vec<_> = docs
        .into_iter()
        .filter(|m| m.key.starts_with(SIGNOFF_NONCE_PREFIX))
        .collect();
    assert_eq!(nonce_keys.len(), 1);
    assert_eq!(nonce_keys[0].key, signoff_nonce_record_key(0));
    let raw = read_document_record(&nonce_path, &nonce_keys[0].key)
        .expect("read nonce record")
        .expect("nonce record present");
    assert!(!raw.is_empty());

    let entries = load_signoff_nonces(&root).expect("load_signoff_nonces");
    assert_eq!(entries.len(), 1);
    let e = &entries[0];
    assert_eq!(e.schema, SIGNOFF_NONCE_SCHEMA);
    assert_eq!(e.version, SIGNOFF_NONCE_VERSION);
    assert_eq!(e.seq, 0);
    assert_eq!(e.prev_sha256, None);
    assert_eq!(e.human_id, "Ashley");
    assert_eq!(e.nonce, "na12-nonce-c4-1");
    assert_eq!(e.agent_id, "na12-agent");
    assert_eq!(e.action, JUDGMENT_TOOL);
    assert_eq!(e.args_sha256, expected_args_sha);
    assert_eq!(e.expires_at, expires_at);
    assert_eq!(e.used_at, now);
}

#[test]
fn case5_fail_closed_junk_registry_and_sealed_nonce_file() {
    // Part A: junk registry.s3a makes load_humans_from_registry Err and MCP startup exit non-zero.
    let guard_a = TempDirGuard::new("na12_case5a");
    let root_a = guard_a.path.join("client");
    std::fs::create_dir_all(root_a.join("humans")).unwrap();
    let reg_path = root_a.join("humans").join("registry.s3a");
    std::fs::write(&reg_path, b"not a valid s3a registry").unwrap();

    let gate_a = EnforcementGate::new();
    gate_a.set_policy(open_policy());
    assert!(
        gate_a.load_humans_from_registry(&root_a).is_err(),
        "junk registry must return Err"
    );

    let mcp_out = Command::new(bin_path())
        .args([
            "mcp",
            "--profile",
            PROFILE_ID_SCHOLAR,
            "--root",
            root_a.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .expect("spawn s3a-harness mcp");
    assert!(
        !mcp_out.status.success(),
        "MCP startup must exit non-zero on junk registry"
    );
    let stderr_a = String::from_utf8_lossy(&mcp_out.stderr);
    assert!(
        stderr_a.contains("registry"),
        "MCP error must name the registry, got: {stderr_a}"
    );

    // Part A2: missing registry logs explicit warning on MCP startup.
    let guard_empty = TempDirGuard::new("na12_case5_empty");
    let empty_out = Command::new(bin_path())
        .args([
            "mcp",
            "--profile",
            PROFILE_ID_SCHOLAR,
            "--root",
            guard_empty.path.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .expect("spawn s3a-harness mcp on empty root");
    assert!(
        empty_out.status.success(),
        "MCP startup with missing registry should run and deny human-only actions: {}",
        String::from_utf8_lossy(&empty_out.stderr)
    );
    let stderr_empty = String::from_utf8_lossy(&empty_out.stderr);
    assert!(
        stderr_empty.contains("no human keys registered in")
            && stderr_empty.contains("human-only actions will be denied"),
        "expected missing-registry startup log line, got: {stderr_empty}"
    );

    // Part B: sealed nonce file denies an otherwise valid sign-off, audits why, stays unchanged.
    let guard_b = TempDirGuard::new("na12_case5b");
    let root_b = guard_b.path.join("client");
    let keys_dir = guard_b.path.join("keys");
    std::fs::create_dir_all(&root_b).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    cli_add_human(&root_b, "Ashley", &ashley_pub);

    let nonce_path = signoff_nonces_path(&root_b);
    seal_empty_doc_archive(&nonce_path, &guard_b.path);
    let sealed_sha = sha256_file(&nonce_path);

    let (gate_b, _) = build_registry_gate(&root_b);
    let now = now_secs();
    let args = json!({ "target": "na12-target-5", "note": "sealed" });
    let mut call_args = args.clone();
    call_args[SIGNOFF_ARG] = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-5",
        now + 60,
        "na12-nonce-c5-1",
        &args,
    )
    .to_value();

    let err = gate_b
        .check("na12-agent", JUDGMENT_TOOL, &call_args, now)
        .expect_err("sealed nonce file must deny valid sign-off");
    assert!(
        err.contains("sealed"),
        "expected error explaining sealed nonce file, got: {err}"
    );
    assert_eq!(
        sha256_file(&nonce_path),
        sealed_sha,
        "sealed nonce file bytes must remain unchanged"
    );
    let audit = gate_b.audit_log().entries();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].decision, GateDecision::Deny);
    assert!(
        audit[0].reason.contains("sealed"),
        "audit reason must explain why, got: {}",
        audit[0].reason
    );
}

#[test]
fn case6_cli_issues_valid_v2_token_no_seed() {
    let guard = TempDirGuard::new("na12_case6");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (ashley_key, ashley_pub, _ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    let (bob_key, bob_pub, _bob_sk) = write_keypair_files(&keys_dir, "bob", &BOB_SEED);
    cli_add_human(&root, "Ashley", &ashley_pub);
    cli_add_human(&root, "Bob", &bob_pub);

    let args_path = guard.path.join("call_args.json");
    let args_val = json!({ "target": "na12-cli-target", "payload": { "b": 2, "a": 1 } });
    std::fs::write(&args_path, serde_json::to_string_pretty(&args_val).unwrap()).unwrap();

    // Mismatched key must be rejected.
    let mismatch_out = Command::new(bin_path())
        .args([
            "agent",
            "signoff",
            "--agent-id",
            "na12-cli-agent",
            "--action",
            JUDGMENT_TOOL,
            "--target",
            "na12-cli-target",
            "--args",
            args_path.to_str().unwrap(),
            "--expires-in",
            "120",
            "--human",
            "Ashley",
            "--key",
            bob_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run mismatched agent signoff");
    assert!(
        !mismatch_out.status.success(),
        "CLI must reject --key that does not match active registered key"
    );

    let out = Command::new(bin_path())
        .args([
            "agent",
            "signoff",
            "--agent-id",
            "na12-cli-agent",
            "--action",
            JUDGMENT_TOOL,
            "--target",
            "na12-cli-target",
            "--args",
            args_path.to_str().unwrap(),
            "--expires-in",
            "120",
            "--human",
            "Ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run agent signoff");
    assert!(
        out.status.success(),
        "agent signoff failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let seed_lower = hex::encode(ASHLEY_SEED);
    let seed_upper = seed_lower.to_ascii_uppercase();
    assert!(!stdout.contains(&seed_lower) && !stdout.contains(&seed_upper));
    assert!(!stderr.contains(&seed_lower) && !stderr.contains(&seed_upper));

    let token: SignOff = serde_json::from_str(&stdout).expect("parse SignOff JSON");
    assert_eq!(token.version, Some(2));
    assert_eq!(token.human_id, "Ashley");
    assert_eq!(token.agent_id, "na12-cli-agent");
    assert_eq!(token.action, JUDGMENT_TOOL);
    assert_eq!(token.target, "na12-cli-target");

    let (gate, _) = build_registry_gate(&root);
    let mut call_args = args_val.clone();
    call_args[SIGNOFF_ARG] = token.to_value();
    let now = now_secs();
    let entry = gate
        .check("na12-cli-agent", JUDGMENT_TOOL, &call_args, now)
        .expect("CLI v2 token must be accepted once");
    assert_eq!(entry.signed_off_by.as_deref(), Some("Ashley"));

    let err = gate
        .check("na12-cli-agent", JUDGMENT_TOOL, &call_args, now)
        .expect_err("CLI v2 token must be rejected on reuse");
    assert!(err.contains("already used"), "got: {err}");

    let nonce_bytes = std::fs::read(signoff_nonces_path(&root)).expect("read nonce file");
    let nonce_lossy = String::from_utf8_lossy(&nonce_bytes);
    assert!(!nonce_lossy.contains(&seed_lower) && !nonce_lossy.contains(&seed_upper));
}

#[test]
fn case7_v1_refused_in_registry_mode_and_mode_mixing_refused() {
    let guard = TempDirGuard::new("na12_case7");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    let bob_vk: VerifyingKey = SigningKey::from_bytes(&BOB_SEED).verifying_key();
    let unreg_sk = SigningKey::from_bytes(&UNREG_SEED);
    cli_add_human(&root, "Ashley", &ashley_pub);

    let now = now_secs();
    let args = json!({ "target": "na12-target-7" });
    let v1_token = SignOff::sign(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-7",
        now + 60,
        "na12-nonce-c7-1",
    );
    let v1_json = v1_token.to_value();
    assert!(
        v1_json.get("version").is_none(),
        "v1 SignOff serialization must omit absent version field"
    );

    let mut call_v1 = args.clone();
    call_v1[SIGNOFF_ARG] = v1_json.clone();

    // Registry mode refuses v1 (absent version and explicit version 1) and unknown versions.
    let (reg_gate, count) = build_registry_gate(&root);
    assert_eq!(count, 1);
    let err = reg_gate
        .check("na12-agent", JUDGMENT_TOOL, &call_v1, now)
        .expect_err("registry-mode gate must refuse v1 token");
    assert!(
        err.contains("sign-off version not supported in registry mode"),
        "unexpected error for v1 in registry mode: {err}"
    );

    let mut explicit_v1 = v1_json.clone();
    explicit_v1["version"] = json!(1);
    let mut call_explicit_v1 = args.clone();
    call_explicit_v1[SIGNOFF_ARG] = explicit_v1;
    let err_exp = reg_gate
        .check("na12-agent", JUDGMENT_TOOL, &call_explicit_v1, now)
        .expect_err("registry-mode gate must refuse explicit version 1");
    assert!(
        err_exp.contains("sign-off version not supported in registry mode"),
        "unexpected error for explicit v1: {err_exp}"
    );

    let mut unknown_ver = v1_json.clone();
    unknown_ver["version"] = json!(99);
    let mut call_unknown = args.clone();
    call_unknown[SIGNOFF_ARG] = unknown_ver;
    assert!(
        reg_gate
            .check("na12-agent", JUDGMENT_TOOL, &call_unknown, now)
            .is_err(),
        "unknown sign-off version must be refused"
    );

    // No-root in-memory gate still accepts the exact same v1 token.
    let mem_gate = EnforcementGate::new();
    mem_gate.set_policy(open_policy());
    mem_gate.register_human("Ashley", ashley_sk.verifying_key());
    let mem_entry = mem_gate
        .check("na12-agent", JUDGMENT_TOOL, &call_v1, now)
        .expect("no-root gate must keep accepting v1 token");
    assert_eq!(mem_entry.signed_off_by.as_deref(), Some("Ashley"));

    // Mixing modes is refused in both directions:
    // 1. register_human on a registry-mode gate registers nothing.
    reg_gate.register_human("UnregInMem", unreg_sk.verifying_key());
    let mut mix_args = args.clone();
    mix_args[SIGNOFF_ARG] = SignOff::sign_v2(
        &unreg_sk,
        "UnregInMem",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-7",
        now + 60,
        "na12-nonce-c7-2",
        &args,
    )
    .to_value();
    let mix_err = reg_gate
        .check("na12-agent", JUDGMENT_TOOL, &mix_args, now)
        .expect_err("register_human on registry-mode gate must register nothing");
    assert!(mix_err.contains("unregistered human"), "got: {mix_err}");

    // 2. load_humans_from_registry on an in-memory gate returns Err and loads nothing.
    let mem_gate2 = EnforcementGate::new();
    mem_gate2.set_policy(open_policy());
    mem_gate2.register_human("Bob", bob_vk);
    assert!(
        mem_gate2.load_humans_from_registry(&root).is_err(),
        "load_humans_from_registry must Err when register_human was already called"
    );
    let mut ashley_after_failed_load = args.clone();
    ashley_after_failed_load[SIGNOFF_ARG] = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-7",
        now + 60,
        "na12-nonce-c7-3",
        &args,
    )
    .to_value();
    assert!(mem_gate2
        .check("na12-agent", JUDGMENT_TOOL, &ashley_after_failed_load, now)
        .expect_err("failed registry load must not register Ashley")
        .contains("unregistered human"));
}

#[test]
fn case9_concurrent_separate_gates_cannot_reuse_signoff() {
    let guard = TempDirGuard::new("na12_case9");
    let root = guard.path.join("client");
    let keys_dir = guard.path.join("keys");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&keys_dir).unwrap();

    let (_ashley_key, ashley_pub, ashley_sk) =
        write_keypair_files(&keys_dir, "ashley", &ASHLEY_SEED);
    cli_add_human(&root, "Ashley", &ashley_pub);

    let (gate_a, _) = build_registry_gate(&root);
    let (gate_b, _) = build_registry_gate(&root);
    let gate_a = Arc::new(gate_a);
    let gate_b = Arc::new(gate_b);

    let now = now_secs();
    let args = json!({ "target": "na12-target-9", "race": true });
    let mut call_args = args.clone();
    call_args[SIGNOFF_ARG] = SignOff::sign_v2(
        &ashley_sk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-9",
        now + 60,
        "na12-nonce-c9-1",
        &args,
    )
    .to_value();

    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = [(gate_a, call_args.clone()), (gate_b, call_args)]
        .into_iter()
        .map(|(g, a)| {
            let b = barrier.clone();
            std::thread::spawn(move || {
                b.wait();
                g.check("na12-agent", JUDGMENT_TOOL, &a, now)
            })
        })
        .collect();

    let mut oks = 0usize;
    let mut errs = Vec::new();
    for h in handles {
        match h.join().expect("thread join") {
            Ok(_) => oks += 1,
            Err(e) => errs.push(e),
        }
    }
    assert_eq!(oks, 1, "exactly one concurrent gate may allow the token");
    assert_eq!(errs.len(), 1, "the other concurrent gate must deny it");

    let entries = load_signoff_nonces(&root).expect("nonce chain must remain valid");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].nonce, "na12-nonce-c9-1");
}

#[test]
fn case10_damaged_nonce_storage_denies_and_leaves_unchanged() {
    // Part A: unparseable raw junk file.
    let guard_a = TempDirGuard::new("na12_case10a");
    let root_a = guard_a.path.join("client");
    let keys_dir_a = guard_a.path.join("keys");
    std::fs::create_dir_all(root_a.join("humans")).unwrap();
    std::fs::create_dir_all(&keys_dir_a).unwrap();

    let (_ak, ap, ask) = write_keypair_files(&keys_dir_a, "ashley", &ASHLEY_SEED);
    cli_add_human(&root_a, "Ashley", &ap);

    let nonce_path_a = signoff_nonces_path(&root_a);
    std::fs::write(&nonce_path_a, b"damaged non-s3a nonce file").unwrap();
    let sha_a = sha256_file(&nonce_path_a);

    let (gate_a, _) = build_registry_gate(&root_a);
    let now = now_secs();
    let args = json!({ "target": "na12-target-10" });
    let mut call_a = args.clone();
    call_a[SIGNOFF_ARG] = SignOff::sign_v2(
        &ask,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-10",
        now + 60,
        "na12-nonce-c10-1",
        &args,
    )
    .to_value();
    gate_a
        .check("na12-agent", JUDGMENT_TOOL, &call_a, now)
        .expect_err("junk nonce file must deny valid sign-off");
    assert_eq!(
        sha256_file(&nonce_path_a),
        sha_a,
        "junk nonce file must remain unchanged"
    );

    // Part B: valid .s3a archive with corrupt JSON nonce record inside.
    let guard_b = TempDirGuard::new("na12_case10b");
    let root_b = guard_b.path.join("client");
    let keys_dir_b = guard_b.path.join("keys");
    std::fs::create_dir_all(root_b.join("humans")).unwrap();
    std::fs::create_dir_all(&keys_dir_b).unwrap();

    let (_bk, bp, bsk) = write_keypair_files(&keys_dir_b, "ashley", &ASHLEY_SEED);
    cli_add_human(&root_b, "Ashley", &bp);

    let nonce_path_b = signoff_nonces_path(&root_b);
    let _w = ConcurrentTileWriter::create(&nonce_path_b).unwrap();
    drop(_w);
    write_document_record_kind(
        &nonce_path_b,
        DOC_KIND_JSON,
        &signoff_nonce_record_key(0),
        b"{not valid nonce json",
    )
    .unwrap();
    let sha_b = sha256_file(&nonce_path_b);

    let (gate_b, _) = build_registry_gate(&root_b);
    let mut call_b = args.clone();
    call_b[SIGNOFF_ARG] = SignOff::sign_v2(
        &bsk,
        "Ashley",
        "na12-agent",
        JUDGMENT_TOOL,
        "na12-target-10",
        now + 60,
        "na12-nonce-c10-2",
        &args,
    )
    .to_value();
    gate_b
        .check("na12-agent", JUDGMENT_TOOL, &call_b, now)
        .expect_err("corrupt nonce record inside valid archive must deny valid sign-off");
    assert_eq!(
        sha256_file(&nonce_path_b),
        sha_b,
        "corrupt nonce archive must remain unchanged"
    );
}
