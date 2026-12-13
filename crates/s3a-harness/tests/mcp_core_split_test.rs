//! Frozen by this prompt (checked below): the 19 tool objects for
//! `--profile scholar` (order inside the core group and inside the scholar
//! group), every tool's schema text, `initialize` (including
//! `serverInfo.name`), `resources/list`, and the side-effect gate behaviour.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use s3a_core::{HyperTileHeader, TileType};
use s3a_engine::TileWriter;
use s3a_pack_scholar::{AcademicPaperRecord, ScholarTileType};
use serde_json::{json, Value};
use tempfile::tempdir;

const STUBS: [&str; 4] = ["admin_office", "bookkeeping", "maintenance", "reseller"];

/// Tools every profile serves.
const CORE_TOOLS: [&str; 7] = [
    "request_human_gate",
    "s3a_viewer_open",
    "s3a_viewer_get_tree",
    "s3a_viewer_get_properties",
    "s3a_viewer_get_preview",
    "s3a_viewer_get_history",
    "s3a_viewer_get_approval_status",
];

/// Tools served only under `--profile scholar`.
const SCHOLAR_TOOLS: [&str; 12] = [
    "s3a_search_library",
    "s3a_get_synthesis_matrix",
    "s3a_get_vault_audit_trail",
    "s3a_export_srs",
    "s3a_intake_srs",
    "record_xapi_statement",
    "get_session_context",
    "list_academic_verbs",
    "get_researcher_timeline",
    "preflight_check",
    "record_human_decision",
    "record_ai_step",
];

/// The `tools/list` order on main for `--profile scholar`. Order inside each
/// group (core, scholar pack) is frozen; how the groups interleave is not.
const SCHOLAR_LIST_ORDER_ON_MAIN: [&str; 19] = [
    "s3a_search_library",
    "s3a_get_synthesis_matrix",
    "s3a_get_vault_audit_trail",
    "s3a_export_srs",
    "s3a_intake_srs",
    "record_xapi_statement",
    "get_session_context",
    "list_academic_verbs",
    "get_researcher_timeline",
    "preflight_check",
    "request_human_gate",
    "record_human_decision",
    "record_ai_step",
    "s3a_viewer_open",
    "s3a_viewer_get_tree",
    "s3a_viewer_get_properties",
    "s3a_viewer_get_preview",
    "s3a_viewer_get_history",
    "s3a_viewer_get_approval_status",
];

const FORBIDDEN_DEMO_STRINGS: [&str; 5] = [
    "Attention Is All You Need",
    "Epistemic Verification Architecture",
    "ta-approved-draft",
    "10.1000/demo",
    "lorem ipsum",
];

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

struct Session {
    status_ok: bool,
    stdout_lines: Vec<Value>,
    stderr: String,
}

