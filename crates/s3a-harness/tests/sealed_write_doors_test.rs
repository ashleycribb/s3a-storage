//! NA-11 fail-first tests: sealed `.s3a` files are never written through any harness door.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use s3a_engine::{
    seal_archive_v2, verify_sealed_archive, SealOptionsV2, DEFAULT_SEAL_K, DEFAULT_SEAL_M,
};
use s3a_harness::config::{AgentConfig, DecisionThresholds, RunLimits, SafeDefaults};
use s3a_harness::mcp::S3AMcpDispatcher;
use s3a_harness::model::MockModel;
use s3a_harness::permissions::{PermissionMode, PermissionPolicy};
use s3a_harness::runtime::{AgentRuntime, RunState, RunStatus};
use s3a_harness::tools::{S3aWriteTool, Tool, ToolExecutionContext};
use s3a_harness::{
    compute_sha256, ensure_agent_file_writable, parse_profile_id, profile_for, LocalStore, Profile,
    Sandbox, Store, StoreError, PROFILE_ID_SCHOLAR,
};
use serde_json::{json, Value};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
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

fn scholar_profile() -> &'static dyn Profile {
    profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).unwrap())
}

fn file_sha256(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("read file for sha256");
    compute_sha256(&bytes)
}

fn valid_scholar_statement(id: &str) -> Value {
    json!({
        "id": id,
        "actor": {
            "mbox": "mailto:harness@s3a.local",
            "name": "S3A Harness"
        },
        "verb": {
            "id": "https://ashecribb.dev/xapi/verbs/decided",
            "display": { "en-US": "decided" }
        },
        "object": {
            "id": "urn:s3a:na11:test-object",
            "definition": {
                "name": { "en-US": "NA-11 test object" }
            }
        },
        "context": {
            "registration": "11111111-2222-4333-8444-555555555555"
        }
    })
}

fn create_and_seal_store_archive(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let profile = scholar_profile();
    let unsealed = dir.join(format!("{}_unsealed.s3a", name));
    let store = LocalStore::new(&unsealed, false, profile);
    let seed_stmt = valid_scholar_statement("na11-seed-0001");
    store
        .record_xapi_statement(&seed_stmt)
        .expect("seed unsealed store archive must succeed");

    let sealed = dir.join(format!("{}_sealed.s3a", name));
    let options = SealOptionsV2 {
        enable_parity: true,
        k: DEFAULT_SEAL_K,
        m: DEFAULT_SEAL_M,
        prev_seal_hash: [0u8; 32],
        seal_generation: 1,
        write_manifest: true,
        embed_spec: false,
        title: Some("S3A Store Archive".to_string()),
        creator: Some("s3a-harness".to_string()),
        record_roots: true,
        about: true,
    };
    seal_archive_v2(&unsealed, &sealed, &options).expect("seal_archive_v2");
    assert!(
        verify_sealed_archive(&sealed, None)
            .expect("verify sealed")
            .is_sealed
    );
    (unsealed, sealed)
}

fn create_test_config() -> AgentConfig {
    AgentConfig {
        id: "test_scholar".to_string(),
        name: "Test Scholar Reviewer".to_string(),
        system_prompt: "You are a test agent.".to_string(),
        model: "mock-small".to_string(),
        escalation_model: Some("mock-large".to_string()),
        limits: RunLimits {
            max_turns: 5,
            max_tool_calls: 10,
            timeout_secs: 10,
            token_budget: 1000,
        },
        thresholds: DecisionThresholds {
            tool_selection: 0.70,
            trimming: 0.65,
            stuck_detection: 0.80,
            escalation: 0.75,
        },
        safe_defaults: SafeDefaults {
            tool_selection: "ask_human".to_string(),
            trimming: "head_tail_trim".to_string(),
            stuck_detection: false,
            escalation: false,
        },
        allowed_tools: vec![
            "s3a_search_library".to_string(),
            "preflight_check".to_string(),
            "ask_human".to_string(),
        ],
        require_grant: false,
        network: Default::default(),
    }
}

