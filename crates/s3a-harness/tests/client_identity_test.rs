use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::{seal_archive_v2, SealOptionsV2, DEFAULT_SEAL_K, DEFAULT_SEAL_M};
use s3a_harness::{
    add_human_key, client_identity_path, known_profile_ids, load_client_identity, profile_for,
    set_client_identity, ClientIdentityInput,
};
use sha2::{Digest, Sha256};

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

fn temp_root(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("s3a_na01_{}_{}_{}", tag, std::process::id(), nanos));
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
    let root = temp_root("c1");
    let root_str = root.to_str().unwrap();

    // Empty root show
    let (ok0, out0, err0) = run_cli(&["client", "show", "--root", root_str]);
    assert!(ok0, "empty show failed: {}", err0);
    assert!(
        out0.contains("No client identity recorded"),
        "got: {}",
        out0
    );

    let (ok0j, out0j, err0j) = run_cli(&["client", "show", "--json", "--root", root_str]);
    assert!(ok0j, "empty show --json failed: {}", err0j);
    let v0: serde_json::Value = serde_json::from_str(&out0j).unwrap();
    assert!(v0["current"].is_null());
    assert!(v0["current_seq"].is_null());
    assert!(v0["current_sha256"].is_null());
    assert_eq!(v0["history"].as_array().unwrap().len(), 0);

    let (ok, stdout, stderr) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-number",
        "P-0001",
        "--root",
        root_str,
    ]);
    assert!(ok, "client set failed: {}", stderr);
    assert!(
        stdout.contains("seq 0") || stdout.contains("0"),
        "stdout: {}",
        stdout
    );

    let id_path = client_identity_path(&root);
    assert!(id_path.exists(), "identity.s3a missing");

    let docs = list_all_documents(&id_path).unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].key, "s3a-harness/client/identity/000000.v1.json");

    let raw = read_document_record(&id_path, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .expect("entry 0 missing");
    let entry_json: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(entry_json["schema"], "s3a.harness.client");
    assert_eq!(entry_json["version"], 1);
    assert_eq!(entry_json["seq"], 0);
    assert!(entry_json["prev_sha256"].is_null());
    assert_eq!(entry_json["client_name"], "Fixture Roofing Co");
    assert_eq!(entry_json["project_number"], "P-0001");
    assert!(entry_json["project_name"].is_null());

    let expected_sha = sha256_bytes(&raw);
    let (ok_j, out_j, err_j) = run_cli(&["client", "show", "--json", "--root", root_str]);
    assert!(ok_j, "show --json failed: {}", err_j);
    let view_json: serde_json::Value = serde_json::from_str(&out_j).unwrap();
    assert_eq!(view_json["current"]["client_name"], "Fixture Roofing Co");
    assert_eq!(view_json["current"]["project_number"], "P-0001");
    assert!(view_json["current"]["project_name"].is_null());
    assert_eq!(view_json["current_seq"], 0);
    assert_eq!(view_json["current_sha256"], expected_sha);
    assert_eq!(view_json["history"].as_array().unwrap().len(), 1);

    let (ok_t, out_t, err_t) = run_cli(&["client", "show", "--root", root_str]);
    assert!(ok_t, "show failed: {}", err_t);
    assert!(out_t.contains("Client: Fixture Roofing Co"));
    assert!(out_t.contains("Project number: P-0001"));
    assert!(out_t.contains("Project name: (none recorded)"));
    assert!(out_t.contains(&format!("Identity entry: seq 0, sha256 {}", expected_sha)));
    assert!(out_t.contains("History: 1 entries"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case2_history_not_overwrite() {
    let root = temp_root("c2");
    let root_str = root.to_str().unwrap();

    let (ok1, _, err1) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-number",
        "P-0001",
        "--root",
        root_str,
    ]);
    assert!(ok1, "{}", err1);

    let id_path = client_identity_path(&root);
    let raw0 = read_document_record(&id_path, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .unwrap();
    let sha0 = sha256_bytes(&raw0);

    let (ok2, _, err2) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-number",
        "P-0001",
        "--project-name",
        "Fixture Spring Build",
        "--root",
        root_str,
    ]);
    assert!(ok2, "{}", err2);

    let raw0_after = read_document_record(&id_path, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .unwrap();
    assert_eq!(raw0, raw0_after, "entry 0 was overwritten");

    let raw1 = read_document_record(&id_path, "s3a-harness/client/identity/000001.v1.json")
        .unwrap()
        .expect("entry 1 missing");
    let j1: serde_json::Value = serde_json::from_slice(&raw1).unwrap();
    assert_eq!(j1["seq"], 1);
    assert_eq!(j1["prev_sha256"], sha0);
    assert_eq!(j1["project_name"], "Fixture Spring Build");

    let (ok_s, out_s, _) = run_cli(&["client", "show", "--root", root_str]);
    assert!(ok_s);
    assert!(out_s.contains("Project name: Fixture Spring Build"));
    assert!(out_s.contains("seq 1,"));
    assert!(out_s.contains("History: 2 entries"));

    let (ok_j, out_j, _) = run_cli(&["client", "show", "--json", "--root", root_str]);
    assert!(ok_j);
    let vj: serde_json::Value = serde_json::from_str(&out_j).unwrap();
    assert_eq!(vj["current_seq"], 1);
    assert_eq!(vj["current"]["project_name"], "Fixture Spring Build");
    assert_eq!(vj["history"].as_array().unwrap().len(), 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case3_refusals_write_nothing() {
    // Fresh root refusals must create nothing
    let fresh = temp_root("c3_fresh");
    let fresh_str = fresh.to_str().unwrap();
    let long_201 = "a".repeat(201);
    let long_65 = "P".repeat(65);

    let bad_fresh_cases: Vec<Vec<&str>> = vec![
        vec![
            "client",
            "set",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            " Fixture",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture ",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture\nCo",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture\tCo",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            &long_201,
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-number",
            "../x",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-number",
            ".hidden",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-number",
            "/abs",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-number",
            "has space",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-number",
            &long_65,
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-name",
            "Bad\tName",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-name",
            " Leading",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "Fixture Roofing Co",
            "--project-number",
            "P-0001",
            "--email",
            "x@y",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "A",
            "--name",
            "B",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
        vec![
            "client",
            "set",
            "--name",
            "--project-number",
            "P-0001",
            "--root",
            fresh_str,
        ],
    ];

    for args in &bad_fresh_cases {
        let (ok, _, _) = run_cli(args);
        assert!(!ok, "expected refusal for {:?}", args);
        assert!(
            !client_identity_path(&fresh).exists(),
            "refusal created file for {:?}",
            args
        );
    }

    // Existing file: repeat of current values must refuse and leave bytes unchanged
    let (ok, _, err) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-number",
        "P-0001",
        "--root",
        fresh_str,
    ]);
    assert!(ok, "{}", err);
    let before_sha = file_sha256(&client_identity_path(&fresh));

    let (ok_dup, _, _) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-number",
        "P-0001",
        "--root",
        fresh_str,
    ]);
    assert!(!ok_dup, "exact repeat should be refused");
    assert_eq!(before_sha, file_sha256(&client_identity_path(&fresh)));

    let _ = fs::remove_dir_all(&fresh);
}