impl Session {
    fn by_id(&self, id: u64) -> &Value {
        self.stdout_lines
            .iter()
            .find(|v| v.get("id").and_then(|i| i.as_u64()) == Some(id))
            .unwrap_or_else(|| {
                panic!(
                    "no response with id {id}; stderr was: {}; stdout had {} lines",
                    self.stderr,
                    self.stdout_lines.len()
                )
            })
    }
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

/// Run `s3a-harness mcp <args>` and feed it `requests` on stdin, then close stdin.
fn run_mcp(args: &[&str], requests: &[Value]) -> Session {
    let mut child = Command::new(harness_bin())
        .arg("mcp")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn s3a-harness");
    let mut stdin = child.stdin.take().expect("child stdin");
    let payload: String = requests
        .iter()
        .map(|r| format!("{}\n", serde_json::to_string(r).unwrap()))
        .collect();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(payload.as_bytes());
        // stdin dropped here: EOF ends the server loop.
    });
    let out = child.wait_with_output().expect("wait for s3a-harness");
    writer.join().expect("stdin writer thread");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stdout_lines = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    Session {
        status_ok: out.status.success(),
        stdout_lines,
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn run_profile(profile: &str, root: &Path, requests: &[Value]) -> Session {
    run_mcp(
        &["--profile", profile, "--root", root.to_str().unwrap()],
        requests,
    )
}

fn tool_names(list_response: &Value) -> Vec<String> {
    list_response["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("tools/list had no result.tools array: {list_response}"))
        .iter()
        .map(|t| t["name"].as_str().expect("tool name").to_string())
        .collect()
}

fn tool_text(resp: &Value) -> (String, bool) {
    let result = resp
        .get("result")
        .unwrap_or_else(|| panic!("expected a tool result, got: {resp}"));
    let text = result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("tool result had no text: {resp}"))
        .to_string();
    (text, result["isError"].as_bool().unwrap_or(false))
}

fn raw_tile_archive(path: &Path, tiles: &[(u32, u16, &[u8])]) {
    let mut writer = TileWriter::create(path).expect("create archive");
    for (idx, tile_type, payload) in tiles {
        let mut hdr = HyperTileHeader::new(*idx as u64, *tile_type as u32);
        hdr.record_count = 1;
        hdr.payload_bytes = payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(payload);
        writer
            .write_raw_hyper_tile(&hdr, payload)
            .expect("write tile");
    }
}

fn scholar_db_with_paper(path: &Path, paper_id: u64, year: u16, citations: u32) {
    let mut writer = TileWriter::create(path).expect("create scholar db");
    writer.enable_addon(0xFFFF_FFFF).expect("enable addons");
    let paper = AcademicPaperRecord::new(
        paper_id, 1497264000, 100, 0.1, 0.2, 0.3, citations, year, 42, 1, 0, 0x1706,
    );
    let bytes = bytemuck::bytes_of(&paper);
    let mut hdr = HyperTileHeader::new(0, ScholarTileType::ACADEMIC_PAPERS);
    hdr.record_count = 1;
    hdr.payload_bytes = bytes.len() as u32;
    hdr.data_crc32 = crc32c::crc32c(bytes);
    writer
        .write_raw_hyper_tile(&hdr, bytes)
        .expect("paper tile");
}

fn assert_no_demo_strings(text: &str, context: &str) {
    for needle in FORBIDDEN_DEMO_STRINGS {
        assert!(
            !text
                .to_ascii_lowercase()
                .contains(&needle.to_ascii_lowercase()),
            "{context}: output contains fabricated demo string {needle:?}: {text}"
        );
    }
}

fn dir_entries(root: &Path) -> BTreeSet<String> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn read_golden() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("029-scholar-mcp-golden.json");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read frozen golden {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("golden is JSON")
}

fn handshake() -> Vec<Value> {
    vec![
        request(1, "initialize", json!({"protocolVersion": "2024-11-05"})),
        request(2, "tools/list", json!({})),
        request(3, "resources/list", json!({})),
    ]
}

// -----------------------------------------------------------------------------
// 1. Stub profiles serve exactly the core tools.
// -----------------------------------------------------------------------------

#[test]
fn case1_stub_profiles_start_mcp_and_serve_exactly_the_core_tools() {
    let golden = read_golden();
    let want: BTreeSet<String> = CORE_TOOLS.iter().map(|s| s.to_string()).collect();
    for id in STUBS {
        let root = tempdir().unwrap();
        let s = run_profile(id, root.path(), &handshake());
        assert!(
            s.status_ok,
            "mcp --profile {id} must start and exit 0 on EOF (core-only MCP); stderr: {}",
            s.stderr
        );
        let got = tool_names(s.by_id(2));
        let got_set: BTreeSet<String> = got.iter().cloned().collect();
        assert_eq!(got.len(), got_set.len(), "{id}: duplicate tool names");
        assert_eq!(
            got_set, want,
            "{id}: tools/list must be exactly the core set"
        );
        // Core order is the main order restricted to core tools.
        let expected_order: Vec<String> = SCHOLAR_LIST_ORDER_ON_MAIN
            .iter()
            .filter(|n| CORE_TOOLS.contains(n))
            .map(|n| n.to_string())
            .collect();
        assert_eq!(got, expected_order, "{id}: core tool order");
        // Frozen server identity and resources are the same for every profile.
        assert_eq!(
            s.by_id(1)["result"],
            golden["initialize"],
            "{id}: initialize result (serverInfo.name is frozen until the rename prompt)"
        );
        assert_eq!(
            s.by_id(3)["result"],
            golden["resources_list"],
            "{id}: resources/list"
        );
        // Each core tool schema is byte-identical to the scholar one.
        for tool in s.by_id(2)["result"]["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let frozen = golden["tools_list"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == name)
                .unwrap_or_else(|| panic!("{name} missing from golden"));
            assert_eq!(tool, frozen, "{id}: schema of core tool {name} changed");
        }
    }
}

// -----------------------------------------------------------------------------
// 2. Scholar profile is unchanged (regression guard; passes on main).
// -----------------------------------------------------------------------------

#[test]
fn case2_scholar_profile_is_core_plus_scholar_and_byte_identical_to_main() {
    let all: BTreeSet<&str> = CORE_TOOLS
        .iter()
        .chain(SCHOLAR_TOOLS.iter())
        .copied()
        .collect();
    assert_eq!(
        all.len(),
        19,
        "core and scholar lists must be disjoint and total 19"
    );
    assert_eq!(
        all,
        SCHOLAR_LIST_ORDER_ON_MAIN
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
    );

    let golden = read_golden();
    let root = tempdir().unwrap();
    let s = run_profile("scholar", root.path(), &handshake());
    assert!(s.status_ok, "scholar mcp must start: {}", s.stderr);
    let got = tool_names(s.by_id(2));
    let group = |names: &[&str]| -> Vec<String> {
        got.iter()
            .filter(|n| names.contains(&n.as_str()))
            .cloned()
            .collect()
    };
    let main_group = |names: &[&str]| -> Vec<String> {
        SCHOLAR_LIST_ORDER_ON_MAIN
            .iter()
            .filter(|n| names.contains(n))
            .map(|n| n.to_string())
            .collect()
    };
    assert_eq!(got.len(), 19, "scholar tools/list has 19 tools");
    assert_eq!(
        group(&SCHOLAR_TOOLS),
        main_group(&SCHOLAR_TOOLS),
        "scholar-pack tools keep their relative order from main"
    );
    assert_eq!(
        group(&CORE_TOOLS),
        main_group(&CORE_TOOLS),
        "core tools keep their relative order from main"
    );
    // Every tool object (name, description, inputSchema) is byte-identical to
    // main; only the interleaving of the two groups may differ.
    let sorted = |v: &Value| -> Vec<Value> {
        let mut tools = v["tools"].as_array().unwrap().clone();
        tools.sort_by_key(|t| t["name"].as_str().unwrap().to_string());
        tools
    };
    assert_eq!(
        sorted(&s.by_id(2)["result"]),
        sorted(&golden["tools_list"]),
        "scholar tool objects must be identical to main"
    );
    assert_eq!(
        s.by_id(1)["result"],
        golden["initialize"],
        "scholar initialize"
    );
    assert_eq!(
        s.by_id(1)["result"]["serverInfo"]["name"],
        "s3a-academic-harness",
        "serverInfo.name is frozen"
    );
    assert_eq!(
        s.by_id(3)["result"],
        golden["resources_list"],
        "scholar resources/list"
    );
}

// -----------------------------------------------------------------------------
// 3. Scholar tools are not reachable under a stub, and not by special-casing.
// -----------------------------------------------------------------------------

#[test]
fn case3_stub_profiles_reject_every_scholar_tool_exactly_like_an_unregistered_name() {
    for id in STUBS {
        let root = tempdir().unwrap();
        let mut reqs = Vec::new();
        for (i, name) in SCHOLAR_TOOLS.iter().enumerate() {
            reqs.push(tool_call(100 + i as u64, name, json!({})));
            reqs.push(tool_call(
                200 + i as u64,
                &format!("no_such_tool_029_{name}"),
                json!({}),
            ));
        }
        let s = run_profile(id, root.path(), &reqs);
        assert!(s.status_ok, "{id}: mcp must start: {}", s.stderr);
        for (i, name) in SCHOLAR_TOOLS.iter().enumerate() {
            // Compare the responses without the request id and tool name.
            let strip_id = |v: &Value| -> String {
                let mut v = v.clone();
                v.as_object_mut().unwrap().remove("id");
                v.to_string()
            };
            let scholar_resp = strip_id(s.by_id(100 + i as u64)).replace(*name, "<TOOL>");
            let invented = format!("no_such_tool_029_{name}");
            let invented_resp = strip_id(s.by_id(200 + i as u64)).replace(&invented, "<TOOL>");
            assert_eq!(
                scholar_resp, invented_resp,
                "{id}: scholar tool {name} must be rejected exactly like an unregistered tool name"
            );
            assert_no_demo_strings(&scholar_resp, &format!("{id}/{name}"));
            let v = s.by_id(100 + i as u64);
            let rejected =
                v.get("error").is_some() || v["result"]["isError"].as_bool() == Some(true);
            assert!(rejected, "{id}: {name} must not succeed: {v}");
        }
    }
}

#[test]
fn case4_stub_session_creates_no_database_and_no_scholar_files() {
    for id in STUBS {
        let root = tempdir().unwrap();
        let before = dir_entries(root.path());
        let reqs = vec![
            request(1, "initialize", json!({"protocolVersion": "2024-11-05"})),
            tool_call(2, "record_xapi_statement", json!({"statement": {}})),
            tool_call(3, "record_human_decision", json!({})),
            tool_call(
                4,
                "request_human_gate",
                json!({"action_type": "x", "reason": "y"}),
            ),
        ];
        let s = run_profile(id, root.path(), &reqs);
        assert!(s.status_ok, "{id}: mcp must start: {}", s.stderr);
        let after = dir_entries(root.path());
        let created: Vec<_> = after.difference(&before).cloned().collect();
        assert!(
            created
                .iter()
                .all(|n| !n.ends_with(".s3a") && n != "scholar_lab.s3a"),
            "{id}: a stub MCP session must not create any .s3a database; created {created:?}"
        );
        assert!(
            !root.path().join("scholar_lab.s3a").exists(),
            "{id}: no scholar_lab.s3a may appear"
        );
    }
}

// -----------------------------------------------------------------------------
// 4. Core tools read the named file; different files give different answers.
// -----------------------------------------------------------------------------

#[test]
fn case5_core_viewer_tools_read_the_named_file_and_differ_between_files() {
    let root = tempdir().unwrap();
    let a = root.path().join("alpha.s3a");
    let b = root.path().join("beta.s3a");
    raw_tile_archive(&a, &[(0, 9999, b"alpha_unrecognized_payload")]);
    raw_tile_archive(
        &b,
        &[
            (0, 9999, b"beta_payload_one_with_more_bytes"),
            (1, 9998, b"beta_payload_two"),
        ],
    );
    let _ = TileType::TELEMETRY; // keep the core tile type import honest for Windows builds

    let ask = |profile: &str| {
        let reqs = vec![
            tool_call(1, "s3a_viewer_open", json!({"file": a.to_str().unwrap()})),
            tool_call(2, "s3a_viewer_open", json!({"file": b.to_str().unwrap()})),
            tool_call(
                3,
                "s3a_viewer_get_tree",
                json!({"file": a.to_str().unwrap()}),
            ),
            tool_call(
                4,
                "s3a_viewer_get_tree",
                json!({"file": b.to_str().unwrap()}),
            ),
            tool_call(
                5,
                "s3a_viewer_get_history",
                json!({"file": b.to_str().unwrap()}),
            ),
        ];
        run_profile(profile, root.path(), &reqs)
    };
    let stub = ask("maintenance");
    assert!(stub.status_ok, "stub mcp must start: {}", stub.stderr);
    let scholar = ask("scholar");
    assert!(
        scholar.status_ok,
        "scholar mcp must start: {}",
        scholar.stderr
    );

    let (open_a, err_a) = tool_text(stub.by_id(1));
    let (open_b, err_b) = tool_text(stub.by_id(2));
    assert!(
        !err_a && !err_b,
        "viewer_open must succeed on real archives: {open_a} / {open_b}"
    );
    assert_ne!(
        open_a, open_b,
        "different archives must give different viewer_open output"
    );
    let (tree_a, _) = tool_text(stub.by_id(3));
    let (tree_b, _) = tool_text(stub.by_id(4));
    assert_ne!(
        tree_a, tree_b,
        "different archives must give different trees"
    );
    for text in [&open_a, &open_b, &tree_a, &tree_b] {
        assert_no_demo_strings(text, "stub viewer output");
    }
    // The core tools behave the same under every profile.
    for id in 1..=5 {
        assert_eq!(
            tool_text(stub.by_id(id)),
            tool_text(scholar.by_id(id)),
            "core tool call {id} must return identical output under a stub and scholar"
        );
    }
}

#[test]
fn case6_core_tools_fail_closed_without_a_file_and_invent_nothing() {
    for id in STUBS {
        let root = tempdir().unwrap();
        let missing = root.path().join("does_not_exist.s3a");
        let reqs = vec![
            tool_call(
                1,
                "s3a_viewer_open",
                json!({"file": missing.to_str().unwrap()}),
            ),
            tool_call(2, "s3a_viewer_open", json!({})),
            tool_call(3, "s3a_viewer_get_tree", json!({})),
        ];
        let s = run_profile(id, root.path(), &reqs);
        assert!(s.status_ok, "{id}: mcp must start: {}", s.stderr);
        for call in 1..=3 {
            let v = s.by_id(call);
            let (text, is_err) = match v.get("result") {
                Some(_) => tool_text(v),
                None => (v["error"].to_string(), true),
            };
            assert!(
                is_err,
                "{id}: call {call} with no archive must be an error, got {text}"
            );
            assert_no_demo_strings(&text, &format!("{id}/call{call}"));
        }
        assert!(
            !root.path().join("scholar_lab.s3a").exists(),
            "{id}: a missing archive must not be created"
        );
    }
}

#[test]
fn case7_request_human_gate_echoes_its_input_under_a_stub() {
    let root = tempdir().unwrap();
    let reqs = vec![
        tool_call(
            1,
            "request_human_gate",
            json!({"action_type": "pay_invoice", "reason": "invoice 7 is over the limit"}),
        ),
        tool_call(
            2,
            "request_human_gate",
            json!({"action_type": "ship_order", "reason": "address changed"}),
        ),
    ];
    let s = run_profile("bookkeeping", root.path(), &reqs);
    assert!(s.status_ok, "{}", s.stderr);
    let (t1, e1) = tool_text(s.by_id(1));
    let (t2, e2) = tool_text(s.by_id(2));
    assert!(
        !e1 && !e2,
        "gate request must succeed under a stub: {t1} / {t2}"
    );
    let v1: Value = serde_json::from_str(&t1).expect("gate result is JSON");
    let v2: Value = serde_json::from_str(&t2).expect("gate result is JSON");
    assert_eq!(v1["status"], "pending");
    assert_eq!(v1["action_type"], "pay_invoice");
    assert_eq!(v1["reason"], "invoice 7 is over the limit");
    assert_eq!(v2["action_type"], "ship_order");
    assert_eq!(v2["reason"], "address changed");
    assert_ne!(
        v1["gate_id"], v2["gate_id"],
        "each gate request gets its own id"
    );
    for text in [&t1, &t2] {
        assert_no_demo_strings(text, "gate output");
    }
}

// -----------------------------------------------------------------------------
// 5. Scholar behaviour is unchanged (read tools, side-effect gate).
// -----------------------------------------------------------------------------

#[test]
fn case8_scholar_search_reads_the_db_and_differs_between_dbs() {
    let one = tempdir().unwrap();
    let two = tempdir().unwrap();
    scholar_db_with_paper(&one.path().join("scholar_lab.s3a"), 111_111, 2011, 10);
    scholar_db_with_paper(&two.path().join("scholar_lab.s3a"), 222_222, 2022, 20);
    let reqs = vec![tool_call(1, "s3a_search_library", json!({}))];
    let a = run_profile("scholar", one.path(), &reqs);
    let b = run_profile("scholar", two.path(), &reqs);
    assert!(a.status_ok && b.status_ok, "{} / {}", a.stderr, b.stderr);
    let (ta, ea) = tool_text(a.by_id(1));
    let (tb, eb) = tool_text(b.by_id(1));
    assert!(!ea && !eb, "search must succeed on a real db: {ta} / {tb}");
    assert!(
        ta.contains("0x000000000001B207")
            && ta.contains("Year: 2011")
            && !ta.contains("0x000000000003640E"),
        "db one result: {ta}"
    );
    assert!(
        tb.contains("0x000000000003640E")
            && tb.contains("Year: 2022")
            && !tb.contains("0x000000000001B207"),
        "db two result: {tb}"
    );
    assert_ne!(ta, tb);
    for text in [&ta, &tb] {
        assert_no_demo_strings(text, "scholar search");
    }
}

#[test]
fn case9_scholar_tools_keep_their_side_effect_gate_and_verbs() {
    let root = tempdir().unwrap();
    let reqs = vec![
        tool_call(1, "list_academic_verbs", json!({})),
        tool_call(2, "record_human_decision", json!({})),
        tool_call(3, "record_xapi_statement", json!({"statement": {}})),
        tool_call(4, "no_such_tool_029", json!({})),
    ];
    let s = run_profile("scholar", root.path(), &reqs);
    assert!(s.status_ok, "{}", s.stderr);
    let (verbs, err) = tool_text(s.by_id(1));
    assert!(!err, "read-only scholar tool must run: {verbs}");
    assert!(
        verbs.contains("https://ashecribb.dev/xapi/verbs/ta-approved-draft"),
        "frozen xAPI verb IRIs must be served unchanged: {verbs}"
    );
    for id in [2, 3] {
        let (text, is_err) = tool_text(s.by_id(id));
        assert!(
            is_err,
            "mutating scholar tool call {id} must still be gated: {text}"
        );
        assert!(
            text.contains("permission denied"),
            "mutating scholar tool must still hit the permission gate: {text}"
        );
    }
    let (unknown, unknown_err) = tool_text(s.by_id(4));
    assert!(
        unknown_err && unknown.contains("permission denied"),
        "{unknown}"
    );
}

// -----------------------------------------------------------------------------
// 6. Profile flag handling.
// -----------------------------------------------------------------------------

#[test]
fn case10_missing_or_unknown_profile_still_refuses_mcp() {
    let root = tempdir().unwrap();
    let r = root.path().to_str().unwrap();
    for args in [
        vec!["--root", r],
        vec!["--profile", "--root", r],
        vec!["--profile", "Scholar", "--root", r],
        vec!["--profile", "no_such_profile", "--root", r],
    ] {
        let s = run_mcp(&args, &handshake());
        assert!(!s.status_ok, "mcp {args:?} must refuse to start");
        assert!(
            s.stdout_lines.is_empty(),
            "mcp {args:?} must serve nothing, got {:?}",
            s.stdout_lines
        );
        assert!(
            s.stderr.to_ascii_lowercase().contains("profile"),
            "{}",
            s.stderr
        );
    }
}

#[test]
fn case11_stub_profile_rejects_the_scholar_only_lrs_endpoint_option() {
    for id in STUBS {
        let root = tempdir().unwrap();
        let r = root.path().to_str().unwrap();
        let s = run_mcp(
            &[
                "--profile",
                id,
                "--root",
                r,
                "--lrs-endpoint",
                "http://127.0.0.1:9/xapi",
            ],
            &handshake(),
        );
        assert!(
            !s.status_ok,
            "{id}: --lrs-endpoint is an xAPI/scholar option and must be refused"
        );
        assert!(s.stdout_lines.is_empty(), "{id}: nothing may be served");
        let err = s.stderr.to_ascii_lowercase();
        assert!(
            err.contains("--lrs-endpoint") && err.contains("scholar") && err.contains(id),
            "{id}: error must name the option, the profile and scholar: {}",
            s.stderr
        );
    }
}

// -----------------------------------------------------------------------------
// 7. Source layout and docs.
// -----------------------------------------------------------------------------

fn crate_file(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()))
}