#[test]
fn case1_store_unnamed_path_refuses_sealed_archive() {
    let guard = TempDirGuard::new("na11_case1");
    let profile = scholar_profile();
    let (unsealed, sealed) = create_and_seal_store_archive(&guard.path, "case1");

    // Control: the same statement succeeds on the unsealed copy.
    let stmt = valid_scholar_statement("na11-case1-stmt");
    let unsealed_store = LocalStore::new(&unsealed, false, profile);
    unsealed_store
        .record_xapi_statement(&stmt)
        .expect("statement must succeed on unsealed store");

    let before_sha = file_sha256(&sealed);
    let sealed_store = LocalStore::new(&sealed, false, profile);
    let err = sealed_store
        .record_xapi_statement(&stmt)
        .expect_err("LocalStore::new on sealed archive must refuse write");
    let err_msg = err.to_string();
    assert!(
        err_msg.contains(&sealed.display().to_string()),
        "error must name the sealed path '{}', got: {}",
        sealed.display(),
        err_msg
    );
    assert!(
        err_msg.contains("sealed"),
        "error must mention sealed, got: {}",
        err_msg
    );
    assert_eq!(file_sha256(&sealed), before_sha, "sealed bytes changed");
    assert!(
        verify_sealed_archive(&sealed, None)
            .expect("verify sealed")
            .is_sealed
    );
}

#[test]
fn case2_store_missing_path_still_creates() {
    let guard = TempDirGuard::new("na11_case2");
    let profile = scholar_profile();
    let missing = guard.path.join("brand_new_store.s3a");
    assert!(!missing.exists());

    let store = LocalStore::new(&missing, false, profile);
    let stmt = valid_scholar_statement("na11-case2-stmt");
    let id = store
        .record_xapi_statement(&stmt)
        .expect("missing store path must still be created and written");
    assert_eq!(id, "na11-case2-stmt");
    assert!(missing.exists());
}

#[test]
fn case3_mcp_door_refuses_sealed_archive() {
    let guard = TempDirGuard::new("na11_case3");
    let profile = scholar_profile();
    let (_unsealed, sealed) = create_and_seal_store_archive(&guard.path, "case3");

    let sandbox = Sandbox::new(&guard.path, false).expect("sandbox");
    // Also place a sealed archive at sandbox.default_db() so direct-engine MCP tools hit a sealed file too.
    let default_db_path = sandbox.default_db().to_path_buf();
    std::fs::copy(&sealed, &default_db_path).expect("copy sealed to default_db");
    let default_db_sha = file_sha256(&default_db_path);
    let sealed_sha = file_sha256(&sealed);

    let store: Arc<dyn Store> = Arc::new(LocalStore::new(&sealed, false, profile));
    let dispatcher = S3AMcpDispatcher::new(
        sandbox,
        store,
        [0x1111222233334444, 0x5555666677778888],
        [0xAAAABBBBCCCCDDDD, 0xEEEEFFFF00001111],
        42,
        profile,
    );
    let mut policy = PermissionPolicy::new(PermissionMode::Auto);
    policy.require_pass = false;
    dispatcher.enforcement_gate().set_policy(policy);

    // Discover statement-recording tool from tools/list at runtime.
    let list_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    let list_raw = dispatcher
        .dispatch(&serde_json::to_string(&list_req).unwrap())
        .expect("tools/list response");
    let list_resp: Value = serde_json::from_str(&list_raw).unwrap();
    let tools = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    let stmt_tool_name = tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .find(|name| *name == "record_xapi_statement")
        .expect("record_xapi_statement tool must be listed");

    let stmt = valid_scholar_statement("na11-case3-mcp");
    let call_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": stmt_tool_name,
            "arguments": { "statement": stmt }
        }
    });
    let call_raw = dispatcher
        .dispatch(&serde_json::to_string(&call_req).unwrap())
        .expect("tools/call response");
    let call_resp: Value = serde_json::from_str(&call_raw).unwrap();
    let res = &call_resp["result"];
    assert_eq!(
        res["isError"].as_bool(),
        Some(true),
        "MCP tool call on sealed archive must return isError=true: {}",
        call_resp
    );
    let msg = res["content"][0]["text"].as_str().unwrap_or_default();
    assert!(
        msg.contains(&sealed.display().to_string()),
        "MCP error must name sealed path '{}', got: {}",
        sealed.display(),
        msg
    );
    assert_eq!(file_sha256(&sealed), sealed_sha, "sealed bytes changed");

    // Also test direct-engine MCP write tools (record_human_decision, record_ai_step) against sealed default_db.
    for (tool, args) in [
        (
            "record_human_decision",
            json!({
                "actor_id": 1,
                "verb_id": 1,
                "decision_score": 0.9
            }),
        ),
        (
            "record_ai_step",
            json!({
                "step_type": 1,
                "confidence": 0.9
            }),
        ),
    ] {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": tool, "arguments": args }
        });
        let raw = dispatcher
            .dispatch(&serde_json::to_string(&req).unwrap())
            .expect("tools/call response");
        let resp: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(
            resp["result"]["isError"].as_bool(),
            Some(true),
            "MCP {} on sealed default_db must return isError=true: {}",
            tool,
            resp
        );
    }
    let db_after = file_sha256(&default_db_path);
    assert_eq!(db_after, default_db_sha, "default_db bytes changed");
}

