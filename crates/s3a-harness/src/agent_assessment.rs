//! Rubric and assessment records stored in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - Assessments and rubrics are records only; they grant NO permission, are never approvals,
//!   and never stand in for human gates or Tile 18 enforcement.
//! - Human assessor attribution is recorded as given and NOT cryptographically verified.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `agent_name`, `agent_id`,
//!   `prev_sha256` chains, `rubric_sha256` pinning, score ranges, and assessor rules.
//! - Every write goes through `ensure_agent_file_writable` first.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use serde::{Deserialize, Serialize};

use crate::agent_memory::{normalize_session_uuid, now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::store::StoreError;

pub const AGENT_RUBRIC_PREFIX: &str = "s3a-harness/agent/rubric/";
pub const AGENT_ASSESSMENT_PREFIX: &str = "s3a-harness/agent/assessment/";
pub const AGENT_RUBRIC_SCHEMA: &str = "s3a.agent.rubric";
pub const AGENT_ASSESSMENT_SCHEMA: &str = "s3a.agent.assessment";
pub const AGENT_RUBRIC_VERSION: u32 = 1;
pub const AGENT_ASSESSMENT_VERSION: u32 = 1;
pub const MAX_ASSESSMENT_SEQ: usize = 999_999;

pub fn rubric_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", AGENT_RUBRIC_PREFIX, seq)
}

