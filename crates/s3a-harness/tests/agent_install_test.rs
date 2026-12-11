use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, SealOptionsV2};
use s3a_harness::enforcement::EnforcementGate;
use s3a_harness::named_agent::seal_named_agent_file;
use s3a_harness::{
    add_human_key, agent_manifest_key, install_receipt_key, install_receipt_message,
    load_client_identity, load_install_receipts, revoke_human_key, set_agent_manifest,
    set_client_identity, ClientIdentityInput,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PAT_SEED: [u8; 32] = [0x33; 32];
const ASHLEY_SEED: [u8; 32] = [0x11; 32];
const BOB_SEED: [u8; 32] = [0x22; 32];

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("s3a_na08_{}_{}", prefix, unique));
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

fn example_charter_json() -> Value {
    json!({
        "principal": "Ashley Cribb",
        "job_description": "Parses PDFs into provenance-carrying citation records.",
        "prime_directive": "Never present a claim as verified unless a human approved it.",
        "goals": ["Parse PDFs", "Verify fields against the source"],
        "skills": ["pdf parsing", "citation checking"],
        "tools": ["read_file", "openalex_query", "crossref_query"]
    })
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

fn agents_listing(root: &Path) -> Vec<String> {
    let dir = root.join("agents");
    if !dir.exists() {
        return Vec::new();
    }
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

/// Publisher root: agent init, charter, publisher key `Pat`, manifest set,
/// sealed. Returns the guard and the sealed source file path.
fn build_sealed_publisher() -> (TempDirGuard, PathBuf) {
    let (guard, source) = build_publisher_source(true);
    (guard, source)
}

/// Publisher source file, sealed iff `seal` is true. No manifest is set when
/// `with_manifest` is false.
fn build_publisher_source_with(seal: bool, with_manifest: bool) -> (TempDirGuard, PathBuf) {
    let guard = TempDirGuard::new("pub");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();
    assert!(
        run_cli(&[
            "agent",
            "init",
            "ParseA",
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    let charter_path = root.join("charter.json");
    fs::write(
        &charter_path,
        serde_json::to_vec(&example_charter_json()).unwrap(),
    )
    .unwrap();
    assert!(
        run_cli(&[
            "agent",
            "charter",
            "set",
            "ParseA",
            "--from",
            charter_path.to_str().unwrap(),
            "--root",
            root_str,
        ])
        .0
    );
    let (_, _, pat_pk) = write_keypair_files(root, "pat", &PAT_SEED);
    let sk_pat = SigningKey::from_bytes(&PAT_SEED);
    add_human_key(root, "Pat", &pat_pk).unwrap();
    if with_manifest {
        set_agent_manifest(root, "ParseA", "scholar", None, None, "Pat", &sk_pat).unwrap();
    }
    let source = root.join("agents").join("ParseA.s3a");
    if seal {
        seal_named_agent_file(root, "ParseA").unwrap();
    }
    (guard, source)
}

fn build_publisher_source(seal: bool) -> (TempDirGuard, PathBuf) {
    build_publisher_source_with(seal, true)
}

/// Installer root: installer key `Ashley`, optional client identity.
/// Returns the guard, Ashley's key path, and Ashley's public key hex.
fn build_installer(with_client: bool) -> (TempDirGuard, PathBuf, String) {
    let guard = TempDirGuard::new("inst");
    let root = &guard.path;
    let (ashley_key, _, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    add_human_key(root, "Ashley", &ashley_pk).unwrap();
    if with_client {
        set_client_identity(
            root,
            &ClientIdentityInput {
                client_name: "Acme Corp".to_string(),
                project_number: Some("ACME-001".to_string()),
                project_name: None,
            },
        )
        .unwrap();
    }
    (guard, ashley_key, ashley_pk)
}

fn install_cli(source: &Path, ashley_key: &Path, root: &Path) -> (bool, String, String) {
    run_cli(&[
        "agent",
        "install",
        source.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ])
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

#[test]
fn case1_install_round_trip() {
    let (_pub_guard, source) = build_sealed_publisher();
    let source_sha = file_sha256(&source);
    let (inst_guard, ashley_key, _) = build_installer(true);
    let root = &inst_guard.path;

    let (ok, out, err) = install_cli(&source, &ashley_key, root);
    assert!(ok, "install failed: {}", err);
    assert!(out.contains("ParseA"));
    assert!(out.contains("Publisher: Pat (key key_not_registered in this harness's registry)"));
    assert!(out.contains(
        "Installed. This grants no permission: the agent has no limits, no contract, and no policy in this harness until a human adds them."
    ));

    let installed = root.join("agents").join("ParseA.s3a");
    assert_eq!(fs::read(&installed).unwrap(), fs::read(&source).unwrap());

    let receipts_path = root.join("installs").join("receipts.s3a");
    let raw = read_document_record(&receipts_path, &install_receipt_key(0))
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(v["schema"], "s3a.agent.install.receipt");
    assert_eq!(v["version"], 1);
    assert_eq!(v["seq"], 0);
    assert!(v["prev_sha256"].is_null());
    assert_eq!(v["agent_name"], "ParseA");
    assert_eq!(v["source_file_sha256"], source_sha);
    assert_eq!(v["installed_path"], "agents/ParseA.s3a");
    assert_eq!(v["manifest_seq"], 0);
    assert_eq!(v["publisher_human_id"], "Pat");
    assert_eq!(v["publisher_key_status_in_this_root"], "key_not_registered");
    assert_eq!(v["installed_by_human_id"], "Ashley");
    assert_eq!(v["client_identity_seq"], 0);
    let client_view = load_client_identity(root).unwrap();
    assert_eq!(
        v["client_identity_sha256"],
        client_view.current_sha256.as_deref().unwrap()
    );

    let msg = install_receipt_message(
        "ParseA",
        v["agent_id"].as_str().unwrap(),
        0,
        None,
        &source_sha,
        "agents/ParseA.s3a",
        0,
        v["manifest_sha256"].as_str().unwrap(),
        v["profile_id"].as_str().unwrap(),
        "Pat",
        v["publisher_public_key_hex"].as_str().unwrap(),
        "key_not_registered",
        Some(0),
        client_view.current_sha256.as_deref(),
        "Ashley",
        v["public_key_hex"].as_str().unwrap(),
        v["registry_key_seq"].as_u64().unwrap() as usize,
    );
    let sig_bytes: [u8; 64] = hex::decode(v["signature_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let sk_ashley = SigningKey::from_bytes(&ASHLEY_SEED);
    VerifyingKey::from(&sk_ashley)
        .verify(&msg, &Signature::from_bytes(&sig_bytes))
        .unwrap();

    let view = load_install_receipts(root).unwrap();
    assert_eq!(view.history.len(), 1);
    assert_eq!(view.history[0].signature_status, "verified");
    assert!(view.history[0].installed_file_matches_source);
}

#[test]
fn case2_publisher_key_status_is_information() {
    let (_pub_guard, source) = build_sealed_publisher();

    // Registered publisher: status verified, install still succeeds.
    {
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let (_, _, pat_pk) = write_keypair_files(root, "pat", &PAT_SEED);
        add_human_key(root, "Pat", &pat_pk).unwrap();
        let (ok, out, err) = install_cli(&source, &ashley_key, root);
        assert!(ok, "install with registered publisher failed: {}", err);
        assert!(out.contains("Publisher: Pat (key verified in this harness's registry)"));
        let raw = read_document_record(
            &root.join("installs").join("receipts.s3a"),
            &install_receipt_key(0),
        )
        .unwrap()
        .unwrap();
        let v: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(v["publisher_key_status_in_this_root"], "verified");
        assert!(v["client_identity_seq"].is_null());
        assert!(v["client_identity_sha256"].is_null());
    }

    // Revoked publisher: status key_revoked, install still succeeds.
    {
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let (_, _, pat_pk) = write_keypair_files(root, "pat", &PAT_SEED);
        add_human_key(root, "Pat", &pat_pk).unwrap();
        revoke_human_key(root, "Pat", &pat_pk).unwrap();
        let (ok, out, err) = install_cli(&source, &ashley_key, root);
        assert!(ok, "install with revoked publisher failed: {}", err);
        assert!(out.contains("Publisher: Pat (key key_revoked in this harness's registry)"));
        let raw = read_document_record(
            &root.join("installs").join("receipts.s3a"),
            &install_receipt_key(0),
        )
        .unwrap()
        .unwrap();
        let v: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(v["publisher_key_status_in_this_root"], "key_revoked");
    }
}

#[test]
fn case3_refusals_leave_both_roots_unchanged() {
    // (a) Unsealed source.
    {
        let (_pub_guard, source) = build_publisher_source(false);
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let (ok, _, _) = install_cli(&source, &ashley_key, root);
        assert!(!ok, "unsealed source must be refused");
        assert!(agents_listing(root).is_empty());
        assert!(!root.join("installs").join("receipts.s3a").exists());
    }

    // (b) One byte flipped after sealing, in two places. The footer-index
    // flip (len-300) makes verify_sealed_archive return Err while the
    // downstream readers rebuild the directory by scanning, so only the
    // sealed check catches it. The end-cap flip (last byte) makes verify
    // return Ok with is_sealed false, so only the is_sealed arm catches
    // it. Both must be refused.
    for (label, off) in [("footer-index", 300usize), ("end-cap", 1usize)] {
        let (_pub_guard, source) = build_sealed_publisher();
        let flipped_dir = TempDirGuard::new("flip");
        let flipped = flipped_dir.path.join("ParseA.s3a");
        let mut bytes = fs::read(&source).unwrap();
        let at = bytes.len() - off;
        bytes[at] ^= 0xFF;
        fs::write(&flipped, &bytes).unwrap();
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let (ok, _, _) = install_cli(&flipped, &ashley_key, root);
        assert!(!ok, "flipped-byte ({}) source must be refused", label);
        assert!(agents_listing(root).is_empty());
        assert!(!root.join("installs").join("receipts.s3a").exists());
    }

    // (c) Source without a manifest.
    {
        let (_pub_guard, source) = build_publisher_source_with(true, false);
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let (ok, _, _) = install_cli(&source, &ashley_key, root);
        assert!(!ok, "source without a manifest must be refused");
        assert!(agents_listing(root).is_empty());
        assert!(!root.join("installs").join("receipts.s3a").exists());
    }

    // (d) Manifest whose IRIs were tampered before sealing.
    {
        let guard = TempDirGuard::new("tamp");
        let root = &guard.path;
        let root_str = root.to_str().unwrap();
        assert!(
            run_cli(&[
                "agent",
                "init",
                "ParseA",
                "--root",
                root_str,
                "--profile",
                "scholar"
            ])
            .0
        );
        let (_, _, pat_pk) = write_keypair_files(root, "pat", &PAT_SEED);
        let sk_pat = SigningKey::from_bytes(&PAT_SEED);
        add_human_key(root, "Pat", &pat_pk).unwrap();
        set_agent_manifest(root, "ParseA", "scholar", None, None, "Pat", &sk_pat).unwrap();
        let agent_path = root.join("agents").join("ParseA.s3a");
        let raw = read_document_record(&agent_path, &agent_manifest_key(0))
            .unwrap()
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        v["owl_ontology_iri"] = json!("https://example.invalid/tampered");
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &agent_manifest_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();
        let tmp = root.join("agents").join("ParseA.sealed.tmp");
        seal_archive_v2(&agent_path, &tmp, &SealOptionsV2::default()).unwrap();
        fs::rename(&tmp, &agent_path).unwrap();

        let (inst_guard, ashley_key, _) = build_installer(false);
        let inst_root = &inst_guard.path;
        let (ok, _, _) = install_cli(&agent_path, &ashley_key, inst_root);
        assert!(!ok, "tampered-manifest source must be refused");
        assert!(agents_listing(inst_root).is_empty());
        assert!(!inst_root.join("installs").join("receipts.s3a").exists());
    }

    // (e) Invalid stems: "..x" and "has space". The bytes are a real sealed
    // agent file copied under an invalid stem, so the sealed check passes
    // and the stem check is what refuses.
    {
        let (_pub_guard, source) = build_sealed_publisher();
        let source_bytes = fs::read(&source).unwrap();
        for stem in ["..x", "has space"] {
            let dir_guard = TempDirGuard::new("stem");
            let path = dir_guard.path.join(format!("{}.s3a", stem));
            fs::write(&path, &source_bytes).unwrap();
            let (inst_guard, ashley_key, _) = build_installer(false);
            let root = &inst_guard.path;
            let (ok, _, _) = install_cli(&path, &ashley_key, root);
            assert!(!ok, "stem '{}' must be refused", stem);
            assert!(agents_listing(root).is_empty());
            assert!(!root.join("installs").join("receipts.s3a").exists());
        }
    }

    // (f) Destination already exists; existing bytes unchanged.
    {
        let (_pub_guard, source) = build_sealed_publisher();
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        assert!(install_cli(&source, &ashley_key, root).0);
        let installed = root.join("agents").join("ParseA.s3a");
        let sha_after_first = file_sha256(&installed);
        let receipts_sha = file_sha256(&root.join("installs").join("receipts.s3a"));
        let (ok, _, _) = install_cli(&source, &ashley_key, root);
        assert!(
            !ok,
            "second install over an existing destination must be refused"
        );
        assert_eq!(file_sha256(&installed), sha_after_first);
        assert_eq!(
            file_sha256(&root.join("installs").join("receipts.s3a")),
            receipts_sha
        );
    }

    // (g) Installer not registered.
    {
        let (_pub_guard, source) = build_sealed_publisher();
        let guard = TempDirGuard::new("noreg");
        let root = &guard.path;
        let (ashley_key, _, _) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let (ok, _, _) = install_cli(&source, &ashley_key, root);
        assert!(!ok, "unregistered installer must be refused");
        assert!(agents_listing(root).is_empty());
        assert!(!root.join("installs").join("receipts.s3a").exists());
    }

    // (h) Installer key mismatch.
    {
        let (_pub_guard, source) = build_sealed_publisher();
        let (inst_guard, _, _) = build_installer(false);
        let root = &inst_guard.path;
        let (bob_key, _, _) = write_keypair_files(root, "bob", &BOB_SEED);
        let (ok, _, _) = run_cli(&[
            "agent",
            "install",
            source.to_str().unwrap(),
            "--human",
            "Ashley",
            "--key",
            bob_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok, "installer key mismatch must be refused");
        assert!(agents_listing(root).is_empty());
        assert!(!root.join("installs").join("receipts.s3a").exists());
    }
}

#[test]
fn case4_grants_nothing() {
    let (_pub_guard, source) = build_sealed_publisher();
    let source_docs = doc_map(&source);
    let (inst_guard, ashley_key, _) = build_installer(true);
    let root = &inst_guard.path;
    let root_str = root.to_str().unwrap();
    let registry_path = root.join("humans").join("registry.s3a");
    let registry_sha_before = file_sha256(&registry_path);
    let client_path = root.join("client").join("identity.s3a");
    let client_sha_before = file_sha256(&client_path);

    let (ok, _, err) = install_cli(&source, &ashley_key, root);
    assert!(ok, "install failed: {}", err);

    let installed = root.join("agents").join("ParseA.s3a");
    assert_eq!(doc_map(&installed), source_docs);

    let (ok_chk, out_chk, _) = run_cli(&[
        "agent", "limits", "check", "ParseA", "--read", "x", "--root", root_str,
    ]);
    assert!(!ok_chk);
    assert!(out_chk.contains("no limits recorded"));

    assert_eq!(file_sha256(&registry_path), registry_sha_before);
    assert_eq!(file_sha256(&client_path), client_sha_before);

    let gate = EnforcementGate::new();
    assert!(
        gate.check(
            "ParseA",
            "s3a_write",
            &json!({"target": "tile-1"}),
            1_700_000_000_000u64
        )
        .is_err(),
        "gate with no policy must deny a write-class call"
    );

    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    let with_fn: Vec<String> = files
        .iter()
        .filter(|p| {
            fs::read_to_string(p)
                .unwrap()
                .contains("install_agent_file")
        })
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    let mut sorted = with_fn.clone();
    sorted.sort();
    assert_eq!(sorted, vec!["agent_install.rs", "lib.rs", "main.rs"]);
    for forbidden in ["enforcement.rs", "mcp.rs", "tools.rs"] {
        assert!(
            !files.iter().any(|p| p.file_name().unwrap() == forbidden
                && fs::read_to_string(p)
                    .unwrap()
                    .contains("install_agent_file")),
            "{} must not call install_agent_file",
            forbidden
        );
    }
}

#[test]
fn case5_receipts_verify_and_fail_closed() {
    let (_pub_guard, source) = build_sealed_publisher();

    // (a) Tamper receipt 0 (signature) -> `agent installs` exits non-zero.
    {
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let root_str = root.to_str().unwrap();
        assert!(install_cli(&source, &ashley_key, root).0);
        let receipts_path = root.join("installs").join("receipts.s3a");
        let raw = read_document_record(&receipts_path, &install_receipt_key(0))
            .unwrap()
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        let sig = v["signature_hex"].as_str().unwrap().to_string();
        let first = if &sig[0..1] == "0" { "1" } else { "0" };
        let mut tampered = sig.clone();
        tampered.replace_range(0..1, first);
        v["signature_hex"] = json!(tampered);
        write_document_record_kind(
            &receipts_path,
            DOC_KIND_JSON,
            &install_receipt_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();
        let (ok, _, _) = run_cli(&["agent", "installs", "--root", root_str]);
        assert!(!ok, "tampered receipt must fail `agent installs`");
    }

    // (b) Later byte change to the installed file -> note printed, exit 0.
    {
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        let root_str = root.to_str().unwrap();
        assert!(install_cli(&source, &ashley_key, root).0);
        let installed = root.join("agents").join("ParseA.s3a");
        let mut bytes = fs::read(&installed).unwrap();
        bytes[100] ^= 0xFF;
        fs::write(&installed, &bytes).unwrap();
        let (ok, out, _) = run_cli(&["agent", "installs", "--root", root_str]);
        assert!(ok, "installs list must still exit 0 after a byte change");
        assert!(out.contains("installed file changed since install"));
    }
}

#[test]
fn case6_no_temp_files_left() {
    let (_pub_guard, source) = build_sealed_publisher();

    // Success: agents/ holds exactly the installed file.
    {
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        assert!(install_cli(&source, &ashley_key, root).0);
        assert_eq!(agents_listing(root), vec!["ParseA.s3a"]);
    }

    // Refusal: agents/ holds nothing.
    {
        let (_unpub_guard, unsealed) = build_publisher_source(false);
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        assert!(!install_cli(&unsealed, &ashley_key, root).0);
        assert!(agents_listing(root).is_empty());
    }

    // Receipt-write failure (installs/ is a file): no installed file left.
    {
        let (inst_guard, ashley_key, _) = build_installer(false);
        let root = &inst_guard.path;
        fs::write(root.join("installs"), b"not a directory").unwrap();
        assert!(!install_cli(&source, &ashley_key, root).0);
        assert!(agents_listing(root).is_empty());
    }
}