#[test]
fn case4_runtime_door_refuses_sealed_archive() {
    let guard = TempDirGuard::new("na11_case4");
    let profile = scholar_profile();
    let (_unsealed, sealed) = create_and_seal_store_archive(&guard.path, "case4");
    let before_sha = file_sha256(&sealed);

    let sandbox = Sandbox::new(&guard.path, false).expect("sandbox");
    let store: Arc<dyn Store> = Arc::new(LocalStore::new(&sealed, false, profile));
    let config = create_test_config();
    let mock = Arc::new(MockModel::new("mock-pauser").with_default_response(
        r#"{"answer": "ask_human", "confidence": 0.95, "rationale": "Supervisory approval required"}"#,
    ));

    let runtime = AgentRuntime::new(config, mock.clone(), None, store, sandbox, profile);
    let state = RunState::new("scholar_reviewer", "NA-11 runtime test", [10, 20], [30, 40]);
    let run_id = state.run_id.clone();

    let paused = runtime.run(state).expect("run pauses for human");
    assert!(matches!(
        paused.status,
        RunStatus::PausedWaitingHuman { .. }
    ));

    mock.queue_response(
        r#"{"answer": "preflight_check", "confidence": 0.95, "rationale": "Advancing after approval"}"#,
    );
    let resumed = runtime
        .resume(&run_id, Some("Supervisory approval granted".to_string()))
        .expect("resume completes run state");
    assert!(matches!(resumed.status, RunStatus::Completed { .. }));

    assert_eq!(
        file_sha256(&sealed),
        before_sha,
        "runtime must not modify sealed archive bytes"
    );
    assert!(
        verify_sealed_archive(&sealed, None)
            .expect("verify sealed")
            .is_sealed
    );
}

#[test]
fn case5_reseal_refused_and_no_temp_files() {
    let guard = TempDirGuard::new("na11_case5");
    let root = guard.path.to_str().unwrap();

    let init_out = Command::new(bin_path())
        .args([
            "agent",
            "init",
            "Na11Agent",
            "--profile",
            PROFILE_ID_SCHOLAR,
            "--root",
            root,
        ])
        .output()
        .expect("run agent init");
    assert!(
        init_out.status.success(),
        "agent init failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );

    let seal1_out = Command::new(bin_path())
        .args(["agent", "seal", "Na11Agent", "--root", root])
        .output()
        .expect("run first agent seal");
    assert!(
        seal1_out.status.success(),
        "first agent seal failed: {}",
        String::from_utf8_lossy(&seal1_out.stderr)
    );

    let agent_path = guard.path.join("agents").join("Na11Agent.s3a");
    let sealed_sha = file_sha256(&agent_path);

    let seal2_out = Command::new(bin_path())
        .args(["agent", "seal", "Na11Agent", "--root", root])
        .output()
        .expect("run second agent seal");
    assert!(
        !seal2_out.status.success(),
        "second agent seal must exit non-zero"
    );
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&seal2_out.stdout),
        String::from_utf8_lossy(&seal2_out.stderr)
    );
    assert!(
        combined.contains("already sealed"),
        "re-seal error must say 'already sealed', got: {}",
        combined
    );
    assert_eq!(file_sha256(&agent_path), sealed_sha, "agent bytes changed");
    assert!(
        verify_sealed_archive(&agent_path, None)
            .expect("verify sealed")
            .is_sealed
    );

    for entry in std::fs::read_dir(guard.path.join("agents")).expect("read agents dir") {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        assert!(
            !name.ends_with(".tmp.s3a"),
            "unexpected temp file left in agents/: {}",
            name
        );
    }
}

#[test]
fn case6_unverifiable_junk_file_refused() {
    let guard = TempDirGuard::new("na11_case6");
    let profile = scholar_profile();
    let junk_path = guard.path.join("junk.s3a");
    std::fs::write(&junk_path, b"not a valid s3a archive at all").expect("write junk");
    let before_sha = file_sha256(&junk_path);

    let store = LocalStore::new(&junk_path, false, profile);
    let stmt = valid_scholar_statement("na11-case6-junk");
    let err = store
        .record_xapi_statement(&stmt)
        .expect_err("unverifiable junk .s3a must be refused");
    let err_msg = err.to_string();
    assert!(
        err_msg.contains("cannot verify seal state") || err_msg.contains("Refusing to write"),
        "unexpected error message: {}",
        err_msg
    );
    assert_eq!(file_sha256(&junk_path), before_sha, "junk bytes changed");
}