#[test]
fn case4_tampering_fails_closed() {
    // (a) overwrite entry 0 changing only client_name (breaks chain at entry 1)
    let r_a = temp_root("c4a");
    let r_a_str = r_a.to_str().unwrap();
    set_client_identity(
        &r_a,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: None,
        },
    )
    .unwrap();
    set_client_identity(
        &r_a,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: Some("Fixture Spring Build".to_string()),
        },
    )
    .unwrap();
    let p_a = client_identity_path(&r_a);
    let raw0 = read_document_record(&p_a, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .unwrap();
    let tampered0 = String::from_utf8(raw0)
        .unwrap()
        .replace("Fixture Roofing Co", "Tampered Roofing X");
    write_document_record_kind(
        &p_a,
        DOC_KIND_JSON,
        "s3a-harness/client/identity/000000.v1.json",
        tampered0.as_bytes(),
    )
    .unwrap();
    assert!(load_client_identity(&r_a).is_err());
    let sha_a = file_sha256(&p_a);
    let (ok_show, out_show, _) = run_cli(&["client", "show", "--root", r_a_str]);
    assert!(!ok_show);
    assert!(!out_show.contains("Fixture Roofing Co"));
    let (ok_set, _, _) = run_cli(&[
        "client",
        "set",
        "--name",
        "Another",
        "--project-number",
        "P-0002",
        "--root",
        r_a_str,
    ]);
    assert!(!ok_set);
    assert_eq!(sha_a, file_sha256(&p_a));
    let _ = fs::remove_dir_all(&r_a);

    // (b) gap: entry 000003 when only 000000 exists
    let r_b = temp_root("c4b");
    let r_b_str = r_b.to_str().unwrap();
    set_client_identity(
        &r_b,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: None,
        },
    )
    .unwrap();
    let p_b = client_identity_path(&r_b);
    let raw0_b = read_document_record(&p_b, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .unwrap();
    let gap_entry = serde_json::json!({
        "schema": "s3a.harness.client",
        "version": 1,
        "seq": 3,
        "prev_sha256": sha256_bytes(&raw0_b),
        "client_name": "Fixture Roofing Co",
        "project_number": "P-0002",
        "project_name": null,
        "written_at_ms": 1u64
    });
    write_document_record_kind(
        &p_b,
        DOC_KIND_JSON,
        "s3a-harness/client/identity/000003.v1.json",
        serde_json::to_vec(&gap_entry).unwrap().as_slice(),
    )
    .unwrap();
    assert!(load_client_identity(&r_b).is_err());
    let (ok_sb, out_sb, _) = run_cli(&["client", "show", "--root", r_b_str]);
    assert!(!ok_sb);
    assert!(!out_sb.contains("Fixture Roofing Co"));
    let _ = fs::remove_dir_all(&r_b);

    // (c) wrong schema on next entry
    let r_c = temp_root("c4c");
    set_client_identity(
        &r_c,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: None,
        },
    )
    .unwrap();
    let p_c = client_identity_path(&r_c);
    let raw0_c = read_document_record(&p_c, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .unwrap();
    let bad_schema = serde_json::json!({
        "schema": "s3a.wrong.schema",
        "version": 1,
        "seq": 1,
        "prev_sha256": sha256_bytes(&raw0_c),
        "client_name": "Fixture Roofing Co",
        "project_number": "P-0002",
        "project_name": null,
        "written_at_ms": 1u64
    });
    write_document_record_kind(
        &p_c,
        DOC_KIND_JSON,
        "s3a-harness/client/identity/000001.v1.json",
        serde_json::to_vec(&bad_schema).unwrap().as_slice(),
    )
    .unwrap();
    assert!(load_client_identity(&r_c).is_err());
    let _ = fs::remove_dir_all(&r_c);

    // (d) junk bytes
    let r_d = temp_root("c4d");
    let p_d = client_identity_path(&r_d);
    fs::create_dir_all(p_d.parent().unwrap()).unwrap();
    fs::write(&p_d, b"not an s3a archive at all").unwrap();
    assert!(load_client_identity(&r_d).is_err());
    let (ok_sd, _, _) = run_cli(&["client", "show", "--root", r_d.to_str().unwrap()]);
    assert!(!ok_sd);
    let _ = fs::remove_dir_all(&r_d);
}

