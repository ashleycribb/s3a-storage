use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

const ASHLEY_SEED: [u8; 32] = [0x33; 32];

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("s3a_na16_{}_{}", prefix, unique));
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

fn run_cli(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(harness_bin()).args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn write_json(dir: &Path, name: &str, v: &Value) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    p
}

fn write_text(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, text).unwrap();
    p
}

fn assert_no_forbidden_wording(s: &str, context: &str) {
    let lower = s.to_ascii_lowercase();
    for word in ["approved", "authorized", "accepted"] {
        assert!(
            !lower.contains(word),
            "forbidden word '{}' in {}: {}",
            word,
            context,
            s
        );
    }
}

fn write_keypair_files(dir: &Path, stem: &str, seed: &[u8; 32]) -> (PathBuf, PathBuf) {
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
    (key_path, pub_path)
}

fn setup_agent_base(root: &Path, agent_name: &str, tools: Vec<&str>, manual_md: &str) -> PathBuf {
    let (key_path, pub_path) = write_keypair_files(root, "ashley", &ASHLEY_SEED);

    let (ok, _, err) = run_cli(&[
        "agent",
        "human",
        "add",
        "Ashley",
        "--pub",
        pub_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "human add failed: {}", err);

    let (ok, _, err) = run_cli(&[
        "client",
        "set",
        "--name",
        "Lab Client",
        "--project-number",
        "P-100",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "client set failed: {}", err);

    let (ok, _, err) = run_cli(&[
        "agent",
        "init",
        agent_name,
        "--profile",
        "scholar",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "agent init failed: {}", err);

    let charter_path = write_json(
        root,
        "charter.json",
        &json!({
            "principal": "Ashley",
            "job_description": "Research tasks within certified scope",
            "prime_directive": "Follow manual and signed limits",
            "goals": ["Execute certified research tasks"],
            "skills": ["literature_search"],
            "tools": tools,
        }),
    );
    let manual_path = write_text(root, "manual.md", manual_md);

    let (ok, _, err) = run_cli(&[
        "agent",
        "charter",
        "set",
        agent_name,
        "--from",
        charter_path.to_str().unwrap(),
        "--manual",
        manual_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "charter set failed: {}", err);

    let limits_path = write_json(
        root,
        "limits.json",
        &json!({
            "read_paths": ["papers"],
            "write_paths": ["out"],
            "egress_hosts": ["api.openalex.org"]
        }),
    );
    let (ok, _, err) = run_cli(&[
        "agent",
        "limits",
        "set",
        agent_name,
        "--from",
        limits_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "limits set failed: {}", err);

    key_path
}

fn default_task_map() -> Value {
    json!({
        "map_version": "0.1",
        "domain": "research",
        "tasks": [
            {
                "task_id": "T-01",
                "required_verbs": ["fetch", "parse"],
                "required_tools": ["read_file"],
                "has_input": ["paper_pdf"],
                "has_output": ["parsed_text"],
                "mechanism": "code"
            },
            {
                "task_id": "T-02",
                "required_verbs": ["screen", "classify"],
                "required_tools": ["openalex_query"],
                "has_input": ["parsed_text"],
                "has_output": ["screening_decision"],
                "mechanism": "judgment"
            },
            {
                "task_id": "T-03",
                "required_verbs": ["synthesize"],
                "required_tools": ["synthesize_evidence"],
                "has_input": ["screening_decision"],
                "has_output": ["summary_draft"],
                "mechanism": "generation"
            },
            {
                "task_id": "T-99",
                "required_verbs": ["approve_grant"],
                "required_tools": [],
                "has_input": ["summary_draft"],
                "has_output": ["funding_decision"],
                "mechanism": "human"
            }
        ]
    })
}

fn fitting_manual() -> &'static str {
    "\
## T-01
task: T-01
verbs: fetch, parse
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: code
allow: deterministic_parse
forbid: external_upload

## T-02
task: T-02
verbs: screen, classify
tools: openalex_query
inputs: parsed_text
outputs: screening_decision
mechanism: judgment
allow: structured_rubric_score
"
}

fn add_rubric(root: &Path, agent_name: &str, criteria: Value) {
    let rubric_path = write_json(
        root,
        "rubric.json",
        &json!({
            "title": "Pre-flight Trial Rubric",
            "criteria": criteria
        }),
    );
    let (ok, _, err) = run_cli(&[
        "agent",
        "rubric",
        "add",
        agent_name,
        "--from",
        rubric_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "rubric add failed: {}", err);
}

#[test]
fn case1_fitting_manual_certifies_and_allows_in_scope_contract() {
    let guard = TempDirGuard::new("c1_fit");
    let root = &guard.path;
    let key_path = setup_agent_base(
        root,
        "CertAgent",
        vec!["read_file", "openalex_query"],
        fitting_manual(),
    );
    add_rubric(
        root,
        "CertAgent",
        json!([
            {"id": "parse_accuracy", "description": "Accurate extraction", "min": 0, "max": 5},
            {"id": "screen_recall", "description": "Screening recall", "min": 0, "max": 5}
        ]),
    );

    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01", "T-02"],
            "token_budget": {
                "max_input_tokens": 4000,
                "max_output_tokens": 0
            },
            "rubric_traces": [
                {"criterion_id": "parse_accuracy", "manual_section": "T-01", "task_id": "T-01"},
                {"criterion_id": "screen_recall", "manual_section": "T-02", "task_id": "T-02"}
            ]
        }),
    );

    let (ok, out, err) = run_cli(&[
        "agent",
        "certify",
        "CertAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        ok,
        "fitting manual should certify: stdout={out}\nstderr={err}"
    );
    assert_no_forbidden_wording(&out, "certify stdout");

    let rec: Value = serde_json::from_str(&out).expect("certify JSON");
    assert_eq!(rec["passed"], json!(true));
    assert_eq!(rec["map_version"], json!("0.1"));
    assert_eq!(rec["certified_task_ids"], json!(["T-01", "T-02"]));
    assert_eq!(rec["token_budget"]["max_input_tokens"], json!(4000));
    assert_eq!(rec["certifying_human_id"], json!("Ashley"));
    assert!(rec["gaps"].as_array().unwrap().is_empty());
    assert!(!rec["checks_run"].as_array().unwrap().is_empty());

    // Layer 2: in-scope task signs contract cleanly.
    let contract_path = write_json(
        root,
        "contract.json",
        &json!({
            "job_id": "job-in-scope-01",
            "scope": "Screen papers for T-02",
            "tools": ["read_file", "openalex_query"],
            "data_bounds": {
                "read_paths": ["papers"],
                "write_paths": ["out"],
                "egress_hosts": ["api.openalex.org"]
            },
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 1000,
            "ends_at_ms": 2000
        }),
    );
    let (ok_c, out_c, err_c) = run_cli(&[
        "agent",
        "contract",
        "add",
        "CertAgent",
        "--from",
        contract_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--task",
        "T-02",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_c, "in-scope contract should sign: {out_c}\n{err_c}");

    // Layer 2: out-of-scope task is refused and routed back to Layer 1 certification.
    let out_scope_contract = write_json(
        root,
        "contract_oos.json",
        &json!({
            "job_id": "job-oos-02",
            "scope": "Synthesize T-03",
            "tools": ["read_file"],
            "data_bounds": {
                "read_paths": ["papers"],
                "write_paths": ["out"],
                "egress_hosts": []
            },
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 1000,
            "ends_at_ms": 2000
        }),
    );
    let (ok_oos, out_oos, err_oos) = run_cli(&[
        "agent",
        "contract",
        "add",
        "CertAgent",
        "--from",
        out_scope_contract.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--task",
        "T-03",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(
        !ok_oos,
        "out-of-scope task must be refused at contract signing"
    );
    let combined = format!("{out_oos}\n{err_oos}").to_ascii_lowercase();
    assert!(
        combined.contains("certif") || combined.contains("scope"),
        "refusal should route back to certification: {combined}"
    );
}

#[test]
fn case2_missing_verb_fails_certification_and_blocks_contract() {
    let guard = TempDirGuard::new("c2_verb");
    let root = &guard.path;
    let manual_missing_verb = "\
## T-01
task: T-01
verbs: fetch
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: code
";
    let key_path = setup_agent_base(root, "VerbGapAgent", vec!["read_file"], manual_missing_verb);
    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0}
        }),
    );

    let (ok, out, err) = run_cli(&[
        "agent",
        "certify",
        "VerbGapAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(!ok, "missing verb must fail certification: {out}\n{err}");
    let rec: Value = serde_json::from_str(&out).expect("failed record JSON");
    assert_eq!(rec["passed"], json!(false));
    let gaps_str = serde_json::to_string(&rec["gaps"]).unwrap();
    assert!(
        gaps_str.contains("parse"),
        "gap should name missing verb 'parse': {gaps_str}"
    );

    // Contract signing with --task T-01 must also fail because agent is not certified.
    let contract_path = write_json(
        root,
        "contract.json",
        &json!({
            "job_id": "job-uncert-01",
            "scope": "Run T-01",
            "tools": ["read_file"],
            "data_bounds": {"read_paths": ["papers"], "write_paths": ["out"], "egress_hosts": []},
            "involves_live_changes": false,
            "involves_customer_contact": false,
            "involves_personal_data": false,
            "starts_at_ms": 1000,
            "ends_at_ms": 2000
        }),
    );
    let (ok_c, _, _) = run_cli(&[
        "agent",
        "contract",
        "add",
        "VerbGapAgent",
        "--from",
        contract_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--task",
        "T-01",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok_c, "uncertified agent must not sign task contract");
}

#[test]
fn case3_missing_and_unpermitted_tool_caught() {
    let guard = TempDirGuard::new("c3_tool");
    let root = &guard.path;
    // Manual mentions T-01 without tool `read_file`, and charter lacks `openalex_query`.
    let manual = "\
## T-01
task: T-01
verbs: fetch, parse
tools:
inputs: paper_pdf
outputs: parsed_text
mechanism: code
";
    let key_path = setup_agent_base(root, "ToolGapAgent", vec![], manual);
    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0}
        }),
    );

    let (ok, out, _) = run_cli(&[
        "agent",
        "certify",
        "ToolGapAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(!ok, "missing/unpermitted tool must fail certification");
    let rec: Value = serde_json::from_str(&out).expect("record JSON");
    assert_eq!(rec["passed"], json!(false));
    let gaps_str = serde_json::to_string(&rec["gaps"]).unwrap();
    assert!(
        gaps_str.contains("read_file"),
        "should name read_file gap: {gaps_str}"
    );
}

#[test]
fn case4_untraceable_rubric_criterion_caught() {
    let guard = TempDirGuard::new("c4_rubric");
    let root = &guard.path;
    let key_path = setup_agent_base(
        root,
        "RubricGapAgent",
        vec!["read_file"],
        "\
## T-01
task: T-01
verbs: fetch, parse
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: code
",
    );
    add_rubric(
        root,
        "RubricGapAgent",
        json!([
            {"id": "unstated_expectation", "description": "Never in manual", "min": 0, "max": 5}
        ]),
    );
    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0},
            "rubric_traces": []
        }),
    );

    let (ok, out, _) = run_cli(&[
        "agent",
        "certify",
        "RubricGapAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(!ok, "untraceable rubric criterion must fail certification");
    let rec: Value = serde_json::from_str(&out).expect("record JSON");
    assert_eq!(rec["passed"], json!(false));
    let gaps_str = serde_json::to_string(&rec["gaps"]).unwrap();
    assert!(
        gaps_str.contains("unstated_expectation"),
        "should name untraceable criterion: {gaps_str}"
    );
}

#[test]
fn case5_contradictory_rules_and_io_mismatch_caught() {
    let guard = TempDirGuard::new("c5_consistency");
    let root = &guard.path;
    let manual_bad = "\
## T-01
task: T-01
verbs: fetch, parse
tools: read_file
inputs: paper_pdf
outputs: wrong_output
mechanism: code
allow: cache_locally
forbid: cache_locally
";
    let key_path = setup_agent_base(root, "ContradictAgent", vec!["read_file"], manual_bad);
    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0}
        }),
    );

    let (ok, out, _) = run_cli(&[
        "agent",
        "certify",
        "ContradictAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        !ok,
        "contradictory rules and IO mismatch must fail certification"
    );
    let rec: Value = serde_json::from_str(&out).expect("record JSON");
    assert_eq!(rec["passed"], json!(false));
    let gaps_str = serde_json::to_string(&rec["gaps"]).unwrap();
    assert!(
        gaps_str.contains("cache_locally"),
        "should flag contradiction: {gaps_str}"
    );
    assert!(
        gaps_str.contains("parsed_text"),
        "should flag missing output: {gaps_str}"
    );
}

