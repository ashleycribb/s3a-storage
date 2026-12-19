//! Prompt 044 acceptance tests: the two scholar MCP tools that expose the
//! store verbs are renamed to `list_verbs` and `get_actor_timeline`.
//! Clean breaking rename: the old names are not served, not listed and not
//! aliased. Every other tool name, order and schema text is unchanged.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/mcp_tool_rename_044_test.rs`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use s3a_harness::{
    known_profile_ids, parse_profile_id, profile_for, LocalStore, Profile, Store,
    PROFILE_ID_SCHOLAR,
};
use s3a_pack_scholar::xapi::SCHOLAR_VERBS;
use serde_json::{json, Value};
use tempfile::tempdir;

/// Explicit db file name so this test does not depend on any default.
const DB: &str = "mcp_044.s3a";

/// Core tools every profile serves (unchanged by this prompt).
const CORE_TOOLS: [&str; 7] = [
    "request_human_gate",
    "s3a_viewer_open",
    "s3a_viewer_get_tree",
    "s3a_viewer_get_properties",
    "s3a_viewer_get_preview",
    "s3a_viewer_get_history",
    "s3a_viewer_get_approval_status",
];

/// Scholar pack tools after this prompt, in their frozen order inside the
/// scholar group: the order on main with only the two renamed entries
/// changed. How the core and scholar groups interleave is not frozen.
const SCHOLAR_TOOLS_AFTER_044: [&str; 12] = [
    "s3a_search_library",
    "s3a_get_synthesis_matrix",
    "s3a_get_vault_audit_trail",
    "s3a_export_srs",
    "s3a_intake_srs",
    "record_xapi_statement",
    "get_session_context",
    "list_verbs",
    "get_actor_timeline",
    "preflight_check",
    "record_human_decision",
    "record_ai_step",
];

fn old_names() -> [&'static str; 2] {
    [
        concat!("list_academic", "_verbs"),
        concat!("get_researcher", "_timeline"),
    ]
}

fn scholar() -> &'static dyn Profile {
    profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).expect("scholar"))
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn tool_call(id: u64, name: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
}

struct Session {
    ok: bool,
    lines: Vec<Value>,
    stderr: String,
}

impl Session {
    fn by_id(&self, id: u64) -> &Value {
        self.lines
            .iter()
            .find(|v| v.get("id").and_then(|i| i.as_u64()) == Some(id))
            .unwrap_or_else(|| panic!("no response {id}; stderr: {}", self.stderr))
    }
}