#[test]
fn case5_sealed_file_fails_closed_reads_work() {
    let root = temp_root("c5");
    let root_str = root.to_str().unwrap();

    set_client_identity(
        &root,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: None,
        },
    )
    .unwrap();

    let id_path = client_identity_path(&root);
    let sealed_tmp = root.join("client").join("identity.sealed.tmp");
    let opts = SealOptionsV2 {
        enable_parity: true,
        k: DEFAULT_SEAL_K,
        m: DEFAULT_SEAL_M,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: true,
        embed_spec: false,
        title: Some("S3A Client Identity".to_string()),
        creator: Some("s3a-harness".to_string()),
        record_roots: true,
        about: true,
    };
    seal_archive_v2(&id_path, &sealed_tmp, &opts).unwrap();
    fs::rename(&sealed_tmp, &id_path).unwrap();

    let sealed_sha = file_sha256(&id_path);
    let (ok_set, _, err_set) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-number",
        "P-0002",
        "--root",
        root_str,
    ]);
    assert!(!ok_set, "set on sealed file must fail");
    assert!(
        err_set.to_lowercase().contains("sealed"),
        "expected sealed error message, got: {}",
        err_set
    );
    assert_eq!(sealed_sha, file_sha256(&id_path));

    let (ok_show, out_show, err_show) = run_cli(&["client", "show", "--root", root_str]);
    assert!(ok_show, "show on sealed file failed: {}", err_show);
    assert!(out_show.contains("Client: Fixture Roofing Co"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case6_grants_nothing_and_no_unapproved_references() {
    let root = temp_root("c6");
    let root_str = root.to_str().unwrap();

    let non_scholar_id = known_profile_ids()
        .iter()
        .copied()
        .find(|id| profile_for(*id).tool_name_map().is_empty())
        .expect("expected a non-scholar profile id");

    let (ok_init, _, err_init) = run_cli(&[
        "agent",
        "init",
        "ResearchAssistant",
        "--profile",
        non_scholar_id.as_str(),
        "--root",
        root_str,
    ]);
    assert!(ok_init, "agent init failed: {}", err_init);

    let pk = "1".repeat(64);
    let mut sk_bytes = [7u8; 32];
    let signing = ed25519_dalek::SigningKey::from_bytes(&sk_bytes);
    let pk_hex = hex::encode(signing.verifying_key().to_bytes());
    let _ = pk;
    sk_bytes.fill(0);
    add_human_key(&root, "reviewer-1", &pk_hex).unwrap();

    let agent_file = root.join("agents").join("ResearchAssistant.s3a");
    let humans_file = root.join("humans").join("registry.s3a");
    let agent_sha_before = file_sha256(&agent_file);
    let humans_sha_before = file_sha256(&humans_file);
    let (ok_list1, list1, _) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(ok_list1);

    set_client_identity(
        &root,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: None,
        },
    )
    .unwrap();
    set_client_identity(
        &root,
        &ClientIdentityInput {
            client_name: "Fixture Roofing Co".to_string(),
            project_number: Some("P-0001".to_string()),
            project_name: Some("Fixture Spring Build".to_string()),
        },
    )
    .unwrap();

    assert_eq!(agent_sha_before, file_sha256(&agent_file));
    assert_eq!(humans_sha_before, file_sha256(&humans_file));
    let (ok_list2, list2, _) = run_cli(&["agent", "list", "--root", root_str]);
    assert!(ok_list2);
    assert_eq!(list1, list2);

    // Walk every .rs file under src/ at runtime
    let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut rs_files = Vec::new();
    collect_rs_files(&src_dir, &mut rs_files);
    for f in rs_files {
        let name = f.file_name().unwrap().to_string_lossy();
        if matches!(name.as_ref(), "client_identity.rs" | "lib.rs" | "main.rs") {
            continue;
        }
        let body = fs::read_to_string(&f).unwrap();
        assert!(
            !body.contains("client_identity") && !body.contains("client/identity.s3a"),
            "unexpected client_identity reference in {}",
            f.display()
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case7_no_profile_needed_and_nothing_outside_client_dir() {
    let root = temp_root("c7");
    let root_str = root.to_str().unwrap();

    let (ok, _, err) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-name",
        "Fixture Spring Build",
        "--root",
        root_str,
    ]);
    assert!(ok, "{}", err);

    let top_entries: Vec<String> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(top_entries, vec!["client".to_string()]);

    let client_entries: Vec<String> = fs::read_dir(root.join("client"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(client_entries, vec!["identity.s3a".to_string()]);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn case8_absent_values_are_null_not_invented() {
    let root = temp_root("c8");
    let root_str = root.to_str().unwrap();

    let (ok, _, err) = run_cli(&[
        "client",
        "set",
        "--name",
        "Fixture Roofing Co",
        "--project-name",
        "Fixture Spring Build",
        "--root",
        root_str,
    ]);
    assert!(ok, "{}", err);

    let id_path = client_identity_path(&root);
    let raw = read_document_record(&id_path, "s3a-harness/client/identity/000000.v1.json")
        .unwrap()
        .unwrap();
    let text = String::from_utf8(raw.clone()).unwrap();
    assert!(
        !text.contains(r#""project_number":"""#),
        "empty string stored: {}",
        text
    );
    let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert!(v["project_number"].is_null());
    assert_eq!(v["project_name"], "Fixture Spring Build");

    let (ok_s, out_s, _) = run_cli(&["client", "show", "--root", root_str]);
    assert!(ok_s);
    assert!(out_s.contains("Project number: (none recorded)"));
    assert!(out_s.contains("Project name: Fixture Spring Build"));

    let _ = fs::remove_dir_all(&root);
}