#[test]
fn case6_unknown_task_id_and_human_mechanism_rejected() {
    let guard = TempDirGuard::new("c6_map_human");
    let root = &guard.path;
    let key_path = setup_agent_base(root, "MapCheckAgent", vec!["read_file"], fitting_manual());
    let map_path = write_json(root, "map.json", &default_task_map());

    // 1. Task ID absent from map
    let bad_task_scope = write_json(
        root,
        "scope_unknown.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-404"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0}
        }),
    );
    let (ok1, out1, _) = run_cli(&[
        "agent",
        "certify",
        "MapCheckAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        bad_task_scope.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(!ok1, "unknown task ID must fail certification");
    let rec1: Value = serde_json::from_str(&out1).expect("rec1 JSON");
    assert!(serde_json::to_string(&rec1["gaps"])
        .unwrap()
        .contains("T-404"));

    // 2. Human-mechanism task inside agent scope
    let human_scope = write_json(
        root,
        "scope_human.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-99"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0}
        }),
    );
    let (ok2, out2, _) = run_cli(&[
        "agent",
        "certify",
        "MapCheckAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        human_scope.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        !ok2,
        "human-mechanism task in agent scope must fail outright"
    );
    let rec2: Value = serde_json::from_str(&out2).expect("rec2 JSON");
    assert!(serde_json::to_string(&rec2["gaps"])
        .unwrap()
        .contains("human"));
}

