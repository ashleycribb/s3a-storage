//! Read-only in-process trace analytics over Tile 10 (human decision ledger),
//! Tile 11 (AI step trace), optional Tile 23 token/cost metering, and rubric assessments.
//!
//! Design rules:
//! - Strictly read-only: never writes, seals, or mutates any archive or file.
//! - Zero model calls, zero new dependencies, token budget = 0.
//! - Every result names its denominator (scanned, matched, time window) and vault seal status.
//! - Empty or unsealed traces are explicitly flagged; zeros are never reported as findings.
//! - Measured vs estimated tokens are kept separate; input vs output are never merged.
//! - Missing token/cost fields are reported as absent, never silently estimated.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use s3a_engine::document::{list_all_documents, read_document_record};
use s3a_engine::{verify_sealed_archive, MmapReader, QuerySieve};
use s3a_pack_scholar::records::{
    AiTraceRecord, HumanLrsRecord, STEP_CLAIM, STEP_REASONING, STEP_TOOL_CALL,
};
use s3a_pack_scholar::ScholarQueryExt;
use serde::{Deserialize, Serialize};

use crate::agent_assessment::load_agent_assessments;
use crate::store::StoreError;

pub(crate) const TRACE_METERING_PREFIX: &str = "s3a-harness/trace/metering/";

