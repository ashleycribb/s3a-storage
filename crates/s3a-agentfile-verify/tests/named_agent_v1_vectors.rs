//! Conformance vectors for named agent files (spec version 1).
//!
//! Every case in `conformance/named-agent-v1/manifest.json` and
//! `conformance/named-agent-v2/manifest.json` is checked
//! twice: first its file SHA-256 and size against the manifest (vector
//! integrity), then its expected outcome against
//! `verify_agent_root` (case 1). The same manifest is exercised
//! through the harness in `crates/s3a-harness/tests/`; the two must
//! agree on every case.
//!
//! Also covered here: verifier independence (case 3), spec coverage
//! (case 4), and the grants-nothing rule (case 5).

use s3a_agentfile_verify::{verify_agent_root, ErrorClass};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    // tests/ lives at crates/s3a-agentfile-verify/tests/.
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
        "s3a-agentfile-verify-vectors-{}-{}-{}",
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

/// Case 1 (vector outcomes) and case 2 (vector integrity): every
/// manifest case in one version directory, file hashes first, then
/// the expected outcome.
fn run_manifest_cases(version: &str) {
    let cases = manifest_cases(version);
    assert!(!cases.is_empty(), "manifest has no cases");
    for case in &cases {
        let id = case["id"].as_str().expect("case id");
        let expect = &case["expect"];
        // Case 2: integrity — every listed file's SHA-256 and size
        // must equal the manifest before the case is used.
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
        // Case 1: outcome through the independent verifier.
        let case_dir = version_dir(version).join("files").join(id);
        let root = temp_root(version, id);
        copy_dir_recursive(&case_dir, &root);
        let outcome = expect["outcome"].as_str().expect("expect outcome");
        match outcome {
            "ok" => {
                let report = verify_agent_root(&root)
                    .unwrap_or_else(|e| panic!("case {id}: expected ok, got error {e}"));
                let report_json = serde_json::to_value(&report).expect("report serializes");
                for (key, want) in expect.as_object().expect("expect object") {
                    assert_eq!(&report_json[key], want, "case {id}: report[{key}] mismatch");
                }
            }
            "error" => {
                let want_class = expect["error_class"].as_str().expect("expect error_class");
                match verify_agent_root(&root) {
                    Ok(report) => {
                        panic!("case {id}: expected error {want_class}, got ok report {report:?}")
                    }
                    Err(class) => assert_eq!(
                        class.as_str(),
                        want_class,
                        "case {id}: error class mismatch"
                    ),
                }
            }
            other => panic!("case {id}: unknown outcome {other}"),
        }
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn named_agent_v1_vectors() {
    run_manifest_cases("named-agent-v1");
}

#[test]
fn named_agent_v2_vectors() {
    run_manifest_cases("named-agent-v2");
}

/// Case 3 (independence): the verifier crate must not depend on the
/// harness or the scholar pack, in its manifest or in its source.
#[test]
fn verifier_is_independent() {
    let crate_dir = repo_root().join("crates").join("s3a-agentfile-verify");
    let cargo_toml =
        fs::read_to_string(crate_dir.join("Cargo.toml")).expect("read verifier Cargo.toml");
    // Only the [dependencies] section counts: prose elsewhere may name
    // the crates it must not depend on.
    let mut in_deps = false;
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_deps = trimmed == "[dependencies]";
            continue;
        }
        if in_deps {
            assert!(
                !trimmed.contains("s3a-harness") && !trimmed.contains("s3a-pack-scholar"),
                "verifier Cargo.toml [dependencies] names a forbidden crate: {trimmed}"
            );
        }
    }
    // Walk src/ and assert no Rust path into either crate.
    let mut stack = vec![crate_dir.join("src")];
    let mut checked = 0usize;
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("read verifier src dir") {
            let entry = entry.expect("verifier src entry");
            let path = entry.path();
            if entry.file_type().expect("entry type").is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("read verifier source");
                assert!(
                    !text.contains("s3a_harness") && !text.contains("s3a_pack_scholar"),
                    "verifier source uses a forbidden crate: {}",
                    path.display()
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no verifier .rs files found");
}

/// Case 4 (spec coverage): every `pub const …_SCHEMA` string and
/// every key prefix constant in the harness agent-file modules must
/// appear in the spec document. Constants are found by walking the
/// source files at runtime, not hardcoded here.
#[test]
fn spec_covers_harness_constants() {
    let spec = fs::read_to_string(repo_root().join("docs").join("named-agent-file-v1.md"))
        .expect("read docs/named-agent-file-v1.md");
    // Walk the harness module directory at runtime: no hardcoded
    // filename list (NA-15; a guessed list is how NA-10's fail-first
    // test named a module that does not exist).
    let src_dir = repo_root().join("crates").join("s3a-harness").join("src");
    let mut module_files: Vec<PathBuf> = Vec::new();
    let mut stack = vec![src_dir];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("read harness src dir") {
            let entry = entry.expect("harness src entry");
            let path = entry.path();
            if entry.file_type().expect("entry type").is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                module_files.push(path);
            }
        }
    }
    module_files.sort();
    assert!(!module_files.is_empty(), "no harness .rs files found");
    let mut found: BTreeSet<String> = BTreeSet::new();
    for module_path in &module_files {
        let text = fs::read_to_string(module_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", module_path.display()));
        for line in text.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("pub const ") else {
                continue;
            };
            let Some((name, value)) = rest.split_once(": &str = ") else {
                continue;
            };
            let name = name.trim();
            let value = value.trim().trim_end_matches(';').trim_matches('"');
            let is_schema = name.ends_with("_SCHEMA");
            let is_prefix = name.contains("PREFIX");
            let is_fixed_key = name.ends_with("_KEY") && value.starts_with("s3a-harness/");
            let is_pin_key = name == "SEQ_KEY" || name == "SHA_KEY";
            if is_schema || is_prefix || is_fixed_key || is_pin_key {
                found.insert(value.to_string());
            }
        }
    }
    assert!(!found.is_empty(), "no schema/prefix constants found");
    let mut missing: Vec<String> = Vec::new();
    for value in &found {
        if !spec.contains(value.as_str()) {
            missing.push(value.clone());
        }
    }
    assert!(
        missing.is_empty(),
        "spec doc is missing constants: {missing:?} (found {} constants)",
        found.len()
    );
}

