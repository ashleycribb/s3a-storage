use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::{DOC_KIND_CHUNK_MANIFEST, DOC_KIND_JSON};
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, MmapReader, QuerySieve, SealOptionsV2};
use s3a_harness::{
    add_human_key, agent_manifest_key, agent_manifest_message, known_profile_ids,
    load_agent_manifest, parse_profile_id, profile_for, set_agent_charter, set_agent_manifest,
    AgentCharterInput, AGENT_CHARTER_KEY, AGENT_MANIFEST_PREFIX,
};
use s3a_pack_scholar::xapi::hash_iri;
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
        let path = std::env::temp_dir().join(format!("s3a_na07_{}_{}", prefix, unique));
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

fn non_scholar_profile() -> &'static str {
    known_profile_ids()
        .iter()
        .copied()
        .find(|id| id.as_str() != "scholar")
        .expect("at least one non-scholar profile id must exist")
        .as_str()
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

fn caps_sha256(caps: &[String]) -> String {
    let mut buf = String::new();
    for c in caps {
        buf.push_str(c);
        buf.push('\n');
    }
    sha256_hex(buf.as_bytes())
}

#[test]
fn case1_round_trip_defaults() {
    let guard = TempDirGuard::new("c1");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();

    assert!(
        run_cli(&[
            "agent",
            "init",
            "ScholarA",
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    let (ashley_key, _ashley_pub, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "Ashley", &ashley_pk).unwrap();

    let (ok, out, err) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "ScholarA",
        "--profile",
        "scholar",
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "manifest set failed: {}", err);
    assert!(out.contains("ScholarA"));

    let agent_path = root.join("agents").join("ScholarA.s3a");
    let raw = read_document_record(&agent_path, &agent_manifest_key(0))
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_slice(&raw).unwrap();

    let mmap = MmapReader::open(&agent_path).unwrap();
    let tile18 = QuerySieve::new(&mmap).query_agent_registry(None);
    assert_eq!(tile18.len(), 1);
    let rec = &tile18[0].0;

    let stored_xapi = v["xapi_profile_iri"].as_str().unwrap();
    let stored_owl = v["owl_ontology_iri"].as_str().unwrap();
    assert_eq!(hash_iri(stored_xapi), rec.xapi_profile_iri_hash);
    assert_eq!(hash_iri(stored_owl), rec.owl_ontology_iri_hash);

    let expected_caps: Vec<String> = profile_for(parse_profile_id(Some("scholar")).unwrap())
        .declared_capabilities()
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let stored_caps: Vec<String> = v["declared_capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect();
    assert_eq!(stored_caps, expected_caps);
    assert_eq!(v["records_financial_data"], false);
    assert_eq!(v["profile_id"], "scholar");

    let rebuilt = format!(
        "s3a.agent.manifest.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq=0\n\
         prev_sha256=null\n\
         profile_id=scholar\n\
         xapi_profile_iri={}\n\
         owl_ontology_iri={}\n\
         declared_capabilities_sha256={}\n\
         records_financial_data=false\n\
         charter_sha256=null\n\
         publisher_human_id=Ashley\n\
         public_key_hex={}\n",
        v["agent_name"].as_str().unwrap(),
        v["agent_id"].as_str().unwrap(),
        stored_xapi,
        stored_owl,
        caps_sha256(&stored_caps),
        ashley_pk
    );
    let sig_bytes: [u8; 64] = hex::decode(v["signature_hex"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    VerifyingKey::from(&sk)
        .verify(rebuilt.as_bytes(), &Signature::from_bytes(&sig_bytes))
        .unwrap();

    let (ok_s, out_s, err_s) =
        run_cli(&["agent", "manifest", "show", "ScholarA", "--root", root_str]);
    assert!(ok_s, "manifest show failed: {}", err_s);
    assert!(out_s.contains(
        "A manifest describes the agent. Installing or listing it grants no permission."
    ));
}

#[test]
fn case2_overrides() {
    let guard = TempDirGuard::new("c2");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();

    let custom_xapi = "https://example.invalid/xapi/custom";
    let custom_owl = "https://example.invalid/owl/custom";
    assert!(
        run_cli(&[
            "agent",
            "init",
            "ScholarB",
            "--root",
            root_str,
            "--profile",
            "scholar",
            "--xapi-profile-iri",
            custom_xapi,
            "--ontology",
            custom_owl,
        ])
        .0
    );

    let (ashley_key, _, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "Ashley", &ashley_pk).unwrap();

    // Without IRI flags -> refused (defaults don't hash to Tile 18)
    let (ok_def, _, _) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "ScholarB",
        "--profile",
        "scholar",
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(
        !ok_def,
        "default IRIs should be refused for overridden agent"
    );

    // With matching override IRIs -> succeeds
    let entry = set_agent_manifest(
        root,
        "ScholarB",
        "scholar",
        Some(custom_xapi),
        Some(custom_owl),
        "Ashley",
        &sk,
    )
    .unwrap();
    assert_eq!(entry.xapi_profile_iri.as_deref(), Some(custom_xapi));
    assert_eq!(entry.owl_ontology_iri.as_deref(), Some(custom_owl));
}

#[test]
fn case3_non_scholar() {
    let guard = TempDirGuard::new("c3");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();
    let prof = non_scholar_profile();

    assert!(
        run_cli(&[
            "agent",
            "init",
            "NonScholarC",
            "--root",
            root_str,
            "--profile",
            prof
        ])
        .0
    );
    let (ashley_key, _, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "Ashley", &ashley_pk).unwrap();

    // Passing any IRI when Tile 18 holds 0 is refused
    assert!(set_agent_manifest(
        root,
        "NonScholarC",
        prof,
        Some("https://example.invalid/xapi"),
        None,
        "Ashley",
        &sk,
    )
    .is_err());

    let (ok, _, err) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "NonScholarC",
        "--profile",
        prof,
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "non-scholar manifest set failed: {}", err);

    let agent_path = root.join("agents").join("NonScholarC.s3a");
    let raw = read_document_record(&agent_path, &agent_manifest_key(0))
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_slice(&raw).unwrap();
    assert!(v["xapi_profile_iri"].is_null());
    assert!(v["owl_ontology_iri"].is_null());
}

#[test]
fn case4_refusals_write_nothing() {
    let guard = TempDirGuard::new("c4");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();
    let prof = non_scholar_profile();

    assert!(
        run_cli(&[
            "agent",
            "init",
            "StrictM",
            "--root",
            root_str,
            "--profile",
            prof
        ])
        .0
    );
    let agent_path = root.join("agents").join("StrictM.s3a");
    let sha_before = file_sha256(&agent_path);

    let (ashley_key, _, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (bob_key, _, _) = write_keypair_files(root, "bob", &BOB_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    let sk_bob = SigningKey::from_bytes(&BOB_SEED);
    add_human_key(root, "Ashley", &ashley_pk).unwrap();

    // Missing --profile (including on a scholar agent so a default-to-scholar bug is caught)
    assert!(
        run_cli(&[
            "agent",
            "init",
            "StrictScholar",
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    let scholar_path = root.join("agents").join("StrictScholar.s3a");
    let scholar_sha = file_sha256(&scholar_path);
    let (ok_mps, _, _) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "StrictScholar",
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(!ok_mps);
    assert_eq!(file_sha256(&scholar_path), scholar_sha);

    let (ok_mp, _, _) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "StrictM",
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(!ok_mp);
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Unknown --profile
    assert!(
        set_agent_manifest(root, "StrictM", "unknown_prof", None, None, "Ashley", &sk).is_err()
    );
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Wrong profile (--profile scholar on non-scholar agent)
    assert!(set_agent_manifest(root, "StrictM", "scholar", None, None, "Ashley", &sk).is_err());
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Bad IRIs: space, relative, 2049 chars
    assert!(set_agent_manifest(
        root,
        "StrictM",
        prof,
        Some("https://ex.org/has space"),
        None,
        "Ashley",
        &sk
    )
    .is_err());
    assert!(set_agent_manifest(
        root,
        "StrictM",
        prof,
        Some("relative/iri"),
        None,
        "Ashley",
        &sk
    )
    .is_err());
    let long_iri = format!("https://ex.org/{}", "a".repeat(2040));
    assert!(long_iri.len() > 2048);
    assert!(
        set_agent_manifest(root, "StrictM", prof, Some(&long_iri), None, "Ashley", &sk).is_err()
    );
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Unregistered publisher
    assert!(set_agent_manifest(root, "StrictM", prof, None, None, "Bob", &sk_bob).is_err());
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Key mismatch
    let (ok_km, _, _) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "StrictM",
        "--profile",
        prof,
        "--human",
        "Ashley",
        "--key",
        bob_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(!ok_km);
    assert_eq!(file_sha256(&agent_path), sha_before);

    // Valid set, then identical repeat refused
    set_agent_manifest(root, "StrictM", prof, None, None, "Ashley", &sk).unwrap();
    let sha_v0 = file_sha256(&agent_path);
    assert!(set_agent_manifest(root, "StrictM", prof, None, None, "Ashley", &sk).is_err());
    assert_eq!(file_sha256(&agent_path), sha_v0);
}

#[test]
fn case5_tampering_fails_closed() {
    // (a) overwrite manifest 0 changing owl_ontology_iri
    {
        let g = TempDirGuard::new("c5a");
        let root = &g.path;
        let root_str = root.to_str().unwrap();
        assert!(
            run_cli(&[
                "agent",
                "init",
                "T5a",
                "--root",
                root_str,
                "--profile",
                "scholar"
            ])
            .0
        );
        let (_, _, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "Ashley", &pk).unwrap();
        set_agent_manifest(root, "T5a", "scholar", None, None, "Ashley", &sk).unwrap();

        let agent_path = root.join("agents").join("T5a.s3a");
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

        let (ok, _, _) = run_cli(&["agent", "manifest", "show", "T5a", "--root", root_str]);
        assert!(!ok);
    }

    // (b) Bob's signature with Ashley's public_key_hex
    {
        let g = TempDirGuard::new("c5b");
        let root = &g.path;
        let root_str = root.to_str().unwrap();
        assert!(
            run_cli(&[
                "agent",
                "init",
                "T5b",
                "--root",
                root_str,
                "--profile",
                "scholar"
            ])
            .0
        );
        let (_, _, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        let sk_bob = SigningKey::from_bytes(&BOB_SEED);
        add_human_key(root, "Ashley", &pk).unwrap();
        let e0 = set_agent_manifest(root, "T5b", "scholar", None, None, "Ashley", &sk).unwrap();

        let msg = agent_manifest_message(
            "T5b",
            &e0.agent_id,
            0,
            None,
            &e0.profile_id,
            e0.xapi_profile_iri.as_deref(),
            e0.owl_ontology_iri.as_deref(),
            &e0.declared_capabilities,
            e0.records_financial_data,
            e0.charter_sha256.as_deref(),
            "Ashley",
            &pk,
        );
        let agent_path = root.join("agents").join("T5b.s3a");
        let mut v = serde_json::to_value(&e0).unwrap();
        v["signature_hex"] = json!(hex::encode(sk_bob.sign(&msg).to_bytes()));
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &agent_manifest_key(0),
            &serde_json::to_vec(&v).unwrap(),
        )
        .unwrap();

        let (ok, _, _) = run_cli(&["agent", "manifest", "show", "T5b", "--root", root_str]);
        assert!(!ok);
    }

    // (c) gap in seq
    {
        let g = TempDirGuard::new("c5c");
        let root = &g.path;
        let root_str = root.to_str().unwrap();
        assert!(
            run_cli(&[
                "agent",
                "init",
                "T5c",
                "--root",
                root_str,
                "--profile",
                "scholar"
            ])
            .0
        );
        let (_, _, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
        let sk = SigningKey::from_bytes(&ASHLEY_SEED);
        add_human_key(root, "Ashley", &pk).unwrap();
        let e0 = set_agent_manifest(root, "T5c", "scholar", None, None, "Ashley", &sk).unwrap();

        let agent_path = root.join("agents").join("T5c.s3a");
        let mut gap = serde_json::to_value(&e0).unwrap();
        gap["seq"] = json!(2);
        write_document_record_kind(
            &agent_path,
            DOC_KIND_JSON,
            &agent_manifest_key(2),
            &serde_json::to_vec(&gap).unwrap(),
        )
        .unwrap();

        let (ok, _, _) = run_cli(&["agent", "manifest", "show", "T5c", "--root", root_str]);
        assert!(!ok);
    }
}

#[test]
fn case6_sealed_fails_closed_reads_work() {
    let g = TempDirGuard::new("c6");
    let root = &g.path;
    let root_str = root.to_str().unwrap();
    assert!(
        run_cli(&[
            "agent",
            "init",
            "SealedM",
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    let (_, _, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "Ashley", &pk).unwrap();
    set_agent_manifest(root, "SealedM", "scholar", None, None, "Ashley", &sk).unwrap();

    let agent_path = root.join("agents").join("SealedM.s3a");
    let tmp = root.join("agents").join("SealedM.sealed.tmp");
    seal_archive_v2(&agent_path, &tmp, &SealOptionsV2::default()).unwrap();
    fs::rename(&tmp, &agent_path).unwrap();
    let sha_sealed = file_sha256(&agent_path);

    let seal_err = set_agent_manifest(root, "SealedM", "scholar", None, None, "Ashley", &sk)
        .unwrap_err()
        .to_string();
    assert!(
        seal_err.to_ascii_lowercase().contains("seal"),
        "expected sealed refusal, got: {}",
        seal_err
    );
    assert_eq!(file_sha256(&agent_path), sha_sealed);

    let view = load_agent_manifest(root, "SealedM").unwrap();
    assert_eq!(view.current_seq, Some(0));
    let (ok_s, out_s, err_s) =
        run_cli(&["agent", "manifest", "show", "SealedM", "--root", root_str]);
    assert!(ok_s, "show on sealed failed: {}", err_s);
    assert!(out_s.contains("scholar"));
}

#[test]
fn case7_grants_nothing() {
    let g = TempDirGuard::new("c7");
    let root = &g.path;
    let root_str = root.to_str().unwrap();
    assert!(
        run_cli(&[
            "agent",
            "init",
            "CleanM",
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    let agent_path = root.join("agents").join("CleanM.s3a");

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

    let (_, _, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "Ashley", &pk).unwrap();
    set_agent_manifest(root, "CleanM", "scholar", None, None, "Ashley", &sk).unwrap();

    let mmap_after = MmapReader::open(&agent_path).unwrap();
    let tile18_after = QuerySieve::new(&mmap_after).query_agent_registry(None);
    assert_eq!(tile18_after.len(), tile18_before.len());
    assert_eq!(
        tile18_after[0].0.allowed_tool_mask,
        tile18_before[0].0.allowed_tool_mask
    );
    assert_eq!(
        tile18_after[0].0.xapi_profile_iri_hash,
        tile18_before[0].0.xapi_profile_iri_hash
    );
    assert_eq!(
        tile18_after[0].0.owl_ontology_iri_hash,
        tile18_before[0].0.owl_ontology_iri_hash
    );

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
        vec![&format!("{}000000.v1.json", AGENT_MANIFEST_PREFIX)]
    );

    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    let allowed = ["agent_manifest.rs", "lib.rs", "main.rs"];
    for p in rs_files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if allowed.contains(&fname) {
            continue;
        }
        let content = fs::read_to_string(&p).unwrap();
        assert!(
            !content.contains("agent_manifest"),
            "forbidden token 'agent_manifest' found in {}",
            p.display()
        );
    }
}

#[test]
fn case8_different_publisher_is_a_new_version() {
    // publisher_human_id is part of the signed statement. A second registered
    // human attesting the same profile is not an identical repeat.
    let guard = TempDirGuard::new("c8");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();
    let prof = non_scholar_profile();

    assert!(
        run_cli(&[
            "agent",
            "init",
            "Republish",
            "--root",
            root_str,
            "--profile",
            prof
        ])
        .0
    );
    let (ashley_key, _, ashley_pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let (_bob_key, _, bob_pk) = write_keypair_files(root, "bob", &BOB_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    let sk_bob = SigningKey::from_bytes(&BOB_SEED);
    add_human_key(root, "Ashley", &ashley_pk).unwrap();
    add_human_key(root, "Bob", &bob_pk).unwrap();

    let first = set_agent_manifest(root, "Republish", prof, None, None, "Ashley", &sk).unwrap();
    assert_eq!(first.seq, 0);
    assert_eq!(first.publisher_human_id, "Ashley");

    let agent_path = root.join("agents").join("Republish.s3a");
    let raw0 = read_document_record(&agent_path, &agent_manifest_key(0))
        .unwrap()
        .unwrap();
    let sha0 = sha256_hex(&raw0);

    let second = set_agent_manifest(root, "Republish", prof, None, None, "Bob", &sk_bob)
        .expect("a different publisher is a new manifest version");
    assert_eq!(second.seq, 1);
    assert_eq!(second.publisher_human_id, "Bob");
    assert_eq!(second.public_key_hex, bob_pk);
    assert_eq!(second.prev_sha256.as_deref(), Some(sha0.as_str()));
    assert_eq!(second.profile_id, first.profile_id);
    assert_eq!(second.xapi_profile_iri, first.xapi_profile_iri);
    assert_eq!(second.owl_ontology_iri, first.owl_ontology_iri);

    let raw0_after = read_document_record(&agent_path, &agent_manifest_key(0))
        .unwrap()
        .unwrap();
    assert_eq!(raw0_after, raw0, "seq 0 bytes must stay unchanged");
    let raw1 = read_document_record(&agent_path, &agent_manifest_key(1))
        .unwrap()
        .expect("seq 1 must be stored");
    let v1: Value = serde_json::from_slice(&raw1).unwrap();
    assert_eq!(v1["publisher_human_id"], "Bob");
    assert_eq!(v1["prev_sha256"], sha0);
    assert!(v1["xapi_profile_iri"].is_null());
    assert!(v1["owl_ontology_iri"].is_null());

    let view = load_agent_manifest(root, "Republish").unwrap();
    assert_eq!(view.history.len(), 2);
    assert_eq!(view.current_seq, Some(1));
    assert_eq!(view.current_signature_status.as_deref(), Some("verified"));
    assert!(view.matches_tile18);
    assert_eq!(
        view.current.as_ref().map(|e| e.publisher_human_id.as_str()),
        Some("Bob")
    );

    // The original publisher repeating the same statement is still refused.
    let sha_after = file_sha256(&agent_path);
    assert!(set_agent_manifest(root, "Republish", prof, None, None, "Bob", &sk_bob).is_err());
    assert_eq!(file_sha256(&agent_path), sha_after);

    let (ok, _, err) = run_cli(&[
        "agent",
        "manifest",
        "set",
        "Republish",
        "--profile",
        prof,
        "--human",
        "Ashley",
        "--key",
        ashley_key.to_str().unwrap(),
        "--root",
        root_str,
    ]);
    assert!(ok, "Ashley re-attesting after Bob must be seq 2: {}", err);
}

#[test]
fn case9_unreadable_charter_fails_closed() {
    let guard = TempDirGuard::new("c9");
    let root = &guard.path;
    let root_str = root.to_str().unwrap();

    assert!(
        run_cli(&[
            "agent",
            "init",
            "CharterM",
            "--root",
            root_str,
            "--profile",
            "scholar"
        ])
        .0
    );
    let (_, _, pk) = write_keypair_files(root, "ashley", &ASHLEY_SEED);
    let sk = SigningKey::from_bytes(&ASHLEY_SEED);
    add_human_key(root, "Ashley", &pk).unwrap();
    let entry = set_agent_manifest(root, "CharterM", "scholar", None, None, "Ashley", &sk).unwrap();
    assert!(entry.charter_sha256.is_none());

    let before = load_agent_manifest(root, "CharterM").unwrap();
    assert!(before.charter_current);
    assert!(before
        .current
        .as_ref()
        .and_then(|e| e.charter_sha256.as_ref())
        .is_none());

    set_agent_charter(
        root,
        "CharterM",
        &AgentCharterInput {
            principal: "Ashley".to_string(),
            job_description: "Read the corpus".to_string(),
            prime_directive: "Cite sources".to_string(),
            goals: vec!["Read".to_string()],
            skills: vec!["reading".to_string()],
            tools: vec!["read_file".to_string()],
        },
        None,
        false,
    )
    .unwrap();

    let agent_path = root.join("agents").join("CharterM.s3a");
    let charter_bytes = read_document_record(&agent_path, AGENT_CHARTER_KEY)
        .unwrap()
        .unwrap();
    let with_charter = load_agent_manifest(root, "CharterM").unwrap();
    assert!(
        !with_charter.charter_current,
        "a charter written after the manifest is not the pinned null charter"
    );
    assert_ne!(Some(sha256_hex(&charter_bytes)), entry.charter_sha256);

    // A chunk manifest that parses during listing but whose chunk is missing.
    // `read_document_record` returns Err. Missing charter is Ok(None); this
    // read error must not be treated as "no charter" (which would flip
    // charter_current back to true).
    let broken_charter = serde_json::json!({
        "v": 1,
        "key": AGENT_CHARTER_KEY,
        "kind": DOC_KIND_JSON,
        "total_bytes": 1,
        "sha256": "ab".repeat(32),
        "chunk_count": 1,
    });
    write_document_record_kind(
        &agent_path,
        DOC_KIND_CHUNK_MANIFEST,
        AGENT_CHARTER_KEY,
        &serde_json::to_vec(&broken_charter).unwrap(),
    )
    .unwrap();

    let loaded = load_agent_manifest(root, "CharterM");
    let load_err = match loaded {
        Ok(view) => panic!(
            "unreadable charter must fail the manifest read, charter_current={}",
            view.charter_current
        ),
        Err(e) => e.to_string(),
    };
    assert!(
        load_err.to_ascii_lowercase().contains("charter")
            || load_err.to_ascii_lowercase().contains("chunk"),
        "error should name the charter read failure, got: {}",
        load_err
    );

    let (ok, out, err) = run_cli(&["agent", "manifest", "show", "CharterM", "--root", root_str]);
    assert!(
        !ok,
        "show must fail closed when the charter cannot be read: stdout={out} stderr={err}"
    );
    assert!(
        !out.contains("Charter current"),
        "show must not print the manifest when charter bytes cannot be read: {out}"
    );
    assert!(
        !out.contains("scholar"),
        "show must not print stored manifest text on failure: {out}"
    );
}