#[test]
fn case7_cheapest_sufficient_mechanism_enforced() {
    let guard = TempDirGuard::new("c7_mech");
    let root = &guard.path;
    // T-01 is code, manual declares judgment; T-02 is judgment, manual declares generation.
    let overpriced_manual = "\
## T-01
task: T-01
verbs: fetch, parse
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: judgment

## T-02
task: T-02
verbs: screen, classify
tools: openalex_query
inputs: parsed_text
outputs: screening_decision
mechanism: generation
";
    let key_path = setup_agent_base(
        root,
        "CostlyAgent",
        vec!["read_file", "openalex_query"],
        overpriced_manual,
    );
    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01", "T-02"],
            "token_budget": {"max_input_tokens": 4000, "max_output_tokens": 1000}
        }),
    );

    let (ok, out, _) = run_cli(&[
        "agent",
        "certify",
        "CostlyAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(!ok, "overpriced mechanisms must fail certification on cost");
    let rec: Value = serde_json::from_str(&out).expect("record JSON");
    assert_eq!(rec["passed"], json!(false));
    let gaps_str = serde_json::to_string(&rec["gaps"]).unwrap();
    assert!(
        gaps_str.contains("T-01"),
        "should flag judgment for code task T-01: {gaps_str}"
    );
    assert!(
        gaps_str.contains("T-02"),
        "should flag generation for judgment task T-02: {gaps_str}"
    );
}

#[test]
fn case8_corrective_action_trail_and_surveillance_recertification() {
    let guard = TempDirGuard::new("c8_trail");
    let root = &guard.path;
    let broken_manual = "\
## T-01
task: T-01
verbs: fetch
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: code
";
    let key_path = setup_agent_base(root, "TrailAgent", vec!["read_file"], broken_manual);
    let map_path = write_json(root, "map.json", &default_task_map());
    let scope_path = write_json(
        root,
        "scope.json",
        &json!({
            "map_version": "0.1",
            "task_ids": ["T-01"],
            "token_budget": {"max_input_tokens": 0, "max_output_tokens": 0}
        }),
    );

    // Attempt 0: fails
    let (ok0, _, _) = run_cli(&[
        "agent",
        "certify",
        "TrailAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(!ok0, "first attempt must fail");

    // Fix manual via charter --replace
    let charter_path = root.join("charter.json");
    let fixed_manual_path = write_text(
        root,
        "manual_fixed.md",
        "\
## T-01
task: T-01
verbs: fetch, parse
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: code
",
    );
    let (ok_rep, _, err_rep) = run_cli(&[
        "agent",
        "charter",
        "set",
        "TrailAgent",
        "--from",
        charter_path.to_str().unwrap(),
        "--manual",
        fixed_manual_path.to_str().unwrap(),
        "--replace",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_rep, "charter replace failed: {err_rep}");

    // Attempt 1: passes
    let (ok1, _, err1) = run_cli(&[
        "agent",
        "certify",
        "TrailAgent",
        "--map",
        map_path.to_str().unwrap(),
        "--scope",
        scope_path.to_str().unwrap(),
        "--human",
        "Ashley",
        "--key",
        key_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok1, "fixed manual must certify: {err1}");

    // Both seq 0 (failed) and seq 1 (passed) stay on record!
    let (ok_list, out_list, err_list) = run_cli(&[
        "agent",
        "certifications",
        "TrailAgent",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok_list, "certifications list failed: {err_list}");
    let view: Value = serde_json::from_str(&out_list).expect("certifications JSON");
    assert_eq!(view["currently_certified"], json!(true));
    let records = view["records"].as_array().unwrap();
    assert_eq!(records.len(), 2, "failed attempt must stay on record");
    assert_eq!(records[0]["entry"]["passed"], json!(false));
    assert_eq!(records[1]["entry"]["passed"], json!(true));

    // Surveillance: changing manual invalidates current certification until re-certified.
    let edited_manual_path = write_text(
        root,
        "manual_edited.md",
        "\
## T-01
task: T-01
verbs: fetch, parse
tools: read_file
inputs: paper_pdf
outputs: parsed_text
mechanism: code
allow: extra_note
",
    );
    let (ok_edit, _, err_edit) = run_cli(&[
        "agent",
        "charter",
        "set",
        "TrailAgent",
        "--from",
        charter_path.to_str().unwrap(),
        "--manual",
        edited_manual_path.to_str().unwrap(),
        "--replace",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok_edit, "charter edit failed: {err_edit}");

    let (ok_list2, out_list2, _) = run_cli(&[
        "agent",
        "certifications",
        "TrailAgent",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok_list2);
    let view2: Value = serde_json::from_str(&out_list2).expect("certifications JSON 2");
    assert_eq!(view2["currently_certified"], json!(false));
    assert!(
        view2["surveillance_triggers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t.as_str() == Some("manual_changed")),
        "surveillance should report manual_changed: {}",
        out_list2
    );
}