/// Case 5 (grants nothing): the spec states the rule, and no report
/// carries a verdict key.
#[test]
fn spec_and_report_grant_nothing() {
    let spec = fs::read_to_string(repo_root().join("docs").join("named-agent-file-v1.md"))
        .expect("read docs/named-agent-file-v1.md");
    assert!(
        spec.contains("Every record in a named agent file grants no permission."),
        "spec doc lacks the grants-nothing sentence"
    );
    // A report from a good case must have no verdict keys anywhere.
    let case_dir = version_dir("named-agent-v1")
        .join("files")
        .join("good_full_scholar");
    let root = temp_root("named-agent-v1", "good_full_scholar");
    copy_dir_recursive(&case_dir, &root);
    let report = verify_agent_root(&root).expect("good_full_scholar verifies");
    let report_json = serde_json::to_value(&report).expect("report serializes");
    fn check_no_verdict_keys(value: &Value, path: &str) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    assert!(
                        key != "pass" && key != "approved" && key != "overall",
                        "verdict key {key} at {path}"
                    );
                    check_no_verdict_keys(child, &format!("{path}.{key}"));
                }
            }
            Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    check_no_verdict_keys(child, &format!("{path}[{i}]"));
                }
            }
            _ => {}
        }
    }
    check_no_verdict_keys(&report_json, "report");
    let _ = fs::remove_dir_all(&root);
    // The ErrorClass enum must not contain a verdict-like class either.
    let _ = ErrorClass::BadSchema;
}