#[test]
fn case7_inventory_enforced_and_s3a_write_rule() {
    // Part A: Walk every .rs file under crates/s3a-harness/src/ and verify every file
    // containing an append / open_or_create / document write / S3ACrudEngine write also
    // contains a seal guard.
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let append_apis = [
        "ConcurrentTileWriter::open_append",
        "TileWriter::open_append",
        "S3ACrudEngine::open_or_create",
        "write_document_record",
        "write_document_record_kind",
    ];
    let test_only_files = ["vcs.rs", "lib.rs"];

    let mut prod_hits = Vec::new();
    for entry in std::fs::read_dir(&src_dir).expect("read src dir") {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let fname = path.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&path).expect("read src file");
        let prod = match text.find("#[cfg(test)]") {
            Some(idx) if test_only_files.contains(&fname.as_str()) => &text[..idx],
            _ => &text,
        };

        let has_append = append_apis.iter().any(|api| prod.contains(api));
        let is_direct_engine_writer = fname == "agent.rs" || fname == "agent_scholar.rs";

        if has_append || is_direct_engine_writer {
            prod_hits.push(fname.clone());
            assert!(
                prod.contains("ensure_s3a_writable") || prod.contains("ensure_agent_file_writable"),
                "src/{} uses a write/append API without calling ensure_s3a_writable or ensure_agent_file_writable",
                fname
            );
        }
    }

    // Explicitly check tools.rs for S3aWriteTool's sealed-archive guard.
    let tools_text = std::fs::read_to_string(src_dir.join("tools.rs")).expect("read tools.rs");
    assert!(
        tools_text.contains("verify_sealed_archive"),
        "src/tools.rs S3aWriteTool must check verify_sealed_archive"
    );
    assert!(
        !prod_hits.is_empty(),
        "inventory scan must find the known write files"
    );

    // Part B: S3aWriteTool refuses sealed archives and allows repeated plain-text appends.
    let guard = TempDirGuard::new("na11_case7");
    let (_unsealed, sealed) = create_and_seal_store_archive(&guard.path, "case7");
    let sandbox = Sandbox::new(&guard.path, false).expect("sandbox");
    let sealed_export = sandbox.exports_dir().join("sealed_target.s3a");
    std::fs::copy(&sealed, &sealed_export).expect("copy sealed to exports");
    let before_sha = file_sha256(&sealed_export);

    let store: Arc<dyn Store> = Arc::new(LocalStore::new(
        sandbox.default_db(),
        false,
        scholar_profile(),
    ));
    let exports_dir = sandbox.exports_dir().to_path_buf();
    let ctx = ToolExecutionContext {
        agent_id: "42".to_string(),
        session_uuid: [1, 2],
        sandbox,
        store,
        grant_record: None,
    };

    let write_tool = S3aWriteTool;
    let err = write_tool
        .execute(
            &json!({
                "target": "note",
                "content": "should be refused",
                "archive_name": "sealed_target.s3a"
            }),
            &ctx,
        )
        .expect_err("S3aWriteTool must refuse sealed archive");
    let err_str = err.to_string();
    assert!(
        err_str.contains("Refusing to write:") && err_str.contains("is sealed"),
        "unexpected S3aWriteTool error: {}",
        err_str
    );
    assert_eq!(
        file_sha256(&sealed_export),
        before_sha,
        "sealed export bytes changed"
    );

    // Plain-text appends must succeed repeatedly.
    write_tool
        .execute(
            &json!({
                "target": "note",
                "content": "first plain-text line",
                "archive_name": "plain_notes.s3a"
            }),
            &ctx,
        )
        .expect("first plain-text write");
    write_tool
        .execute(
            &json!({
                "target": "note",
                "content": "second plain-text line",
                "archive_name": "plain_notes.s3a"
            }),
            &ctx,
        )
        .expect("second plain-text write");
    let notes =
        std::fs::read_to_string(exports_dir.join("plain_notes.s3a")).expect("read plain_notes.s3a");
    assert!(notes.contains("first plain-text line"));
    assert!(notes.contains("second plain-text line"));
}

#[test]
fn case8_old_guard_unchanged() {
    let guard = TempDirGuard::new("na11_case8");
    let missing = guard.path.join("does_not_exist.s3a");
    let err = ensure_agent_file_writable(&missing)
        .expect_err("ensure_agent_file_writable must fail on missing path");
    match err {
        StoreError::NotFound(msg) => {
            assert!(
                msg.starts_with("Agent file not found:"),
                "unexpected NotFound message: {}",
                msg
            );
        }
        other => panic!("expected StoreError::NotFound, got: {:?}", other),
    }
}