#[derive(Debug, Clone, Default)]
pub struct TraceQueryFilter {
    pub vault_path: PathBuf,
    pub root: Option<PathBuf>,
    pub agent_name: Option<String>,
    pub agent_id: Option<u64>,
    pub session_uuid: Option<String>,
    pub task_id: Option<String>,
    pub verb_id: Option<u32>,
    pub step_type: Option<u32>,
    pub min_ts: Option<u64>,
    pub max_ts: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TraceDenominator {
    pub vault_path: String,
    pub vault_sealed: bool,
    pub trace_status: String,
    pub notices: Vec<String>,
    pub tile10_records_scanned: usize,
    pub tile11_records_scanned: usize,
    pub tile10_records_matched: usize,
    pub tile11_records_matched: usize,
    pub time_window_min_sec: u64,
    pub time_window_max_sec: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RubricAssessmentStats {
    pub present: bool,
    pub assessments_recorded: usize,
    pub self_assessments: usize,
    pub human_assessments: usize,
    pub rubrics_count: usize,
    pub absence_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TokenDistribution {
    pub jobs: usize,
    pub mean: f64,
    pub median: f64,
    pub p90: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TokenPerJobReport {
    pub measured_input: Option<TokenDistribution>,
    pub measured_output: Option<TokenDistribution>,
    pub estimated_input: Option<TokenDistribution>,
    pub estimated_output: Option<TokenDistribution>,
    pub absence_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionGateCount {
    pub session_uuid: String,
    pub interventions: usize,
    pub ai_steps: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GateInterventionStats {
    pub jobs_matched: usize,
    pub total_gate_interventions: usize,
    pub per_job: Vec<SessionGateCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionLoopCount {
    pub session_uuid: String,
    pub ai_steps: usize,
    pub reasoning_steps: usize,
    pub tool_call_steps: usize,
    pub claim_steps: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoopIterationStats {
    pub jobs_matched: usize,
    pub total_ai_steps: usize,
    pub per_job: Vec<SessionLoopCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReplayStepRef {
    pub record_id: String,
    pub session_uuid: String,
    pub timestamp_sec: u64,
    pub agent_id: u64,
    pub step_type: u32,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdherenceReplayReport {
    pub matched_steps: Vec<ReplayStepRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionCostEntry {
    pub session_uuid: String,
    pub agent_id: u64,
    pub task_id: Option<String>,
    pub measured_cost_usd_micros: Option<u64>,
    pub estimated_cost_usd_micros: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CostSummaryReport {
    pub present: bool,
    pub by_session: Vec<SessionCostEntry>,
    pub absence_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TraceAnalyticsReport {
    pub denominator: TraceDenominator,
    pub rubric_assessments: RubricAssessmentStats,
    pub tokens_per_job: TokenPerJobReport,
    pub gate_interventions_per_job: GateInterventionStats,
    pub loop_iterations_per_job: LoopIterationStats,
    pub adherence_replay: AdherenceReplayReport,
    pub cost_summary: CostSummaryReport,
}

#[derive(Debug, Clone, Deserialize)]
struct TraceMeteringRecord {
    session_uuid: String,
    agent_id: u64,
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    measured_input_tokens: Option<u64>,
    #[serde(default)]
    measured_output_tokens: Option<u64>,
    #[serde(default)]
    estimated_input_tokens: Option<u64>,
    #[serde(default)]
    estimated_output_tokens: Option<u64>,
    #[serde(default)]
    measured_cost_usd_micros: Option<u64>,
    #[serde(default)]
    estimated_cost_usd_micros: Option<u64>,
}

fn format_session_uuid(u: [u64; 2]) -> String {
    format!("{:016x}{:016x}", u[0], u[1])
}

fn parse_session_uuid(raw: &str) -> Result<[u64; 2], StoreError> {
    let clean: String = raw.chars().filter(|c| *c != '-').collect();
    if clean.len() != 32 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(StoreError::Validation(format!(
            "Invalid session UUID '{}': expected 32 hex characters",
            raw
        )));
    }
    let hi = u64::from_str_radix(&clean[..16], 16)
        .map_err(|e| StoreError::Validation(format!("Invalid session UUID: {}", e)))?;
    let lo = u64::from_str_radix(&clean[16..], 16)
        .map_err(|e| StoreError::Validation(format!("Invalid session UUID: {}", e)))?;
    Ok([hi, lo])
}

fn compute_distribution(values: &[u64]) -> Option<TokenDistribution> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let sum: u128 = sorted.iter().map(|&v| v as u128).sum();
    let mean = sum as f64 / n as f64;
    let median = if n % 2 == 1 {
        sorted[n / 2] as f64
    } else {
        (sorted[n / 2 - 1] as f64 + sorted[n / 2] as f64) / 2.0
    };
    let p90_idx = ((0.90 * n as f64).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1);
    let p90 = sorted[p90_idx] as f64;
    Some(TokenDistribution {
        jobs: n,
        mean,
        median,
        p90,
    })
}

/// Executes read-only analytics over Tile 10/11 (and optional Tile 23 metering + assessments).
pub fn query_trace_analytics(
    filter: &TraceQueryFilter,
) -> Result<TraceAnalyticsReport, StoreError> {
    if !filter.vault_path.exists() {
        return Err(StoreError::NotFound(format!(
            "Trace vault not found: {}",
            filter.vault_path.display()
        )));
    }

    let seal_report = verify_sealed_archive(&filter.vault_path, None)
        .map_err(|e| StoreError::Validation(format!("Failed to inspect vault seal: {}", e)))?;
    let vault_sealed = seal_report.is_sealed;

    let reader = MmapReader::open(&filter.vault_path)
        .map_err(|e| StoreError::Validation(format!("Failed to open vault read-only: {}", e)))?;
    let sieve = QuerySieve::new(&reader);

    let all_tile10: Vec<(HumanLrsRecord, _)> = sieve.query_human_lrs(None, None, 0, u64::MAX);
    let all_tile11: Vec<(AiTraceRecord, _)> = sieve.query_ai_traces(None, None, 0, u64::MAX);
    let tile10_records_scanned = all_tile10.len();
    let tile11_records_scanned = all_tile11.len();

    let session_filter = match filter.session_uuid.as_deref() {
        Some(s) => Some(parse_session_uuid(s)?),
        None => None,
    };
    let min_ts = filter.min_ts.unwrap_or(0);
    let max_ts = filter.max_ts.unwrap_or(u64::MAX);

    let matched_tile10: Vec<_> = all_tile10
        .iter()
        .filter(|(rec, _)| {
            session_filter.is_none_or(|s| rec.session_uuid == s)
                && filter.verb_id.is_none_or(|v| rec.verb_id == v)
                && rec.timestamp_sec >= min_ts
                && rec.timestamp_sec <= max_ts
        })
        .cloned()
        .collect();

    let verb_sessions: Option<BTreeSet<[u64; 2]>> = filter.verb_id.map(|_| {
        matched_tile10
            .iter()
            .map(|(rec, _)| rec.session_uuid)
            .collect()
    });

    let matched_tile11: Vec<_> = all_tile11
        .iter()
        .filter(|(rec, _)| {
            session_filter.is_none_or(|s| rec.session_uuid == s)
                && filter.agent_id.is_none_or(|a| rec.agent_id == a)
                && filter.step_type.is_none_or(|st| rec.step_type == st)
                && verb_sessions
                    .as_ref()
                    .is_none_or(|vs| vs.contains(&rec.session_uuid))
                && rec.timestamp_sec >= min_ts
                && rec.timestamp_sec <= max_ts
        })
        .cloned()
        .collect();

    let tile10_records_matched = matched_tile10.len();
    let tile11_records_matched = matched_tile11.len();

    let is_empty = tile10_records_scanned == 0 && tile11_records_scanned == 0;
    let mut notices = Vec::new();
    if is_empty {
        notices.push(
            "Trace is empty: 0 Tile 10 and 0 Tile 11 records scanned; no findings.".to_string(),
        );
    }
    if !vault_sealed {
        notices.push("Vault is unsealed.".to_string());
    }
    let trace_status = match (is_empty, vault_sealed) {
        (true, false) => "empty_and_unsealed",
        (true, true) => "empty",
        (false, false) => "unsealed",
        (false, true) => "ok",
    }
    .to_string();

    let denominator = TraceDenominator {
        vault_path: filter.vault_path.display().to_string(),
        vault_sealed,
        trace_status,
        notices,
        tile10_records_scanned,
        tile11_records_scanned,
        tile10_records_matched,
        tile11_records_matched,
        time_window_min_sec: min_ts,
        time_window_max_sec: max_ts,
    };

    // 1. Rubric assessments (no verdict computed)
    let rubric_assessments = match (&filter.agent_name, &filter.root) {
        (Some(name), Some(root)) => {
            let view = load_agent_assessments(root, name, None)?;
            let self_assessments = view
                .assessments
                .iter()
                .filter(|a| a.assessor_kind == "self")
                .count();
            let human_assessments = view
                .assessments
                .iter()
                .filter(|a| a.assessor_kind != "self")
                .count();
            RubricAssessmentStats {
                present: !view.assessments.is_empty() || !view.rubrics.is_empty(),
                assessments_recorded: view.assessments.len(),
                self_assessments,
                human_assessments,
                rubrics_count: view.rubrics.len(),
                absence_reason: if view.assessments.is_empty() {
                    Some(format!("No assessments recorded for agent '{}'", name))
                } else {
                    None
                },
            }
        }
        _ => RubricAssessmentStats {
            present: false,
            assessments_recorded: 0,
            self_assessments: 0,
            human_assessments: 0,
            rubrics_count: 0,
            absence_reason: Some(
                "No --agent and --root supplied for rubric assessment lookup".to_string(),
            ),
        },
    };

    // 2. Gate interventions & loop iterations joined by shared session_uuid
    let mut ai_by_session: BTreeMap<String, Vec<&AiTraceRecord>> = BTreeMap::new();
    for (rec, _) in &matched_tile11 {
        ai_by_session
            .entry(format_session_uuid(rec.session_uuid))
            .or_default()
            .push(rec);
    }
    let mut human_by_session: BTreeMap<String, usize> = BTreeMap::new();
    for (rec, _) in &matched_tile10 {
        *human_by_session
            .entry(format_session_uuid(rec.session_uuid))
            .or_insert(0) += 1;
    }

    let mut all_sessions: BTreeSet<String> = ai_by_session.keys().cloned().collect();
    all_sessions.extend(human_by_session.keys().cloned());

    let mut gate_per_job = Vec::new();
    let mut total_gate_interventions = 0usize;
    let mut loop_per_job = Vec::new();
    let mut total_ai_steps = 0usize;

    for sess in &all_sessions {
        let ai_steps = ai_by_session.get(sess).map(|v| v.len()).unwrap_or(0);
        let interventions = human_by_session.get(sess).copied().unwrap_or(0);
        total_gate_interventions += interventions;
        gate_per_job.push(SessionGateCount {
            session_uuid: sess.clone(),
            interventions,
            ai_steps,
        });

        let steps_slice = ai_by_session.get(sess).map(|v| v.as_slice()).unwrap_or(&[]);
        let reasoning_steps = steps_slice
            .iter()
            .filter(|r| r.step_type == STEP_REASONING)
            .count();
        let tool_call_steps = steps_slice
            .iter()
            .filter(|r| r.step_type == STEP_TOOL_CALL)
            .count();
        let claim_steps = steps_slice
            .iter()
            .filter(|r| r.step_type == STEP_CLAIM)
            .count();
        total_ai_steps += ai_steps;
        loop_per_job.push(SessionLoopCount {
            session_uuid: sess.clone(),
            ai_steps,
            reasoning_steps,
            tool_call_steps,
            claim_steps,
        });
    }

    let gate_interventions_per_job = GateInterventionStats {
        jobs_matched: all_sessions.len(),
        total_gate_interventions,
        per_job: gate_per_job,
    };

    let loop_iterations_per_job = LoopIterationStats {
        jobs_matched: all_sessions.len(),
        total_ai_steps,
        per_job: loop_per_job,
    };

    // 3. Adherence replay steps with record IDs
    let matched_steps = matched_tile11
        .iter()
        .map(|(rec, coord)| ReplayStepRef {
            record_id: format!("tile={},slot={}", coord.tile_id, coord.record_offset),
            session_uuid: format_session_uuid(rec.session_uuid),
            timestamp_sec: rec.timestamp_sec,
            agent_id: rec.agent_id,
            step_type: rec.step_type,
            confidence: rec.confidence,
        })
        .collect();
    let adherence_replay = AdherenceReplayReport { matched_steps };

    // 4. Optional Tile 23 token/cost metering records (never silently estimated when absent)
    let docs = list_all_documents(&filter.vault_path).map_err(StoreError::Validation)?;
    let mut meter_records: Vec<TraceMeteringRecord> = Vec::new();
    for meta in docs {
        if meta.key.starts_with(TRACE_METERING_PREFIX) {
            if let Some(bytes) = read_document_record(&filter.vault_path, &meta.key)
                .map_err(StoreError::Validation)?
            {
                let rec: TraceMeteringRecord =
                    serde_json::from_slice(&bytes).map_err(StoreError::Json)?;
                if let Some(sf) = session_filter {
                    if parse_session_uuid(&rec.session_uuid)? != sf {
                        continue;
                    }
                }
                if filter.agent_id.is_some_and(|a| rec.agent_id != a) {
                    continue;
                }
                if let Some(ref tid) = filter.task_id {
                    if rec.task_id.as_deref() != Some(tid.as_str()) {
                        continue;
                    }
                }
                meter_records.push(rec);
            }
        }
    }

    let mut meas_in = Vec::new();
    let mut meas_out = Vec::new();
    let mut est_in = Vec::new();
    let mut est_out = Vec::new();
    let mut cost_entries = Vec::new();

    for m in &meter_records {
        if let Some(v) = m.measured_input_tokens {
            meas_in.push(v);
        }
        if let Some(v) = m.measured_output_tokens {
            meas_out.push(v);
        }
        if let Some(v) = m.estimated_input_tokens {
            est_in.push(v);
        }
        if let Some(v) = m.estimated_output_tokens {
            est_out.push(v);
        }
        if m.measured_cost_usd_micros.is_some() || m.estimated_cost_usd_micros.is_some() {
            cost_entries.push(SessionCostEntry {
                session_uuid: m.session_uuid.clone(),
                agent_id: m.agent_id,
                task_id: m.task_id.clone(),
                measured_cost_usd_micros: m.measured_cost_usd_micros,
                estimated_cost_usd_micros: m.estimated_cost_usd_micros,
            });
        }
    }

    let tokens_absent =
        meas_in.is_empty() && meas_out.is_empty() && est_in.is_empty() && est_out.is_empty();
    let tokens_per_job = TokenPerJobReport {
        measured_input: compute_distribution(&meas_in),
        measured_output: compute_distribution(&meas_out),
        estimated_input: compute_distribution(&est_in),
        estimated_output: compute_distribution(&est_out),
        absence_reason: if tokens_absent {
            Some(
                "No token metering records present; Tile 11 AiTraceRecord carries no token fields (not estimated)."
                    .to_string(),
            )
        } else {
            None
        },
    };

    let cost_summary = CostSummaryReport {
        present: !cost_entries.is_empty(),
        absence_reason: if cost_entries.is_empty() {
            Some("No cost fields present in trace; cost is not estimated silently.".to_string())
        } else {
            None
        },
        by_session: cost_entries,
    };

    Ok(TraceAnalyticsReport {
        denominator,
        rubric_assessments,
        tokens_per_job,
        gate_interventions_per_job,
        loop_iterations_per_job,
        adherence_replay,
        cost_summary,
    })
}
