use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, MmapReader, QuerySieve, SealOptionsV2};
use s3a_harness::enforcement::EnforcementGate;
use s3a_harness::{
    add_human_key, agent_limits_key, check_egress, check_read, check_write, known_profile_ids,
    load_agent_limits, set_agent_limits, AgentLimitsInput, LimitDenied, Sandbox,
    AGENT_LIMITS_PREFIX,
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
        let path = std::env::temp_dir().join(format!("s3a_na03_{}_{}", prefix, unique));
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
    assert!(
        !lower.contains("allowed"),
        "forbidden word 'allowed' in {}: {}",
        context,
        s
    );
    assert!(
        !lower.contains("approved"),
        "forbidden word 'approved' in {}: {}",
        context,
        s
    );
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

fn init_agent(root: &Path, name: &str, profile: &str) {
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

fn write_limits_json(dir: &Path, filename: &str, v: &Value) -> PathBuf {
    let p = dir.join(filename);
    fs::write(&p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    p
}

fn list_hash(items: &[String]) -> String {
    let mut buf = String::new();
    for item in items {
        buf.push_str(item);
        buf.push('\n');
    }
    sha256_hex(buf.as_bytes())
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
fn case1_round_trip_from_file() {
    let guard = TempDirGuard::new("c1");
    let root = &guard.path;
    let profile = non_scholar_profile();
    init_agent(root, "Reader", profile);

    let (ashley_key, _ashley_pub, ashley_pk_hex) =
        write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "ashley", &ashley_pk_hex).unwrap();

    let limits_file = write_limits_json(
        root,
        "limits0.json",
        &json!({
            "read_paths": ["docs", "inbox/2026"],
            "write_paths": ["drafts"],
            "egress_hosts": ["api.example.org", "*.example.net"]
        }),
    );

    let (ok, out, err) = run_cli(&[
        "agent",
        "limits",
        "set",
        "Reader",
        "--from",
        limits_file.to_str().unwrap(),
        "--human",
        "ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "limits set failed: {}", err);
    assert_no_forbidden_wording(&out, "case1 set stdout");
    assert_no_forbidden_wording(&err, "case1 set stderr");

    let agent_path = root.join("agents").join("Reader.s3a");
    let raw = read_document_record(&agent_path, &agent_limits_key(0))
        .unwrap()
        .expect("limits 000000 missing");
    let stored_sha = sha256_hex(&raw);
    let v: Value = serde_json::from_slice(&raw).unwrap();

    assert_eq!(v["schema"], "s3a.agent.limits");
    assert_eq!(v["version"], 1);
    assert_eq!(v["agent_name"], "Reader");
    assert_eq!(v["seq"], 0);
    assert!(v["prev_sha256"].is_null());
    assert_eq!(v["read_paths"], json!(["docs", "inbox/2026"]));
    assert_eq!(v["write_paths"], json!(["drafts"]));
    assert_eq!(
        v["egress_hosts"],
        json!(["api.example.org", "*.example.net"])
    );
    assert_eq!(v["human_id"], "ashley");
    assert_eq!(v["public_key_hex"], ashley_pk_hex);

    // Rebuild the signed message from the documented format and verify signature_hex.
    let rebuilt = format!(
        "s3a.agent.limits.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq={}\n\
         prev_sha256=null\n\
         read_paths_sha256={}\n\
         write_paths_sha256={}\n\
         egress_hosts_sha256={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        v["agent_name"].as_str().unwrap(),
        v["agent_id"].as_str().unwrap(),
        v["seq"].as_u64().unwrap(),
        list_hash(&["docs".to_string(), "inbox/2026".to_string()]),
        list_hash(&["drafts".to_string()]),
        list_hash(&["api.example.org".to_string(), "*.example.net".to_string()]),
        "ashley",
        ashley_pk_hex
    );
    let sig_bytes: [u8; 64] = hex::decode(v["signature_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let sig = Signature::from_bytes(&sig_bytes);
    let vk = VerifyingKey::from(&sk);
    vk.verify(rebuilt.as_bytes(), &sig).unwrap();

    let (ok_show, out_show, err_show) = run_cli(&[
        "agent",
        "limits",
        "show",
        "Reader",
        "--json",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_show, "limits show --json failed: {}", err_show);
    assert_no_forbidden_wording(&out_show, "case1 show --json");
    let view: Value = serde_json::from_str(&out_show).unwrap();
    assert_eq!(view["current_seq"], 0);
    assert_eq!(view["current_sha256"], stored_sha);
    assert_eq!(view["current_signature_status"], "verified");
}

#[test]
fn case2_deny_by_default() {
    let guard = TempDirGuard::new("c2");
    let root = &guard.path;
    init_agent(root, "EmptyLimits", "scholar");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs").join("a.txt"), "hello").unwrap();
    fs::create_dir_all(root.join("drafts")).unwrap();

    let (ok_show, out_show, err_show) = run_cli(&[
        "agent",
        "limits",
        "show",
        "EmptyLimits",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_show, "limits show failed: {}", err_show);
    assert_eq!(
        out_show.trim(),
        "No limits recorded for EmptyLimits: every read, write, and egress check is denied."
    );
    assert_no_forbidden_wording(&out_show, "case2 show");

    for args in [
        vec![
            "agent",
            "limits",
            "check",
            "EmptyLimits",
            "--read",
            "docs/a.txt",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "check",
            "EmptyLimits",
            "--write",
            "drafts/x",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "check",
            "EmptyLimits",
            "--egress",
            "api.example.org",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let (ok, out, err) = run_cli(&args);
        assert!(!ok, "expected exit 1 for {:?}", args);
        let combined = format!("{}\n{}", out, err).to_ascii_lowercase();
        assert!(
            combined.contains("no limits recorded"),
            "expected 'no limits recorded', got stdout='{}' stderr='{}'",
            out,
            err
        );
        assert_no_forbidden_wording(&out, "case2 check stdout");
        assert_no_forbidden_wording(&err, "case2 check stderr");
    }

    let view = load_agent_limits(root, "EmptyLimits").unwrap();
    let sandbox = Sandbox::new(root, false).unwrap();
    assert_eq!(
        check_read(&view, &sandbox, "docs/a.txt"),
        Err(LimitDenied::NoLimitsRecorded)
    );
    assert_eq!(
        check_write(&view, &sandbox, "drafts/x"),
        Err(LimitDenied::NoLimitsRecorded)
    );
    assert_eq!(
        check_egress(&view, "api.example.org"),
        Err(LimitDenied::NoLimitsRecorded)
    );
}

#[test]
fn case3_path_semantics() {
    let guard = TempDirGuard::new("c3");
    let root = &guard.path;
    let outside_guard = TempDirGuard::new("c3_outside");
    let outside_file = outside_guard.path.join("outside.txt");
    fs::write(&outside_file, "secret").unwrap();

    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs").join("a.txt"), "doc a").unwrap();
    fs::create_dir_all(root.join("docs-old")).unwrap();
    fs::write(root.join("docs-old").join("b.txt"), "doc b").unwrap();
    fs::create_dir_all(root.join("drafts")).unwrap();

    let profile = non_scholar_profile();
    init_agent(root, "PathAgent", profile);

    let (_key, _pub, pk_hex) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "ashley", &pk_hex).unwrap();

    set_agent_limits(
        root,
        "PathAgent",
        &AgentLimitsInput {
            read_paths: vec!["docs".to_string()],
            write_paths: vec!["drafts".to_string()],
            egress_hosts: vec![],
        },
        "ashley",
        &sk,
    )
    .unwrap();

    let view = load_agent_limits(root, "PathAgent").unwrap();
    let sandbox = Sandbox::new(root, false).unwrap();

    assert!(check_read(&view, &sandbox, "docs/a.txt").is_ok());
    assert!(check_read(&view, &sandbox, "docs/missing.txt").is_err());
    assert!(matches!(
        check_read(&view, &sandbox, "docs-old/b.txt"),
        Err(LimitDenied::OutsideReadPaths(_))
    ));
    assert!(check_read(&view, &sandbox, "docs/../docs-old/b.txt").is_err());
    assert!(check_read(&view, &sandbox, r"docs\..\docs-old\b.txt").is_err());
    assert!(check_read(&view, &sandbox, "../outside.txt").is_err());
    assert!(check_read(&view, &sandbox, outside_file.to_str().unwrap()).is_err());
    assert!(check_read(&view, &sandbox, r"C:\x").is_err());
    assert!(check_read(&view, &sandbox, r"\\server\share").is_err());
    assert!(matches!(
        check_write(&view, &sandbox, "docs/a.txt"),
        Err(LimitDenied::OutsideWritePaths(_))
    ));
    assert!(check_write(&view, &sandbox, "drafts/new.txt").is_ok());

    // CLI parity checks
    let (ok_r, out_r, err_r) = run_cli(&[
        "agent",
        "limits",
        "check",
        "PathAgent",
        "--read",
        "docs/a.txt",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_r, "CLI read docs/a.txt failed: {}", err_r);
    assert!(out_r.contains("inside declared limits"));
    assert_no_forbidden_wording(&out_r, "case3 read ok");

    for bad_read in [
        "docs-old/b.txt",
        "docs/../docs-old/b.txt",
        r"docs\..\docs-old\b.txt",
        "../outside.txt",
        outside_file.to_str().unwrap(),
        r"C:\x",
        r"\\server\share",
    ] {
        let (ok, out, _err) = run_cli(&[
            "agent",
            "limits",
            "check",
            "PathAgent",
            "--read",
            bad_read,
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok, "expected CLI read denial for {}", bad_read);
        assert!(out.contains("denied:") || _err.contains("denied:"));
    }

    let (ok_wd, out_wd, _err_wd) = run_cli(&[
        "agent",
        "limits",
        "check",
        "PathAgent",
        "--write",
        "docs/a.txt",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_wd, "write to read-only path must be denied");
    assert!(out_wd.contains("denied:"));

    let (ok_wn, out_wn, err_wn) = run_cli(&[
        "agent",
        "limits",
        "check",
        "PathAgent",
        "--write",
        "drafts/new.txt",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_wn, "CLI write drafts/new.txt failed: {}", err_wn);
    assert!(out_wn.contains("inside declared limits"));

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_file, root.join("docs").join("link_out.txt")).unwrap();
        assert!(check_read(&view, &sandbox, "docs/link_out.txt").is_err());
    }
}

#[test]
fn case4_egress_semantics() {
    let guard = TempDirGuard::new("c4");
    let root = &guard.path;
    init_agent(root, "NetAgent", "scholar");

    let (_key, _pub, pk_hex) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "ashley", &pk_hex).unwrap();

    set_agent_limits(
        root,
        "NetAgent",
        &AgentLimitsInput {
            read_paths: vec![],
            write_paths: vec![],
            egress_hosts: vec!["api.example.org".to_string(), "*.example.net".to_string()],
        },
        "ashley",
        &sk,
    )
    .unwrap();

    let view = load_agent_limits(root, "NetAgent").unwrap();
    assert!(check_egress(&view, "api.example.org").is_ok());
    assert!(check_egress(&view, "https://api.example.org:443/v1").is_ok());
    assert!(check_egress(&view, "www.example.org").is_err());
    assert!(check_egress(&view, "a.example.net").is_ok());
    // In crates/s3a-harness/src/proxy.rs HostAllowlist::is_allowed (lines 86-95),
    // for pattern "*.example.net", strip_prefix('*') yields ".example.net" and
    // strip_prefix('.') yields "example.net", so bare "example.net" returns true.
    assert!(check_egress(&view, "example.net").is_ok());
    assert!(check_egress(&view, "badexample.net").is_err());
}

#[test]
fn case5_set_refusals_write_nothing() {
    let guard = TempDirGuard::new("c5");
    let root = &guard.path;
    init_agent(root, "StrictAgent", "scholar");
    let agent_path = root.join("agents").join("StrictAgent.s3a");

    let (ashley_key, _ashley_pub, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (bob_key, _bob_pub, _bob_pk) = write_keypair_files(root, "bob", &BOB_SEED);
    let sk_ashley = SigningKey::from_bytes(&ASHLEY_SEED);
    let sk_bob = SigningKey::from_bytes(&BOB_SEED);
    add_human_key(root, "ashley", &ashley_pk).unwrap();

    let sha_before = file_sha256(&agent_path);

    let bad_inputs = vec![
        AgentLimitsInput {
            read_paths: vec![],
            write_paths: vec![],
            egress_hosts: vec!["*".to_string()],
        },
        AgentLimitsInput {
            read_paths: vec![],
            write_paths: vec![],
            egress_hosts: vec!["*example.net".to_string()],
        },
        AgentLimitsInput {
            read_paths: vec![],
            write_paths: vec![],
            egress_hosts: vec!["http://x.org".to_string()],
        },
        AgentLimitsInput {
            read_paths: vec![],
            write_paths: vec![],
            egress_hosts: vec!["x.org:443".to_string()],
        },
        AgentLimitsInput {
            read_paths: vec!["../x".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: vec!["/abs".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: vec![r"a\b".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: vec!["a//b".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: vec!["./a".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: vec!["C:/x".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: vec!["dup".to_string(), "dup".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        AgentLimitsInput {
            read_paths: (0..257).map(|i| format!("p{}", i)).collect(),
            write_paths: vec![],
            egress_hosts: vec![],
        },
    ];

    for bad in &bad_inputs {
        let res = set_agent_limits(root, "StrictAgent", bad, "ashley", &sk_ashley);
        assert!(res.is_err(), "expected refusal for {:?}", bad);
        assert_eq!(file_sha256(&agent_path), sha_before);
    }

    // Unknown JSON field via CLI
    let unknown_file = write_limits_json(
        root,
        "unknown.json",
        &json!({
            "read_paths": ["docs"],
            "write_paths": [],
            "egress_hosts": [],
            "extra": 1
        }),
    );
    let (ok_u, _, _) = run_cli(&[
        "agent",
        "limits",
        "set",
        "StrictAgent",
        "--from",
        unknown_file.to_str().unwrap(),
        "--human",
        "ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_u, "unknown JSON field must be refused");
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Unregistered human
    let valid_input = AgentLimitsInput {
        read_paths: vec!["docs".to_string()],
        write_paths: vec![],
        egress_hosts: vec![],
    };
    assert!(set_agent_limits(root, "StrictAgent", &valid_input, "bob", &sk_bob).is_err());
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Key mismatch (ashley human_id with bob's key)
    let valid_file = write_limits_json(
        root,
        "valid.json",
        &json!({
            "read_paths": ["docs"],
            "write_paths": [],
            "egress_hosts": []
        }),
    );
    let (ok_km, _, _) = run_cli(&[
        "agent",
        "limits",
        "set",
        "StrictAgent",
        "--from",
        valid_file.to_str().unwrap(),
        "--human",
        "ashley",
        "--key",
        bob_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_km, "key mismatch must be refused");
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Set valid v0, then identical repeat must be refused with file unchanged
    set_agent_limits(root, "StrictAgent", &valid_input, "ashley", &sk_ashley).unwrap();
    let sha_v0 = file_sha256(&agent_path);
    assert!(set_agent_limits(root, "StrictAgent", &valid_input, "ashley", &sk_ashley).is_err());
    assert_eq!(file_sha256(&agent_path), sha_v0);
}

#[test]
fn case6_versions() {
    let guard = TempDirGuard::new("c6");
    let root = &guard.path;
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs").join("a.txt"), "a").unwrap();
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::write(root.join("notes").join("b.txt"), "b").unwrap();

    init_agent(root, "Versioned", "scholar");
    let (_key, _pub, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "ashley", &pk).unwrap();

    let e0 = set_agent_limits(
        root,
        "Versioned",
        &AgentLimitsInput {
            read_paths: vec!["docs".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        "ashley",
        &sk,
    )
    .unwrap();
    assert_eq!(e0.seq, 0);

    let e1 = set_agent_limits(
        root,
        "Versioned",
        &AgentLimitsInput {
            read_paths: vec!["notes".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        "ashley",
        &sk,
    )
    .unwrap();
    assert_eq!(e1.seq, 1);

    let agent_path = root.join("agents").join("Versioned.s3a");
    let raw0 = read_document_record(&agent_path, &agent_limits_key(0))
        .unwrap()
        .unwrap();
    assert_eq!(e1.prev_sha256.as_deref(), Some(sha256_hex(&raw0).as_str()));

    let view = load_agent_limits(root, "Versioned").unwrap();
    assert_eq!(view.current_seq, Some(1));
    let sandbox = Sandbox::new(root, false).unwrap();
    assert!(check_read(&view, &sandbox, "notes/b.txt").is_ok());
    assert!(matches!(
        check_read(&view, &sandbox, "docs/a.txt"),
        Err(LimitDenied::OutsideReadPaths(_))
    ));
}

#[test]
fn case7_tampering_fails_closed() {
    // (a) overwrite entry 0 changing one path -> chain breaks at entry 1
    {
        let guard = TempDirGuard::new("c7a");
        let root = &guard.path;
        init_agent(root, "TamperA", "scholar");
        let (ashley_key, _pub, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "ashley", &pk).unwrap();

        set_agent_limits(
            root,
            "TamperA",
            &AgentLimitsInput {
                read_paths: vec!["docs".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            "ashley",
            &sk,
        )
        .unwrap();
        set_agent_limits(
            root,
            "TamperA",
            &AgentLimitsInput {
                read_paths: vec!["notes".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            "ashley",
            &sk,
        )
        .unwrap();

        let agent_path = root.join("agents").join("TamperA.s3a");
        let rec0 = read_document_record(&agent_path, &agent_limits_key(0))
            .unwrap()
            .unwrap();
        let mut v0: Value = serde_json::from_slice(&rec0).unwrap();
        v0["read_paths"] = json!(["tampered"]);
        let msg0 = s3a_harness::agent_limits_message(
            "TamperA",
            v0["agent_id"].as_str().unwrap(),
            0,
            None,
            &["tampered".to_string()],
            &[],
            &[],
            "ashley",
            &pk,
        );
        use ed25519_dalek::Signer;
        v0["signature_hex"] = json!(hex::encode(sk.sign(&msg0).to_bytes()));
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &agent_limits_key(0),
            &serde_json::to_vec(&v0).unwrap(),
        )
        .unwrap();

        let (ok_s, _, _) = run_cli(&[
            "agent",
            "limits",
            "show",
            "TamperA",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        let (ok_c, out_c, _) = run_cli(&[
            "agent",
            "limits",
            "check",
            "TamperA",
            "--read",
            "notes/x",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_c);
        assert!(!out_c.contains("inside"));
        let f = write_limits_json(
            root,
            "next.json",
            &json!({"read_paths": ["x"], "write_paths": [], "egress_hosts": []}),
        );
        let (ok_set, _, _) = run_cli(&[
            "agent",
            "limits",
            "set",
            "TamperA",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_set);
    }

    // (b) entry signed by another human's key carrying first human's public_key_hex
    {
        let guard = TempDirGuard::new("c7b");
        let root = &guard.path;
        init_agent(root, "TamperB", "scholar");
        let (ashley_key, _pub_a, pk_a) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk_a = SigningKey::from_bytes(&ASHLEY_SEED);
        let sk_b = SigningKey::from_bytes(&BOB_SEED);
        add_human_key(root, "ashley", &pk_a).unwrap();

        let e0 = set_agent_limits(
            root,
            "TamperB",
            &AgentLimitsInput {
                read_paths: vec!["docs".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            "ashley",
            &sk_a,
        )
        .unwrap();

        let agent_path = root.join("agents").join("TamperB.s3a");
        let raw0 = read_document_record(&agent_path, &agent_limits_key(0))
            .unwrap()
            .unwrap();
        let prev = sha256_hex(&raw0);
        let msg = s3a_harness::agent_limits_message(
            "TamperB",
            &e0.agent_id,
            1,
            Some(&prev),
            &["notes".to_string()],
            &[],
            &[],
            "ashley",
            &pk_a,
        );
        use ed25519_dalek::Signer;
        let bad_sig = hex::encode(sk_b.sign(&msg).to_bytes());
        let forged = json!({
            "schema": "s3a.agent.limits",
            "version": 1,
            "agent_name": "TamperB",
            "agent_id": e0.agent_id,
            "seq": 1,
            "prev_sha256": prev,
            "read_paths": ["notes"],
            "write_paths": [],
            "egress_hosts": [],
            "human_id": "ashley",
            "public_key_hex": pk_a,
            "registry_key_seq": 0,
            "signature_hex": bad_sig,
            "written_at_ms": 123456
        });
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &agent_limits_key(1),
            &serde_json::to_vec(&forged).unwrap(),
        )
        .unwrap();

        let (ok_s, _, _) = run_cli(&[
            "agent",
            "limits",
            "show",
            "TamperB",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        let (ok_c, out_c, _) = run_cli(&[
            "agent",
            "limits",
            "check",
            "TamperB",
            "--read",
            "notes/x",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_c);
        assert!(!out_c.contains("inside"));
        let f = write_limits_json(
            root,
            "next.json",
            &json!({"read_paths": ["x"], "write_paths": [], "egress_hosts": []}),
        );
        let (ok_set, _, _) = run_cli(&[
            "agent",
            "limits",
            "set",
            "TamperB",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_set);
    }

    // (c) gap in seq
    {
        let guard = TempDirGuard::new("c7c");
        let root = &guard.path;
        init_agent(root, "TamperC", "scholar");
        let (ashley_key, _pub_a, pk_a) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk_a = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "ashley", &pk_a).unwrap();

        let e0 = set_agent_limits(
            root,
            "TamperC",
            &AgentLimitsInput {
                read_paths: vec!["docs".to_string()],
                write_paths: vec![],
                egress_hosts: vec![],
            },
            "ashley",
            &sk_a,
        )
        .unwrap();

        let agent_path = root.join("agents").join("TamperC.s3a");
        let mut gap_val = serde_json::to_value(&e0).unwrap();
        gap_val["seq"] = json!(2);
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &agent_limits_key(2),
            &serde_json::to_vec(&gap_val).unwrap(),
        )
        .unwrap();

        let (ok_s, _, _) = run_cli(&[
            "agent",
            "limits",
            "show",
            "TamperC",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_s);
        let (ok_c, out_c, _) = run_cli(&[
            "agent",
            "limits",
            "check",
            "TamperC",
            "--read",
            "docs/x",
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_c);
        assert!(!out_c.contains("inside"));
        let f = write_limits_json(
            root,
            "next.json",
            &json!({"read_paths": ["x"], "write_paths": [], "egress_hosts": []}),
        );
        let (ok_set, _, _) = run_cli(&[
            "agent",
            "limits",
            "set",
            "TamperC",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ]);
        assert!(!ok_set);
    }
}

#[test]
fn case8_sealed_fails_closed_reads_work() {
    let guard = TempDirGuard::new("c8");
    let root = &guard.path;
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs").join("a.txt"), "hi").unwrap();

    init_agent(root, "SealedAgent", "scholar");
    let (ashley_key, _pub, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "ashley", &pk).unwrap();

    set_agent_limits(
        root,
        "SealedAgent",
        &AgentLimitsInput {
            read_paths: vec!["docs".to_string()],
            write_paths: vec![],
            egress_hosts: vec![],
        },
        "ashley",
        &sk,
    )
    .unwrap();

    let agent_path = root.join("agents").join("SealedAgent.s3a");
    let sealed_tmp = root.join("agents").join("SealedAgent.sealed.tmp");
    seal_archive_v2(&agent_path, &sealed_tmp, &SealOptionsV2::default()).unwrap();
    fs::rename(&sealed_tmp, &agent_path).unwrap();
    let sha_sealed = file_sha256(&agent_path);

    let f = write_limits_json(
        root,
        "next.json",
        &json!({"read_paths": ["notes"], "write_paths": [], "egress_hosts": []}),
    );
    let (ok_set, _, _) = run_cli(&[
        "agent",
        "limits",
        "set",
        "SealedAgent",
        "--from",
        f.to_str().unwrap(),
        "--human",
        "ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_set, "limits set on sealed file must fail");
    assert_eq!(file_sha256(&agent_path), sha_sealed);

    let (ok_show, _, err_show) = run_cli(&[
        "agent",
        "limits",
        "show",
        "SealedAgent",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_show, "limits show on sealed file failed: {}", err_show);

    let (ok_check, out_check, err_check) = run_cli(&[
        "agent",
        "limits",
        "check",
        "SealedAgent",
        "--read",
        "docs/a.txt",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(
        ok_check,
        "limits check on sealed file failed: {}",
        err_check
    );
    assert!(out_check.contains("inside declared limits"));
}

#[test]
fn case9_limits_grant_nothing() {
    let guard = TempDirGuard::new("c9");
    let root = &guard.path;
    init_agent(root, "NoGrant", "scholar");
    let agent_path = root.join("agents").join("NoGrant.s3a");

    let gate = EnforcementGate::new();
    let before_err = gate
        .check(
            "NoGrant",
            "write_draft",
            &json!({"path": "drafts/out.txt"}),
            100,
        )
        .unwrap_err();

    let docs_before: std::collections::BTreeMap<String, Vec<u8>> = list_all_documents(&agent_path)
        .unwrap()
        .into_iter()
        .map(|m| {
            let rec = read_document_record(&agent_path, &m.key).unwrap().unwrap();
            (m.key, rec)
        })
        .collect();
    let mmap_before = MmapReader::open(&agent_path).unwrap();
    let sieve_before = QuerySieve::new(&mmap_before);
    let tile18_before = sieve_before.query_agent_registry(None);
    assert_eq!(tile18_before.len(), 1);
    let mask_before = tile18_before[0].0.allowed_tool_mask;

    let (_key, _pub, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "ashley", &pk).unwrap();

    set_agent_limits(
        root,
        "NoGrant",
        &AgentLimitsInput {
            read_paths: vec!["docs".to_string()],
            write_paths: vec!["drafts".to_string()],
            egress_hosts: vec!["api.example.org".to_string()],
        },
        "ashley",
        &sk,
    )
    .unwrap();

    let after_err = gate
        .check(
            "NoGrant",
            "write_draft",
            &json!({"path": "drafts/out.txt"}),
            101,
        )
        .unwrap_err();
    assert_eq!(before_err, after_err);

    let mmap_after = MmapReader::open(&agent_path).unwrap();
    let sieve_after = QuerySieve::new(&mmap_after);
    let tile18_after = sieve_after.query_agent_registry(None);
    assert_eq!(tile18_after.len(), 1);
    assert_eq!(tile18_after[0].0.allowed_tool_mask, mask_before);

    let docs_after: std::collections::BTreeMap<String, Vec<u8>> = list_all_documents(&agent_path)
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
        vec![&format!("{}000000.v1.json", AGENT_LIMITS_PREFIX)]
    );

    // Runtime source isolation scan
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    let allowed = ["agent_limits.rs", "lib.rs", "main.rs"];
    for p in rs_files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if allowed.contains(&fname) {
            continue;
        }
        let content = fs::read_to_string(&p).unwrap();
        for token in ["agent_limits", "check_egress"] {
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
fn case10_wording() {
    let guard = TempDirGuard::new("c10");
    let root = &guard.path;
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs").join("a.txt"), "a").unwrap();
    init_agent(root, "WordingAgent", "scholar");

    let (ashley_key, _pub, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    add_human_key(root, "ashley", &pk).unwrap();

    let f = write_limits_json(
        root,
        "limits.json",
        &json!({"read_paths": ["docs"], "write_paths": ["drafts"], "egress_hosts": ["api.example.org"]}),
    );
    for args in [
        vec![
            "agent",
            "limits",
            "show",
            "WordingAgent",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "set",
            "WordingAgent",
            "--from",
            f.to_str().unwrap(),
            "--human",
            "ashley",
            "--key",
            ashley_key.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "show",
            "WordingAgent",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "show",
            "WordingAgent",
            "--json",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "check",
            "WordingAgent",
            "--read",
            "docs/a.txt",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "check",
            "WordingAgent",
            "--read",
            "docs-old/b.txt",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "check",
            "WordingAgent",
            "--egress",
            "api.example.org",
            "--root",
            root.to_str().unwrap(),
        ],
        vec![
            "agent",
            "limits",
            "check",
            "WordingAgent",
            "--egress",
            "other.org",
            "--root",
            root.to_str().unwrap(),
        ],
    ] {
        let (_ok, out, err) = run_cli(&args);
        assert_no_forbidden_wording(&out, "case10 stdout");
        assert_no_forbidden_wording(&err, "case10 stderr");
    }
}
