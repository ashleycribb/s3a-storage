use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use s3a_core::document::DOC_KIND_JSON;
use s3a_core::S3ACoordinate;
use s3a_engine::document::write_document_record_kind;
use s3a_engine::{seal_archive_v2, S3ACrudEngine, SealOptionsV2, ADDON_EDU};
use s3a_pack_scholar::records::{
    AiTraceRecord, HumanLrsRecord, STEP_CLAIM, STEP_REASONING, STEP_TOOL_CALL,
};
use s3a_pack_scholar::ScholarCrudExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("s3a_na18_{}_{}", prefix, unique));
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

fn file_sha256(path: &Path) -> String {
    let bytes = fs::read(path).unwrap();
    let mut h = Sha256::new();
    h.update(&bytes);
    hex::encode(h.finalize())
}

fn write_json(dir: &Path, name: &str, v: &Value) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    p
}

#[test]
fn case1_populated_trace_queries_and_readonly_hash() {
    let guard = TempDirGuard::new("c1_pop");
    let root = &guard.path;

    // Create a named agent with 1 rubric and 2 assessments (1 self, 1 human).
    let (ok, _, err) = run_cli(&[
        "agent",
        "init",
        "TraceAgent",
        "--profile",
        "scholar",
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "agent init failed: {err}");

    let rubric_path = write_json(
        root,
        "rubric.json",
        &json!({
            "title": "Trace Eval Rubric",
            "criteria": [
                {"id": "provenance", "description": "Source links intact", "min": 0, "max": 5}
            ]
        }),
    );
    let (ok, _, err) = run_cli(&[
        "agent",
        "rubric",
        "add",
        "TraceAgent",
        "--from",
        rubric_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "rubric add failed: {err}");

    let assess_path = write_json(
        root,
        "assess.json",
        &json!({
            "rubric_seq": 0,
            "scores": [{"criterion": "provenance", "score": 5}],
            "summary": "All links intact"
        }),
    );
    let (ok, _, err) = run_cli(&[
        "agent",
        "assess",
        "add",
        "TraceAgent",
        "--self",
        "--session",
        "11112222-3333-4444-5555-666677778888",
        "--from",
        assess_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "self assess failed: {err}");

    let (ok, _, err) = run_cli(&[
        "agent",
        "assess",
        "add",
        "TraceAgent",
        "--human",
        "Ashley",
        "--session",
        "11112222-3333-4444-5555-666677778888",
        "--from",
        assess_path.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
    ]);
    assert!(ok, "human assess failed: {err}");

    // Create trace vault with Tile 10 + Tile 11 + optional Tile 23 metering records.
    let vault_path = root.join("trace.s3a");
    let s1: [u64; 2] = [0x1111_2222_3333_4444, 0x5555_6666_7777_8888];
    let s2: [u64; 2] = [0xAAAA_BBBB_CCCC_DDDD, 0xEEEE_FFFF_0000_1111];
    {
        let engine = S3ACrudEngine::open_or_create(&vault_path).unwrap();
        engine.enable_addon(ADDON_EDU).unwrap();

        let h1 = HumanLrsRecord::new(s1, 1000, 1, 10, 1.0, S3ACoordinate::new(0, 2, 0), 101);
        let h2 = HumanLrsRecord::new(s1, 1010, 1, 11, 0.8, S3ACoordinate::new(0, 2, 1), 102);
        let h3 = HumanLrsRecord::new(s2, 2000, 2, 10, 1.0, S3ACoordinate::new(0, 2, 2), 201);
        engine.create_human_lrs(&[h1, h2, h3]).unwrap();

        let a1 = AiTraceRecord::new(
            s1,
            1001,
            42,
            STEP_REASONING,
            0.9,
            S3ACoordinate::new(0, 1, 0),
            1,
        );
        let a2 = AiTraceRecord::new(
            s1,
            1005,
            42,
            STEP_TOOL_CALL,
            0.95,
            S3ACoordinate::new(0, 1, 0),
            2,
        );
        let a3 = AiTraceRecord::new(
            s1,
            1015,
            42,
            STEP_CLAIM,
            0.99,
            S3ACoordinate::new(0, 1, 1),
            3,
        );
        let a4 = AiTraceRecord::new(
            s2,
            2005,
            99,
            STEP_REASONING,
            0.85,
            S3ACoordinate::new(0, 1, 2),
            4,
        );
        engine.create_ai_traces(&[a1, a2, a3, a4]).unwrap();
    }

    // Add 3 metering records (for 3 jobs/tasks) so median/mean/p90 have exact known values:
    // measured_input:  [100, 200, 300] -> mean=200.0, median=200.0, p90=300.0
    // measured_output: [10,  20,  30]  -> mean=20.0,  median=20.0,  p90=30.0
    // estimated_input: [150, 250, 350] -> mean=250.0, median=250.0, p90=350.0
    // estimated_output:[15,  25,  35]  -> mean=25.0,  median=25.0,  p90=35.0
    let meter_records = [
        json!({
            "session_uuid": "11112222333344445555666677778888",
            "agent_id": 42,
            "task_id": "T-01",
            "measured_input_tokens": 100,
            "measured_output_tokens": 10,
            "estimated_input_tokens": 150,
            "estimated_output_tokens": 15,
            "measured_cost_usd_micros": 1000,
            "estimated_cost_usd_micros": 1200
        }),
        json!({
            "session_uuid": "aaaabbbbccccddddeeeeffff00001111",
            "agent_id": 99,
            "task_id": "T-01",
            "measured_input_tokens": 200,
            "measured_output_tokens": 20,
            "estimated_input_tokens": 250,
            "estimated_output_tokens": 25,
            "measured_cost_usd_micros": 2000,
            "estimated_cost_usd_micros": 2200
        }),
        json!({
            "session_uuid": "11112222333344445555666677779999",
            "agent_id": 42,
            "task_id": "T-02",
            "measured_input_tokens": 300,
            "measured_output_tokens": 30,
            "estimated_input_tokens": 350,
            "estimated_output_tokens": 35,
            "measured_cost_usd_micros": 3000,
            "estimated_cost_usd_micros": 3200
        }),
    ];
    for (idx, rec) in meter_records.iter().enumerate() {
        let key = format!("s3a-harness/trace/metering/{:06}.v1.json", idx);
        write_document_record_kind(
            &vault_path,
            DOC_KIND_JSON,
            &key,
            &serde_json::to_vec(rec).unwrap(),
        )
        .unwrap();
    }

    // Seal vault to verify sealed status + read-only byte hash.
    let sealed_vault = root.join("trace_sealed.s3a");
    seal_archive_v2(&vault_path, &sealed_vault, &SealOptionsV2::default()).unwrap();
    let hash_before = file_sha256(&sealed_vault);

    let (ok, out, err) = run_cli(&[
        "agent",
        "trace",
        "query",
        "--vault",
        sealed_vault.to_str().unwrap(),
        "--agent",
        "TraceAgent",
        "--root",
        root.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok, "trace query failed: stdout={out}\nstderr={err}");

    let hash_after = file_sha256(&sealed_vault);
    assert_eq!(hash_before, hash_after, "vault bytes must remain identical");

    let report: Value = serde_json::from_str(&out).expect("trace query JSON");

    // Denominators
    let denom = &report["denominator"];
    assert_eq!(denom["vault_sealed"], json!(true));
    assert_eq!(denom["trace_status"], json!("ok"));
    assert_eq!(denom["tile10_records_scanned"], json!(3));
    assert_eq!(denom["tile11_records_scanned"], json!(4));
    assert_eq!(denom["tile10_records_matched"], json!(3));
    assert_eq!(denom["tile11_records_matched"], json!(4));

    // Rubric assessments (no verdict computed)
    assert_eq!(report["rubric_assessments"]["present"], json!(true));
    assert_eq!(
        report["rubric_assessments"]["assessments_recorded"],
        json!(2)
    );
    assert_eq!(report["rubric_assessments"]["self_assessments"], json!(1));
    assert_eq!(report["rubric_assessments"]["human_assessments"], json!(1));
    assert!(!out.to_ascii_lowercase().contains("verdict"));

    // Tokens per job: measured vs estimated separate, input vs output never merged
    let tpj = &report["tokens_per_job"];
    assert_eq!(tpj["measured_input"]["mean"], json!(200.0));
    assert_eq!(tpj["measured_input"]["median"], json!(200.0));
    assert_eq!(tpj["measured_input"]["p90"], json!(300.0));
    assert_eq!(tpj["measured_output"]["mean"], json!(20.0));
    assert_eq!(tpj["measured_output"]["median"], json!(20.0));
    assert_eq!(tpj["measured_output"]["p90"], json!(30.0));
    assert_eq!(tpj["estimated_input"]["mean"], json!(250.0));
    assert_eq!(tpj["estimated_input"]["median"], json!(250.0));
    assert_eq!(tpj["estimated_input"]["p90"], json!(350.0));
    assert_eq!(tpj["estimated_output"]["mean"], json!(25.0));
    assert_eq!(tpj["estimated_output"]["median"], json!(25.0));
    assert_eq!(tpj["estimated_output"]["p90"], json!(35.0));

    // Gate interventions per job (session_uuid join)
    let gates = &report["gate_interventions_per_job"];
    assert_eq!(gates["jobs_matched"], json!(2));
    assert_eq!(gates["total_gate_interventions"], json!(3));

    // Loop iterations per job
    let loops = &report["loop_iterations_per_job"];
    assert_eq!(loops["jobs_matched"], json!(2));
    assert_eq!(loops["total_ai_steps"], json!(4));

    // Cost summary
    assert_eq!(report["cost_summary"]["present"], json!(true));
    assert_eq!(
        report["cost_summary"]["by_session"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // Adherence replay predicate query (--agent-id 42 --min-ts 1002 --max-ts 1020)
    let (ok_r, out_r, err_r) = run_cli(&[
        "agent",
        "trace",
        "query",
        "--vault",
        sealed_vault.to_str().unwrap(),
        "--agent-id",
        "42",
        "--min-ts",
        "1002",
        "--max-ts",
        "1020",
        "--json",
    ]);
    assert!(ok_r, "replay query failed: {err_r}");
    let replay: Value = serde_json::from_str(&out_r).expect("replay JSON");
    assert_eq!(replay["denominator"]["tile11_records_scanned"], json!(4));
    assert_eq!(replay["denominator"]["tile11_records_matched"], json!(2));
    let steps = replay["adherence_replay"]["matched_steps"]
        .as_array()
        .unwrap();
    assert_eq!(steps.len(), 2);
    assert!(steps[0]["record_id"].as_str().unwrap().contains("tile="));
}

#[test]
fn case2_empty_and_unsealed_traces_reported() {
    let guard = TempDirGuard::new("c2_empty_unsealed");
    let root = &guard.path;

    // 1. Empty unsealed vault
    let empty_vault = root.join("empty.s3a");
    {
        let engine = S3ACrudEngine::open_or_create(&empty_vault).unwrap();
        engine.enable_addon(ADDON_EDU).unwrap();
    }
    let hash_before = file_sha256(&empty_vault);
    let (ok, out, err) = run_cli(&[
        "agent",
        "trace",
        "query",
        "--vault",
        empty_vault.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok, "empty trace query failed: {err}");
    assert_eq!(hash_before, file_sha256(&empty_vault));
    let rep: Value = serde_json::from_str(&out).expect("empty JSON");
    assert_eq!(rep["denominator"]["vault_sealed"], json!(false));
    assert_eq!(
        rep["denominator"]["trace_status"],
        json!("empty_and_unsealed")
    );
    let notices = serde_json::to_string(&rep["denominator"]["notices"]).unwrap();
    assert!(notices.contains("empty") && notices.contains("unsealed"));

    // 2. Empty sealed vault
    let empty_sealed = root.join("empty_sealed.s3a");
    seal_archive_v2(&empty_vault, &empty_sealed, &SealOptionsV2::default()).unwrap();
    let (ok2, out2, err2) = run_cli(&[
        "agent",
        "trace",
        "query",
        "--vault",
        empty_sealed.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok2, "empty sealed query failed: {err2}");
    let rep2: Value = serde_json::from_str(&out2).expect("empty sealed JSON");
    assert_eq!(rep2["denominator"]["vault_sealed"], json!(true));
    assert_eq!(rep2["denominator"]["trace_status"], json!("empty"));

    // 3. Populated unsealed vault
    let pop_unsealed = root.join("unsealed_pop.s3a");
    {
        let engine = S3ACrudEngine::open_or_create(&pop_unsealed).unwrap();
        engine.enable_addon(ADDON_EDU).unwrap();
        let a1 = AiTraceRecord::new(
            [1, 2],
            500,
            7,
            STEP_REASONING,
            0.9,
            S3ACoordinate::default(),
            0,
        );
        engine.create_ai_traces(&[a1]).unwrap();
    }
    let (ok3, out3, err3) = run_cli(&[
        "agent",
        "trace",
        "query",
        "--vault",
        pop_unsealed.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok3, "unsealed populated query failed: {err3}");
    let rep3: Value = serde_json::from_str(&out3).expect("unsealed pop JSON");
    assert_eq!(rep3["denominator"]["vault_sealed"], json!(false));
    assert_eq!(rep3["denominator"]["trace_status"], json!("unsealed"));
}

#[test]
fn case3_missing_token_and_cost_fields_report_absence() {
    let guard = TempDirGuard::new("c3_absent");
    let root = &guard.path;
    let vault_path = root.join("bare_trace.s3a");
    {
        let engine = S3ACrudEngine::open_or_create(&vault_path).unwrap();
        engine.enable_addon(ADDON_EDU).unwrap();
        let s1 = [0x10, 0x20];
        let h1 = HumanLrsRecord::new(s1, 100, 1, 10, 1.0, S3ACoordinate::new(0, 2, 0), 1);
        let a1 = AiTraceRecord::new(
            s1,
            105,
            11,
            STEP_TOOL_CALL,
            0.9,
            S3ACoordinate::new(0, 1, 0),
            1,
        );
        engine.create_human_lrs(&[h1]).unwrap();
        engine.create_ai_traces(&[a1]).unwrap();
    }
    let sealed_bare = root.join("bare_sealed.s3a");
    seal_archive_v2(&vault_path, &sealed_bare, &SealOptionsV2::default()).unwrap();

    let (ok, out, err) = run_cli(&[
        "agent",
        "trace",
        "query",
        "--vault",
        sealed_bare.to_str().unwrap(),
        "--json",
    ]);
    assert!(ok, "bare trace query failed: {err}");
    let rep: Value = serde_json::from_str(&out).expect("bare JSON");

    // Token and cost fields must report absence, never silently estimate.
    let tpj = &rep["tokens_per_job"];
    assert!(tpj["measured_input"].is_null());
    assert!(tpj["measured_output"].is_null());
    assert!(tpj["estimated_input"].is_null());
    assert!(tpj["estimated_output"].is_null());
    assert!(!tpj["absence_reason"].as_str().unwrap().is_empty());

    assert_eq!(rep["cost_summary"]["present"], json!(false));
    assert!(!rep["cost_summary"]["absence_reason"]
        .as_str()
        .unwrap()
        .is_empty());
}