pub fn assessment_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", AGENT_ASSESSMENT_PREFIX, seq)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assessor {
    SelfAssessment,
    Human(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RubricCriterionInput {
    pub id: String,
    pub description: String,
    pub min: i64,
    pub max: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentRubricInput {
    pub title: String,
    pub criteria: Vec<RubricCriterionInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RubricCriterion {
    pub id: String,
    pub description: String,
    pub min: i64,
    pub max: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentRubricEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub title: String,
    pub criteria: Vec<RubricCriterion>,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AssessmentScoreInput {
    pub criterion: String,
    pub score: i64,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentAssessmentInput {
    pub rubric_seq: usize,
    pub scores: Vec<AssessmentScoreInput>,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssessmentScore {
    pub criterion: String,
    pub score: i64,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentAssessmentEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub session_id: String,
    pub rubric_seq: usize,
    pub rubric_sha256: String,
    pub assessor_kind: String,
    pub assessor_id: String,
    pub scores: Vec<AssessmentScore>,
    pub summary: Option<String>,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentAssessmentView {
    pub agent_name: String,
    pub agent_id: String,
    pub rubrics: Vec<AgentRubricEntry>,
    pub assessments: Vec<AgentAssessmentEntry>,
}

fn is_valid_criterion_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn validate_rubric_fields(title: &str, criteria: &[RubricCriterion]) -> Result<(), StoreError> {
    if title.trim().is_empty() {
        return Err(StoreError::Validation(
            "Rubric 'title' must be non-empty".to_string(),
        ));
    }
    if criteria.is_empty() {
        return Err(StoreError::Validation(
            "Rubric must define at least one criterion".to_string(),
        ));
    }
    let mut seen = HashSet::new();
    for c in criteria {
        if !is_valid_criterion_id(&c.id) {
            return Err(StoreError::Validation(format!(
                "Invalid criterion id '{}': must be 1-64 chars of [a-z0-9_-]",
                c.id
            )));
        }
        if !seen.insert(c.id.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate criterion id '{}'",
                c.id
            )));
        }
        if c.description.trim().is_empty() {
            return Err(StoreError::Validation(format!(
                "Criterion '{}' description must be non-empty",
                c.id
            )));
        }
        if c.min < 0 || c.min >= c.max || c.max > 100 {
            return Err(StoreError::Validation(format!(
                "Criterion '{}' range [{}, {}] must satisfy 0 <= min < max <= 100",
                c.id, c.min, c.max
            )));
        }
    }
    Ok(())
}

fn validate_assessor_fields(
    kind: &str,
    assessor_id: &str,
    agent_name: &str,
    agent_id: &str,
) -> Result<String, StoreError> {
    match kind {
        "self" => {
            if assessor_id != agent_name {
                return Err(StoreError::Validation(format!(
                    "Self-assessment assessor_id '{}' must match agent name '{}'",
                    assessor_id, agent_name
                )));
            }
            Ok(agent_name.to_string())
        }
        "human" => {
            let trimmed = assessor_id.trim();
            if trimmed.is_empty() || trimmed.len() > 128 {
                return Err(StoreError::Validation(
                    "Human assessor_id must be non-empty and at most 128 chars".to_string(),
                ));
            }
            if trimmed.eq_ignore_ascii_case(agent_name) || trimmed.eq_ignore_ascii_case(agent_id) {
                return Err(StoreError::Validation(format!(
                    "Human assessor_id '{}' cannot equal agent name or agent_id",
                    trimmed
                )));
            }
            Ok(trimmed.to_string())
        }
        other => Err(StoreError::Validation(format!(
            "Invalid assessor_kind '{}'",
            other
        ))),
    }
}

fn validate_and_order_scores(
    rubric: &AgentRubricEntry,
    scores: &[AssessmentScore],
    summary: Option<&str>,
) -> Result<Vec<AssessmentScore>, StoreError> {
    if let Some(sum) = summary {
        if sum.trim().is_empty() {
            return Err(StoreError::Validation(
                "Assessment 'summary' must be non-empty when provided".to_string(),
            ));
        }
    }

    let mut by_id: HashMap<&str, &AssessmentScore> = HashMap::with_capacity(scores.len());
    for s in scores {
        if by_id.insert(s.criterion.as_str(), s).is_some() {
            return Err(StoreError::Validation(format!(
                "Duplicate score for criterion '{}'",
                s.criterion
            )));
        }
    }

    let criteria_set: HashSet<&str> = rubric.criteria.iter().map(|c| c.id.as_str()).collect();
    for s in scores {
        if !criteria_set.contains(s.criterion.as_str()) {
            return Err(StoreError::Validation(format!(
                "Unknown criterion '{}' for rubric seq {}",
                s.criterion, rubric.seq
            )));
        }
    }

    let mut ordered = Vec::with_capacity(rubric.criteria.len());
    for c in &rubric.criteria {
        let s = by_id.get(c.id.as_str()).ok_or_else(|| {
            StoreError::Validation(format!(
                "Missing score for criterion '{}' in rubric seq {}",
                c.id, rubric.seq
            ))
        })?;
        if s.score < c.min || s.score > c.max {
            return Err(StoreError::Validation(format!(
                "Score {} for '{}' is outside [{}, {}]",
                s.score, c.id, c.min, c.max
            )));
        }
        if let Some(ref note) = s.note {
            if note.trim().is_empty() {
                return Err(StoreError::Validation(format!(
                    "Note for '{}' must be non-empty when provided",
                    c.id
                )));
            }
        }
        ordered.push((*s).clone());
    }
    Ok(ordered)
}

struct VerifiedAssessmentData {
    agent_id: String,
    rubrics: Vec<(AgentRubricEntry, Vec<u8>)>,
    assessments: Vec<(AgentAssessmentEntry, Vec<u8>)>,
}

fn verify_and_load_all(path: &Path, name: &str) -> Result<VerifiedAssessmentData, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let tile18_rec = load_matching_tile18_record(path, name)?;
    let expected_agent_id = format_agent_id(tile18_rec.agent_id);

    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut rubric_keys: BTreeMap<usize, String> = BTreeMap::new();
    let mut assessment_keys: BTreeMap<usize, String> = BTreeMap::new();

    for meta in docs {
        if let Some(rest) = meta.key.strip_prefix(AGENT_RUBRIC_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Invalid rubric key '{}'", meta.key))
            })?;
            rubric_keys.insert(seq, meta.key);
        } else if let Some(rest) = meta.key.strip_prefix(AGENT_ASSESSMENT_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Invalid assessment key '{}'", meta.key))
            })?;
            assessment_keys.insert(seq, meta.key);
        }
    }

    let mut rubrics: Vec<(AgentRubricEntry, Vec<u8>)> = Vec::with_capacity(rubric_keys.len());
    let mut prev_rubric_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (seq, key)) in rubric_keys.iter().enumerate() {
        if *seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Rubric stream gap detected: expected seq {}, found {} ({})",
                expected_seq, seq, key
            )));
        }
        let raw = read_document_record(path, key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::Validation(format!("Missing rubric record '{}'", key)))?;
        let entry: AgentRubricEntry = serde_json::from_slice(&raw)?;
        if entry.schema != AGENT_RUBRIC_SCHEMA || entry.version != AGENT_RUBRIC_VERSION {
            return Err(StoreError::Validation(format!(
                "Invalid rubric schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Rubric entry '{}' belongs to '{}' ({}), expected '{}' ({})",
                key, entry.agent_name, entry.agent_id, name, expected_agent_id
            )));
        }
        if entry.seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Rubric entry '{}' seq mismatch",
                key
            )));
        }
        let expected_prev = prev_rubric_bytes.as_ref().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Rubric prev_sha256 mismatch at '{}'",
                key
            )));
        }
        validate_rubric_fields(&entry.title, &entry.criteria)?;
        prev_rubric_bytes = Some(raw.clone());
        rubrics.push((entry, raw));
    }

    let mut assessments: Vec<(AgentAssessmentEntry, Vec<u8>)> =
        Vec::with_capacity(assessment_keys.len());
    let mut prev_assess_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (seq, key)) in assessment_keys.iter().enumerate() {
        if *seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Assessment stream gap detected: expected seq {}, found {} ({})",
                expected_seq, seq, key
            )));
        }
        let raw = read_document_record(path, key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::Validation(format!("Missing assessment record '{}'", key))
            })?;
        let entry: AgentAssessmentEntry = serde_json::from_slice(&raw)?;
        if entry.schema != AGENT_ASSESSMENT_SCHEMA || entry.version != AGENT_ASSESSMENT_VERSION {
            return Err(StoreError::Validation(format!(
                "Invalid assessment schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Assessment entry '{}' belongs to '{}' ({}), expected '{}' ({})",
                key, entry.agent_name, entry.agent_id, name, expected_agent_id
            )));
        }
        if entry.seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Assessment entry '{}' seq mismatch",
                key
            )));
        }
        let expected_prev = prev_assess_bytes.as_ref().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Assessment prev_sha256 mismatch at '{}'",
                key
            )));
        }
        let norm_sess = normalize_session_uuid(&entry.session_id)?;
        if norm_sess != entry.session_id {
            return Err(StoreError::Validation(format!(
                "Non-canonical session_id in '{}'",
                key
            )));
        }
        let (rubric_entry, rubric_bytes) = rubrics.get(entry.rubric_seq).ok_or_else(|| {
            StoreError::Validation(format!(
                "Assessment '{}' references missing rubric_seq {}",
                key, entry.rubric_seq
            ))
        })?;
        let expected_rubric_sha = sha256_hex(rubric_bytes);
        if entry.rubric_sha256 != expected_rubric_sha {
            return Err(StoreError::Validation(format!(
                "Assessment '{}' rubric_sha256 mismatch",
                key
            )));
        }
        validate_assessor_fields(
            &entry.assessor_kind,
            &entry.assessor_id,
            name,
            &expected_agent_id,
        )?;
        validate_and_order_scores(rubric_entry, &entry.scores, entry.summary.as_deref())?;

        prev_assess_bytes = Some(raw.clone());
        assessments.push((entry, raw));
    }

    Ok(VerifiedAssessmentData {
        agent_id: expected_agent_id,
        rubrics,
        assessments,
    })
}