#[test]
fn case12_core_mcp_module_names_and_imports_nothing_scholar() {
    let core = crate_file("src/mcp.rs");
    for name in SCHOLAR_TOOLS {
        assert!(
            !core.contains(&format!("\"{name}\"")),
            "src/mcp.rs (core) must not contain the scholar tool name literal \"{name}\""
        );
    }
    for needle in ["s3a_pack_scholar", "ScholarCrudExt", "ScholarQueryExt"] {
        assert!(
            !core.contains(needle),
            "src/mcp.rs (core) must not reference {needle}"
        );
    }
    let scholar = crate_file("src/mcp_scholar.rs");
    for name in SCHOLAR_TOOLS {
        assert!(
            scholar.contains(&format!("\"{name}\"")),
            "src/mcp_scholar.rs must own the tool name literal \"{name}\""
        );
    }
    for name in CORE_TOOLS {
        assert!(
            !scholar.contains(&format!("\"{name}\"")),
            "src/mcp_scholar.rs must not own the core tool \"{name}\""
        );
    }
    let lib = crate_file("src/lib.rs");
    assert!(
        lib.contains("mcp_scholar"),
        "src/lib.rs must declare the mcp_scholar module"
    );
}

#[test]
fn case13_readme_lists_core_and_scholar_tools_under_their_own_headings() {
    let readme = crate_file("README.md");
    let core_h = readme
        .find("### Core MCP tools (every profile)")
        .expect("README needs heading '### Core MCP tools (every profile)'");
    let scholar_h = readme
        .find("### Scholar MCP tools (--profile scholar only)")
        .expect("README needs heading '### Scholar MCP tools (--profile scholar only)'");
    assert!(
        core_h < scholar_h,
        "core heading must come before scholar heading"
    );
    let end = readme[scholar_h..]
        .find("\n---")
        .map(|i| scholar_h + i)
        .unwrap_or(readme.len());
    let core_section = &readme[core_h..scholar_h];
    let scholar_section = &readme[scholar_h..end];
    for name in CORE_TOOLS {
        assert!(
            core_section.contains(&format!("`{name}`")),
            "README core section missing {name}"
        );
        assert!(
            !scholar_section.contains(&format!("`{name}`")),
            "{name} listed under scholar"
        );
    }
    for name in SCHOLAR_TOOLS {
        assert!(
            scholar_section.contains(&format!("`{name}`")),
            "README scholar section missing {name}"
        );
        assert!(
            !core_section.contains(&format!("`{name}`")),
            "{name} listed under core"
        );
    }
}