fn run_mcp(profile: &str, root: &Path, requests: &[Value]) -> Session {
    let mut child = Command::new(env!("CARGO_BIN_EXE_s3a-harness"))
        .args([
            "mcp",
            "--profile",
            profile,
            "--root",
            root.to_str().unwrap(),
            "--db",
            DB,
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
    Session {
        ok: out.status.success(),
        lines: String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn tool_names(resp: &Value) -> Vec<String> {
    resp["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("no tools array: {resp}"))
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

fn tool_text(resp: &Value) -> (String, bool) {
    let r = resp
        .get("result")
        .unwrap_or_else(|| panic!("expected a tool result: {resp}"));
    (
        r["content"][0]["text"].as_str().unwrap_or("").to_string(),
        r["isError"].as_bool().unwrap_or(false),
    )
}

fn statement(id: &str, session: &str) -> Value {
    json!({
        "id": id,
        "actor": { "mbox": "mailto:reviewer-044@example.org", "name": "Reviewer 044" },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/reviewed" },
        "object": { "id": "https://example.org/activity/044", "objectType": "Activity" },
        "context": { "registration": session }
    })
}

const SESSION_A: &str = "04404404-aaaa-4aaa-8aaa-00000000000a";
const SESSION_B: &str = "04404404-bbbb-4bbb-8bbb-00000000000b";

/// Seed the db through the library store (MCP writes are gated).
fn seed(root: &Path) {
    let store = LocalStore::new(root.join(DB), false, scholar());
    store
        .record_xapi_statement(&statement(
            "04400000-0000-4000-8000-000000000001",
            SESSION_A,
        ))
        .unwrap();
    store
        .record_xapi_statement(&statement(
            "04400000-0000-4000-8000-000000000002",
            SESSION_B,
        ))
        .unwrap();
    store
        .record_xapi_statement(&statement(
            "04400000-0000-4000-8000-000000000003",
            SESSION_B,
        ))
        .unwrap();
}

fn events(text: &str) -> Vec<Value> {
    serde_json::from_str::<Vec<Value>>(text)
        .unwrap_or_else(|e| panic!("timeline is not a JSON array ({e}): {text}"))
}

#[test]
fn case1_scholar_tools_list_serves_the_new_names_in_the_old_slots() {
    let root = tempdir().unwrap();
    let s = run_mcp(
        "scholar",
        root.path(),
        &[request(1, "tools/list", json!({}))],
    );
    assert!(s.ok, "{}", s.stderr);
    let names = tool_names(s.by_id(1));
    assert_eq!(
        names.len(),
        CORE_TOOLS.len() + SCHOLAR_TOOLS_AFTER_044.len()
    );
    let scholar_group: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| !CORE_TOOLS.contains(n))
        .collect();
    assert_eq!(scholar_group, SCHOLAR_TOOLS_AFTER_044.to_vec());
    let core_group: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| CORE_TOOLS.contains(n))
        .collect();
    assert_eq!(core_group, CORE_TOOLS.to_vec());
    for old in old_names() {
        assert!(
            !names.iter().any(|n| n == old),
            "old name {old} still listed"
        );
    }
}

#[test]
fn case2_list_verbs_serves_every_scholar_verb() {
    let root = tempdir().unwrap();
    let s = run_mcp(
        "scholar",
        root.path(),
        &[tool_call(1, "list_verbs", json!({}))],
    );
    assert!(s.ok, "{}", s.stderr);
    let (text, is_err) = tool_text(s.by_id(1));
    assert!(!is_err, "list_verbs must run read-only: {text}");
    let verbs: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(verbs.len(), SCHOLAR_VERBS.len());
    for (got, want) in verbs.iter().zip(SCHOLAR_VERBS.iter()) {
        assert_eq!(got["iri"], want.iri);
    }
}

#[test]
fn case3_get_actor_timeline_reads_the_file_and_filters() {
    let root = tempdir().unwrap();
    seed(root.path());
    let s = run_mcp(
        "scholar",
        root.path(),
        &[
            tool_call(1, "get_actor_timeline", json!({ "session_id": SESSION_A })),
            tool_call(2, "get_actor_timeline", json!({ "session_id": SESSION_B })),
            tool_call(
                3,
                "get_actor_timeline",
                json!({ "session_id": SESSION_B, "limit": 1 }),
            ),
            tool_call(4, "get_actor_timeline", json!({})),
        ],
    );
    assert!(s.ok, "{}", s.stderr);
    let mut texts = Vec::new();
    for id in 1..=4 {
        let (t, e) = tool_text(s.by_id(id));
        assert!(!e, "call {id} failed: {t}");
        texts.push(t);
    }
    assert_eq!(events(&texts[0]).len(), 1, "session A");
    assert_eq!(events(&texts[1]).len(), 2, "session B");
    assert_eq!(events(&texts[2]).len(), 1, "session B, limit 1");
    assert_eq!(events(&texts[3]).len(), 3, "no filter");
    assert_ne!(texts[0], texts[1], "different session, different output");
}

#[test]
fn case4_old_names_are_refused_not_aliased() {
    let root = tempdir().unwrap();
    seed(root.path());
    let [old_verbs, old_timeline] = old_names();
    let s = run_mcp(
        "scholar",
        root.path(),
        &[
            tool_call(1, old_verbs, json!({})),
            tool_call(2, old_timeline, json!({ "session_id": SESSION_B })),
        ],
    );
    assert!(s.ok, "{}", s.stderr);
    for id in [1, 2] {
        let (text, is_err) = tool_text(s.by_id(id));
        assert!(is_err, "old name call {id} must be refused: {text}");
        assert!(!text.contains("ashecribb.dev/xapi/verbs"), "{text}");
        assert!(!text.contains(SESSION_B), "{text}");
    }
}

#[test]
fn case5_non_scholar_profiles_serve_neither_name() {
    for id in known_profile_ids() {
        let p = profile_for(*id);
        if p.id().as_str() == PROFILE_ID_SCHOLAR {
            continue;
        }
        let root = tempdir().unwrap();
        let s = run_mcp(
            p.id().as_str(),
            root.path(),
            &[
                request(1, "tools/list", json!({})),
                tool_call(2, "list_verbs", json!({})),
            ],
        );
        assert!(s.ok, "{}: {}", p.id().as_str(), s.stderr);
        let names = tool_names(s.by_id(1));
        for n in ["list_verbs", "get_actor_timeline"]
            .into_iter()
            .chain(old_names())
        {
            assert!(
                !names.iter().any(|x| x == n),
                "{}: lists {n}",
                p.id().as_str()
            );
        }
        let (text, is_err) = tool_text(s.by_id(2));
        assert!(
            is_err,
            "{}: list_verbs must be refused: {text}",
            p.id().as_str()
        );
    }
}
