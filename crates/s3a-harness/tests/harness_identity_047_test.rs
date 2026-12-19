//! Prompt 047 acceptance tests: the harness identity is domain-neutral.
//! The MCP server reports `s3a-harness` for every profile, the sandbox's
//! default database file is `harness.s3a`, and the crate description no
//! longer calls the harness a research-agent harness. Clean breaking rename:
//! no alias server name and no fallback to the old file name.
//!
//! PROPOSED NAMES (need Ashley's pick before this prompt runs):
//! `s3a-harness`, `harness.s3a`, and the description string below.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/harness_identity_047_test.rs`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use s3a_harness::{known_profile_ids, profile_for, Sandbox};
use serde_json::{json, Value};
use tempfile::tempdir;

const SERVER_NAME: &str = "s3a-harness";
const DEFAULT_DB_FILE: &str = "harness.s3a";
const DESCRIPTION: &str =
    "Profile-based agent harness and Model Context Protocol (MCP) server for S3A";

fn old_server_name() -> &'static str {
    concat!("s3a-academic", "-harness")
}

fn old_db_file() -> &'static str {
    concat!("scholar", "_lab.s3a")
}

fn run_mcp(profile: &str, root: &Path, requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_s3a-harness"))
        .args([
            "mcp",
            "--profile",
            profile,
            "--root",
            root.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn s3a-harness mcp");
    let mut stdin = child.stdin.take().unwrap();
    let payload: String = requests
        .iter()
        .map(|r| format!("{}\n", serde_json::to_string(r).unwrap()))
        .collect();
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(payload.as_bytes());
    });
    let out = child.wait_with_output().expect("wait");
    w.join().unwrap();
    assert!(
        out.status.success(),
        "{profile}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn initialize() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2024-11-05",
        "capabilities": {},
        "clientInfo": {"name": "test-047", "version": "0"}
    }})
}

#[test]
fn case1_every_profile_reports_the_neutral_server_name() {
    for id in known_profile_ids() {
        let p = profile_for(*id).id().as_str();
        let root = tempdir().unwrap();
        let lines = run_mcp(p, root.path(), &[initialize()]);
        let init = lines
            .iter()
            .find(|v| v["id"] == 1)
            .unwrap_or_else(|| panic!("{p}: no initialize response"));
        assert_eq!(init["result"]["serverInfo"]["name"], SERVER_NAME, "{p}");
        assert!(!init.to_string().contains(old_server_name()), "{p}");
    }
}

#[test]
fn case2_sandbox_default_db_is_the_neutral_file() {
    let a = tempdir().unwrap();
    let b = tempdir().unwrap();
    let sa = Sandbox::new(a.path(), false).unwrap();
    let sb = Sandbox::new(b.path(), false).unwrap();
    assert_eq!(
        sa.default_db().file_name().unwrap().to_str().unwrap(),
        DEFAULT_DB_FILE
    );
    // Different root, different path: the file sits inside the given root.
    assert_eq!(sa.default_db(), sa.root().join(DEFAULT_DB_FILE));
    assert_eq!(sb.default_db(), sb.root().join(DEFAULT_DB_FILE));
    assert_ne!(sa.default_db(), sb.default_db());
    assert!(!sa.root().join(old_db_file()).exists());
}

#[test]
fn case3_scholar_search_reads_the_neutral_default_db() {
    // With no database present, the scholar search names the file it looked
    // for. It must be the neutral default inside the given root.
    let root = tempdir().unwrap();
    let lines = run_mcp(
        "scholar",
        root.path(),
        &[
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "s3a_search_library", "arguments": {}
            }}),
        ],
    );
    let resp = lines
        .iter()
        .find(|v| v["id"] == 2)
        .expect("search response");
    let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(text.contains(DEFAULT_DB_FILE), "{text}");
    assert!(!text.contains(old_db_file()), "{text}");
}

#[test]
fn case4_crate_description_is_neutral() {
    assert_eq!(env!("CARGO_PKG_DESCRIPTION"), DESCRIPTION);
}