/// Appends a new rubric version to `<root>/agents/<Name>.s3a` in Tile 23.
pub fn append_agent_rubric(
    root: &Path,
    name: &str,
    input: &AgentRubricInput,
) -> Result<AgentRubricEntry, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let criteria: Vec<RubricCriterion> = input
        .criteria
        .iter()
        .map(|c| RubricCriterion {
            id: c.id.clone(),
            description: c.description.clone(),
            min: c.min,
            max: c.max,
        })
        .collect();
    validate_rubric_fields(&input.title, &criteria)?;

    let data = verify_and_load_all(&path, name)?;
    let seq = data.rubrics.len();
    if seq > MAX_ASSESSMENT_SEQ {
        return Err(StoreError::Validation(
            "Rubric stream exceeded max seq 999999".to_string(),
        ));
    }
    let prev_sha256 = data.rubrics.last().map(|(_, b)| sha256_hex(b));
    let key = rubric_key(seq);

    let entry = AgentRubricEntry {
        schema: AGENT_RUBRIC_SCHEMA.to_string(),
        version: AGENT_RUBRIC_VERSION,
        agent_name: name.to_string(),
        agent_id: data.agent_id,
        seq,
        prev_sha256,
        title: input.title.clone(),
        criteria,
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

/// Appends a new assessment against an existing verified rubric version to Tile 23.
pub fn append_agent_assessment(
    root: &Path,
    name: &str,
    assessor: Assessor,
    session_id: &str,
    input: &AgentAssessmentInput,
) -> Result<AgentAssessmentEntry, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let norm_session = normalize_session_uuid(session_id)?;
    let data = verify_and_load_all(&path, name)?;

    let (assessor_kind, assessor_id) = match assessor {
        Assessor::SelfAssessment => ("self".to_string(), name.to_string()),
        Assessor::Human(id) => {
            let valid = validate_assessor_fields("human", &id, name, &data.agent_id)?;
            ("human".to_string(), valid)
        }
    };

    let (rubric_entry, rubric_bytes) = data.rubrics.get(input.rubric_seq).ok_or_else(|| {
        StoreError::Validation(format!(
            "Rubric version seq {} does not exist",
            input.rubric_seq
        ))
    })?;
    let rubric_sha256 = sha256_hex(rubric_bytes);

    let raw_scores: Vec<AssessmentScore> = input
        .scores
        .iter()
        .map(|s| AssessmentScore {
            criterion: s.criterion.clone(),
            score: s.score,
            note: s.note.clone(),
        })
        .collect();
    let ordered_scores =
        validate_and_order_scores(rubric_entry, &raw_scores, input.summary.as_deref())?;

    let seq = data.assessments.len();
    if seq > MAX_ASSESSMENT_SEQ {
        return Err(StoreError::Validation(
            "Assessment stream exceeded max seq 999999".to_string(),
        ));
    }
    let prev_sha256 = data.assessments.last().map(|(_, b)| sha256_hex(b));
    let key = assessment_key(seq);

    let entry = AgentAssessmentEntry {
        schema: AGENT_ASSESSMENT_SCHEMA.to_string(),
        version: AGENT_ASSESSMENT_VERSION,
        agent_name: name.to_string(),
        agent_id: data.agent_id,
        seq,
        prev_sha256,
        session_id: norm_session,
        rubric_seq: input.rubric_seq,
        rubric_sha256,
        assessor_kind,
        assessor_id,
        scores: ordered_scores,
        summary: input.summary.clone(),
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

/// Loads and verifies all rubric versions and assessments (optionally filtered by session UUID).
/// Works on both unsealed and sealed files.
pub fn load_agent_assessments(
    root: &Path,
    name: &str,
    session_id: Option<&str>,
) -> Result<AgentAssessmentView, StoreError> {
    let path = agent_file_path(root, name)?;
    let norm_sess = session_id.map(normalize_session_uuid).transpose()?;
    let data = verify_and_load_all(&path, name)?;

    let rubrics = data.rubrics.into_iter().map(|(e, _)| e).collect();
    let assessments = data
        .assessments
        .into_iter()
        .map(|(e, _)| e)
        .filter(|e| match &norm_sess {
            Some(s) => &e.session_id == s,
            None => true,
        })
        .collect();

    Ok(AgentAssessmentView {
        agent_name: name.to_string(),
        agent_id: data.agent_id,
        rubrics,
        assessments,
    })
}
