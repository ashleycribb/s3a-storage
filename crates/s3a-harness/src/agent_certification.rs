//! Pre-flight agent certification (Layer 1) and job-time scope check (Layer 2).
//!
//! Design rules:
//! - Certification checks a versioned task map supplied as data (the harness stays domain-neutral).
//! - Certification records grant NO permission and waive NO human gate.
//! - Pass or fail, every certification attempt is recorded in an append-only, Ed25519-signed
//!   archive at `<root>/certifications/<Name>.s3a` (ISO corrective-action trail).
//! - Surveillance detects manual, limits, rubric, or map-version drift and requires re-certification.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::ConcurrentTileWriter;
use serde::{Deserialize, Serialize};

use crate::agent_assessment::{load_agent_assessments, AgentRubricEntry};
use crate::agent_charter::{load_agent_charter_with_manual, tool_bit_for_name, AGENT_CHARTER_KEY};
use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::{agent_file_path, format_agent_id, load_matching_tile18_record};
use crate::store::StoreError;
use crate::{
    load_agent_bounds, load_signer_registry, normalize_signer_pubkey_hex, sign_pinned_contract,
    validate_signer_id, ContractSignatureEntry, JobContractEntry, JobContractInput,
    SignerRegistryView,
};

pub(crate) const CERT_RECORD_PREFIX: &str = "s3a-harness/certification/record/";
pub(crate) const CERT_RECORD_SCHEMA: &str = "s3a.agent.certification";
pub(crate) const CERT_RECORD_VERSION: u32 = 1;
pub const MAX_CERTIFICATION_SEQ: usize = 999_999;

pub fn certification_archive_path(root: &Path, name: &str) -> Result<PathBuf, StoreError> {
    let agent_path = agent_file_path(root, name)?;
    let file_name = agent_path
        .file_name()
        .ok_or_else(|| StoreError::Validation("Invalid agent file name".to_string()))?;
    Ok(root.join("certifications").join(file_name))
}

pub fn certification_record_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", CERT_RECORD_PREFIX, seq)
}

#[allow(clippy::too_many_arguments)]
pub fn certification_record_message(
    agent_name: &str,
    agent_id: &str,
    seq: usize,
    prev_sha256: Option<&str>,
    passed: bool,
    map_version: &str,
    manual_sha256: Option<&str>,
    limits_sha256: Option<&str>,
    certified_task_ids: &[String],
    human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    let tasks_joined = certified_task_ids.join(",");
    format!(
        "s3a.agent.certification.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq={}\n\
         prev_sha256={}\n\
         passed={}\n\
         map_version={}\n\
         manual_sha256={}\n\
         limits_sha256={}\n\
         tasks_sha256={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        agent_name,
        agent_id,
        seq,
        prev_sha256.unwrap_or("null"),
        passed,
        map_version,
        manual_sha256.unwrap_or("null"),
        limits_sha256.unwrap_or("null"),
        sha256_hex(tasks_joined.as_bytes()),
        human_id,
        public_key_hex
    )
    .into_bytes()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TaskMechanism {
    Code,
    Judgment,
    Generation,
    Human,
}

impl TaskMechanism {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskMechanism::Code => "code",
            TaskMechanism::Judgment => "judgment",
            TaskMechanism::Generation => "generation",
            TaskMechanism::Human => "human",
        }
    }

    fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "code" => Some(TaskMechanism::Code),
            "judgment" => Some(TaskMechanism::Judgment),
            "generation" => Some(TaskMechanism::Generation),
            "human" => Some(TaskMechanism::Human),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TaskMapEntry {
    pub task_id: String,
    #[serde(default)]
    pub required_verbs: Vec<String>,
    #[serde(default)]
    pub required_tools: Vec<String>,
    #[serde(default)]
    pub has_input: Vec<String>,
    #[serde(default)]
    pub has_output: Vec<String>,
    pub mechanism: TaskMechanism,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TaskMap {
    pub map_version: String,
    #[serde(default)]
    pub domain: String,
    pub tasks: Vec<TaskMapEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TokenBudget {
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RubricTrace {
    pub criterion_id: String,
    pub manual_section: String,
    pub task_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CertificationScopeInput {
    pub map_version: String,
    pub task_ids: Vec<String>,
    pub token_budget: TokenBudget,
    #[serde(default)]
    pub rubric_traces: Vec<RubricTrace>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificationGap {
    pub kind: String,
    pub task_id: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificationRecordEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub passed: bool,
    pub checks_run: Vec<String>,
    pub gaps: Vec<CertificationGap>,
    pub manual_sha256: Option<String>,
    pub limits_seq: Option<usize>,
    pub limits_sha256: Option<String>,
    pub rubric_seq: Option<usize>,
    pub rubric_sha256: Option<String>,
    pub map_version: String,
    pub certified_task_ids: Vec<String>,
    pub token_budget: TokenBudget,
    pub certifying_human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificationRecordView {
    pub entry: CertificationRecordEntry,
    pub record_sha256: String,
    pub signature_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentCertificationsView {
    pub agent_name: String,
    pub agent_id: String,
    pub currently_certified: bool,
    pub surveillance_triggers: Vec<String>,
    pub records: Vec<CertificationRecordView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StepTokenCost {
    pub step_id: String,
    pub task_id: String,
    pub mechanism: TaskMechanism,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BudgetComparison {
    pub budgeted_input_tokens: u64,
    pub budgeted_output_tokens: u64,
    pub spent_input_tokens: u64,
    pub spent_output_tokens: u64,
    pub within_budget: bool,
}

pub fn compare_budget_vs_spent(budget: &TokenBudget, steps: &[StepTokenCost]) -> BudgetComparison {
    let spent_input_tokens: u64 = steps.iter().map(|s| s.input_tokens).sum();
    let spent_output_tokens: u64 = steps.iter().map(|s| s.output_tokens).sum();
    BudgetComparison {
        budgeted_input_tokens: budget.max_input_tokens,
        budgeted_output_tokens: budget.max_output_tokens,
        spent_input_tokens,
        spent_output_tokens,
        within_budget: spent_input_tokens <= budget.max_input_tokens
            && spent_output_tokens <= budget.max_output_tokens,
    }
}

#[derive(Debug, Clone, Default)]
struct ParsedManualSection {
    name: String,
    tasks: Vec<String>,
    verbs: BTreeSet<String>,
    tools: BTreeSet<String>,
    inputs: BTreeSet<String>,
    outputs: BTreeSet<String>,
    mechanisms: Vec<TaskMechanism>,
    allow_rules: BTreeSet<String>,
    forbid_rules: BTreeSet<String>,
}

#[derive(Debug, Clone, Default)]
struct ParsedManual {
    sections: BTreeMap<String, ParsedManualSection>,
}

fn parse_csv_items(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_job_manual(text: &str) -> ParsedManual {
    let mut manual = ParsedManual::default();
    let mut current: Option<ParsedManualSection> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some(sec) = current.take() {
                manual.sections.insert(sec.name.clone(), sec);
            }
            let name = heading.trim().to_string();
            current = Some(ParsedManualSection {
                name,
                ..Default::default()
            });
            continue;
        }
        let Some(sec) = current.as_mut() else {
            continue;
        };
        if let Some((key_raw, val_raw)) = line.split_once(':') {
            let key = key_raw.trim().to_ascii_lowercase();
            let val = val_raw.trim();
            match key.as_str() {
                "task" | "tasks" => {
                    for item in parse_csv_items(val) {
                        sec.tasks.push(item);
                    }
                }
                "verb" | "verbs" => {
                    for item in parse_csv_items(val) {
                        sec.verbs.insert(item);
                    }
                }
                "tool" | "tools" => {
                    for item in parse_csv_items(val) {
                        sec.tools.insert(item);
                    }
                }
                "input" | "inputs" => {
                    for item in parse_csv_items(val) {
                        sec.inputs.insert(item);
                    }
                }
                "output" | "outputs" => {
                    for item in parse_csv_items(val) {
                        sec.outputs.insert(item);
                    }
                }
                "mechanism" => {
                    if let Some(m) = TaskMechanism::parse_str(val) {
                        sec.mechanisms.push(m);
                    }
                }
                "allow" | "must" => {
                    for item in parse_csv_items(val) {
                        sec.allow_rules.insert(item.to_ascii_lowercase());
                    }
                }
                "forbid" | "must_not" => {
                    for item in parse_csv_items(val) {
                        sec.forbid_rules.insert(item.to_ascii_lowercase());
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(sec) = current {
        manual.sections.insert(sec.name.clone(), sec);
    }
    manual
}

fn validate_signature_hex(sig_hex: &str) -> Result<Signature, StoreError> {
    if sig_hex.len() != 128
        || !sig_hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(StoreError::Validation(
            "Invalid signature_hex: must be 128 lowercase hex characters".to_string(),
        ));
    }
    let bytes = hex::decode(sig_hex)
        .map_err(|e| StoreError::Validation(format!("Invalid signature_hex: {}", e)))?;
    let arr: [u8; 64] = bytes
        .try_into()
        .map_err(|_| StoreError::Validation("Invalid signature_hex length".to_string()))?;
    Ok(Signature::from_bytes(&arr))
}

fn signature_status_for_entry(
    entry: &CertificationRecordEntry,
    registry: &SignerRegistryView,
) -> String {
    match registry
        .keys
        .iter()
        .find(|k| k.human_id == entry.human_id() && k.public_key_hex == entry.public_key_hex)
    {
        Some(k) if k.status == "active" => "verified".to_string(),
        Some(_) => "key_revoked".to_string(),
        None => "key_not_registered".to_string(),
    }
}

impl CertificationRecordEntry {
    fn human_id(&self) -> &str {
        &self.certifying_human_id
    }
}

type LoadedCertifications = Vec<(CertificationRecordEntry, Vec<u8>)>;

fn verify_and_load_certifications(
    cert_path: &Path,
    name: &str,
    expected_agent_id: &str,
) -> Result<LoadedCertifications, StoreError> {
    if !cert_path.exists() {
        return Ok(Vec::new());
    }
    let all_docs = list_all_documents(cert_path).map_err(StoreError::Validation)?;
    let mut seq_map: BTreeMap<usize, String> = BTreeMap::new();
    for meta in all_docs {
        if let Some(rest) = meta.key.strip_prefix(CERT_RECORD_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed certification key '{}'", meta.key))
            })?;
            if seq > MAX_CERTIFICATION_SEQ {
                return Err(StoreError::Validation(format!(
                    "Certification seq {} exceeds max {}",
                    seq, MAX_CERTIFICATION_SEQ
                )));
            }
            if seq_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate certification seq {}",
                    seq
                )));
            }
        }
    }

    let mut out = Vec::with_capacity(seq_map.len());
    for (expected_seq, (seq, key)) in seq_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Certification sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(cert_path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::NotFound(format!("Missing certification record '{}'", key))
            })?;
        let entry: CertificationRecordEntry =
            serde_json::from_slice(&bytes).map_err(StoreError::Json)?;
        if entry.schema != CERT_RECORD_SCHEMA || entry.version != CERT_RECORD_VERSION {
            return Err(StoreError::Validation(format!(
                "Unexpected certification schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Certification record '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Certification seq mismatch in '{}': expected {}, got {}",
                key, seq, entry.seq
            )));
        }
        let expected_prev = out.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Certification '{}' prev_sha256 mismatch",
                key
            )));
        }
        validate_signer_id(&entry.certifying_human_id)?;
        let norm_pk = normalize_signer_pubkey_hex(&entry.public_key_hex)?;
        if entry.public_key_hex != norm_pk {
            return Err(StoreError::Validation(format!(
                "Non-canonical public_key_hex in '{}'",
                key
            )));
        }
        let pk_bytes: [u8; 32] = hex::decode(&entry.public_key_hex)
            .map_err(|e| StoreError::Validation(format!("Invalid public_key_hex: {}", e)))?
            .try_into()
            .map_err(|_| StoreError::Validation("Invalid public_key_hex length".to_string()))?;
        let vk = VerifyingKey::from_bytes(&pk_bytes)
            .map_err(|e| StoreError::Validation(format!("Invalid Ed25519 public key: {}", e)))?;
        let sig = validate_signature_hex(&entry.signature_hex)?;
        let msg = certification_record_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.seq,
            entry.prev_sha256.as_deref(),
            entry.passed,
            &entry.map_version,
            entry.manual_sha256.as_deref(),
            entry.limits_sha256.as_deref(),
            &entry.certified_task_ids,
            &entry.certifying_human_id,
            &entry.public_key_hex,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!(
                "Certification signature '{}' verification failed: {}",
                key, e
            ))
        })?;
        out.push((entry, bytes));
    }
    Ok(out)
}

type LatestRubricInfo = (Option<usize>, Option<String>, Option<AgentRubricEntry>);

fn latest_rubric_info(root: &Path, name: &str) -> Result<LatestRubricInfo, StoreError> {
    let view = load_agent_assessments(root, name, None)?;
    match view.rubrics.last() {
        Some(r) => {
            let bytes = serde_json::to_vec(r).map_err(StoreError::Json)?;
            Ok((Some(r.seq), Some(sha256_hex(&bytes)), Some(r.clone())))
        }
        None => Ok((None, None, None)),
    }
}

/// Runs Layer 1 pre-flight certification checks against a versioned task map and scope statement,
/// and records the signed result (pass or fail) in `<root>/certifications/<Name>.s3a`.
pub fn certify_agent(
    root: &Path,
    name: &str,
    map: &TaskMap,
    scope: &CertificationScopeInput,
    certifying_human_id: &str,
    signing_key: &SigningKey,
) -> Result<CertificationRecordEntry, StoreError> {
    validate_signer_id(certifying_human_id)?;
    let agent_path = agent_file_path(root, name)?;
    if !agent_path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            agent_path.display()
        )));
    }
    let tile18 = load_matching_tile18_record(&agent_path, name)?;
    let agent_id = format_agent_id(tile18.agent_id);

    let registry = load_signer_registry(root)?;
    let signer_pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let reg_key = registry
        .keys
        .iter()
        .find(|k| k.human_id == certifying_human_id && k.status == "active")
        .ok_or_else(|| {
            StoreError::Validation(format!(
                "No active registered key for human '{}'",
                certifying_human_id
            ))
        })?;
    if reg_key.public_key_hex != signer_pk_hex {
        return Err(StoreError::Validation(format!(
            "Signing key does not match active registered key for human '{}'",
            certifying_human_id
        )));
    }

    let charter_and_manual = load_agent_charter_with_manual(root, name)?;
    let (charter_opt, manual_text_opt, manual_sha256) = match charter_and_manual {
        Some((ch, Some(text))) => {
            let hash = ch
                .job_manual
                .as_ref()
                .map(|m| m.sha256.clone())
                .unwrap_or_else(|| sha256_hex(text.as_bytes()));
            (Some(ch), Some(text), Some(hash))
        }
        Some((ch, None)) => (Some(ch), None, None),
        None => (None, None, None),
    };

    let limits_view = load_agent_bounds(root, name)?;
    let limits_seq = limits_view.current_seq;
    let limits_sha256 = limits_view.current_sha256.clone();

    let (rubric_seq, rubric_sha256, latest_rubric) = latest_rubric_info(root, name)?;

    let mut checks_run: Vec<String> = Vec::new();
    let mut gaps: Vec<CertificationGap> = Vec::new();

    // 1. Standard / map version & task lookup
    checks_run.push("map_version_match".to_string());
    if scope.map_version.trim().is_empty() || scope.map_version != map.map_version {
        gaps.push(CertificationGap {
            kind: "map_version_mismatch".to_string(),
            task_id: None,
            detail: format!(
                "Scope map_version '{}' does not match supplied task map version '{}'",
                scope.map_version, map.map_version
            ),
        });
    }

    checks_run.push("task_map_lookup".to_string());
    let mut map_by_id: HashMap<&str, &TaskMapEntry> = HashMap::new();
    for entry in &map.tasks {
        map_by_id.insert(entry.task_id.as_str(), entry);
    }

    if scope.task_ids.is_empty() {
        gaps.push(CertificationGap {
            kind: "empty_scope".to_string(),
            task_id: None,
            detail: "Certified scope must name at least one task_id".to_string(),
        });
    }

    let mut seen_scope_tasks = HashSet::new();
    let mut scoped_tasks: Vec<&TaskMapEntry> = Vec::new();
    for tid in &scope.task_ids {
        if !seen_scope_tasks.insert(tid.as_str()) {
            gaps.push(CertificationGap {
                kind: "duplicate_task_id".to_string(),
                task_id: Some(tid.clone()),
                detail: format!("Duplicate task_id '{}' in scope statement", tid),
            });
            continue;
        }
        match map_by_id.get(tid.as_str()) {
            Some(task) => scoped_tasks.push(task),
            None => gaps.push(CertificationGap {
                kind: "unknown_task_id".to_string(),
                task_id: Some(tid.clone()),
                detail: format!(
                    "Task ID '{}' is not present on task map version '{}'",
                    tid, map.map_version
                ),
            }),
        }
    }

    // 2. Human-mechanism exclusion
    checks_run.push("human_mechanism_exclusion".to_string());
    for task in &scoped_tasks {
        if task.mechanism == TaskMechanism::Human {
            gaps.push(CertificationGap {
                kind: "human_mechanism_forbidden".to_string(),
                task_id: Some(task.task_id.clone()),
                detail: format!(
                    "Task '{}' has mechanism 'human' and cannot be inside an agent's certified scope",
                    task.task_id
                ),
            });
        }
    }

    // 3. Manual coverage, IO, consistency, mechanism
    checks_run.push("manual_coverage".to_string());
    checks_run.push("limits_and_tile18_masks".to_string());
    checks_run.push("manual_consistency_and_io".to_string());
    checks_run.push("cheapest_sufficient_mechanism".to_string());

    if limits_view.current.is_none() {
        gaps.push(CertificationGap {
            kind: "no_signed_limits".to_string(),
            task_id: None,
            detail: format!("No signed limits recorded for agent '{}'", name),
        });
    } else if limits_view.current_signature_status.as_deref() != Some("verified") {
        gaps.push(CertificationGap {
            kind: "limits_not_verified".to_string(),
            task_id: None,
            detail: format!(
                "Signed limits for agent '{}' have status '{:?}'",
                name, limits_view.current_signature_status
            ),
        });
    }

    let parsed_manual = match &manual_text_opt {
        Some(text) => parse_job_manual(text),
        None => {
            gaps.push(CertificationGap {
                kind: "missing_manual".to_string(),
                task_id: None,
                detail: format!("Agent '{}' has no job manual in charter", name),
            });
            ParsedManual::default()
        }
    };

    // Map each task_id -> sections in manual that declare it (either via `task:` or section heading).
    let mut sections_for_task: HashMap<String, Vec<&ParsedManualSection>> = HashMap::new();
    for sec in parsed_manual.sections.values() {
        if sec.tasks.is_empty() {
            sections_for_task
                .entry(sec.name.clone())
                .or_default()
                .push(sec);
        } else {
            for t in &sec.tasks {
                sections_for_task.entry(t.clone()).or_default().push(sec);
            }
        }
    }

    let mut allow_all: BTreeSet<String> = BTreeSet::new();
    let mut forbid_all: BTreeSet<String> = BTreeSet::new();
    let mut max_required_mech = TaskMechanism::Code;

    for task in &scoped_tasks {
        if task.mechanism != TaskMechanism::Human && task.mechanism > max_required_mech {
            max_required_mech = task.mechanism;
        }
        let secs = sections_for_task
            .get(&task.task_id)
            .cloned()
            .unwrap_or_default();
        if secs.is_empty() {
            gaps.push(CertificationGap {
                kind: "missing_task_in_manual".to_string(),
                task_id: Some(task.task_id.clone()),
                detail: format!(
                    "Job manual does not define a section for task '{}'",
                    task.task_id
                ),
            });
            continue;
        }

        let mut task_verbs = BTreeSet::new();
        let mut task_tools = BTreeSet::new();
        let mut task_inputs = BTreeSet::new();
        let mut task_outputs = BTreeSet::new();
        let mut task_mechs = Vec::new();

        for sec in &secs {
            task_verbs.extend(sec.verbs.iter().cloned());
            task_tools.extend(sec.tools.iter().cloned());
            task_inputs.extend(sec.inputs.iter().cloned());
            task_outputs.extend(sec.outputs.iter().cloned());
            task_mechs.extend(sec.mechanisms.iter().copied());
            allow_all.extend(sec.allow_rules.iter().cloned());
            forbid_all.extend(sec.forbid_rules.iter().cloned());
        }

        for verb in &task.required_verbs {
            if !task_verbs.contains(verb) {
                gaps.push(CertificationGap {
                    kind: "missing_verb".to_string(),
                    task_id: Some(task.task_id.clone()),
                    detail: format!(
                        "Task '{}' requires verb '{}' which is missing from the job manual",
                        task.task_id, verb
                    ),
                });
            }
        }

        for tool in &task.required_tools {
            if !task_tools.contains(tool) {
                gaps.push(CertificationGap {
                    kind: "missing_tool".to_string(),
                    task_id: Some(task.task_id.clone()),
                    detail: format!(
                        "Task '{}' requires tool '{}' which is missing from the job manual",
                        task.task_id, tool
                    ),
                });
            }
            let permitted_tile18 = match tool_bit_for_name(tool) {
                Some(bit) => {
                    (tile18.denied_tool_mask & bit) == 0 && (tile18.allowed_tool_mask & bit) != 0
                }
                None => false,
            };
            let in_charter = charter_opt
                .as_ref()
                .is_some_and(|ch| ch.tools.iter().any(|t| t == tool));
            if !permitted_tile18 || !in_charter {
                gaps.push(CertificationGap {
                    kind: "unpermitted_tool".to_string(),
                    task_id: Some(task.task_id.clone()),
                    detail: format!(
                        "Tool '{}' required by task '{}' is not permitted by Tile 18 masks and charter",
                        tool, task.task_id
                    ),
                });
            }
        }

        for inp in &task.has_input {
            if !task_inputs.contains(inp) {
                gaps.push(CertificationGap {
                    kind: "io_mismatch".to_string(),
                    task_id: Some(task.task_id.clone()),
                    detail: format!(
                        "Task '{}' requires input '{}' (has_input) missing from manual",
                        task.task_id, inp
                    ),
                });
            }
        }

        for out in &task.has_output {
            if !task_outputs.contains(out) {
                gaps.push(CertificationGap {
                    kind: "io_mismatch".to_string(),
                    task_id: Some(task.task_id.clone()),
                    detail: format!(
                        "Task '{}' requires output '{}' (has_output) missing from manual",
                        task.task_id, out
                    ),
                });
            }
        }

        if task_mechs.is_empty() {
            gaps.push(CertificationGap {
                kind: "missing_mechanism".to_string(),
                task_id: Some(task.task_id.clone()),
                detail: format!(
                    "Task '{}' does not declare a mechanism in the job manual",
                    task.task_id
                ),
            });
        } else {
            let unique_mechs: BTreeSet<TaskMechanism> = task_mechs.iter().copied().collect();
            if unique_mechs.len() > 1 {
                gaps.push(CertificationGap {
                    kind: "contradictory_rules".to_string(),
                    task_id: Some(task.task_id.clone()),
                    detail: format!(
                        "Task '{}' declares conflicting mechanisms in the manual",
                        task.task_id
                    ),
                });
            }
            for declared in unique_mechs {
                if task.mechanism != TaskMechanism::Human && declared > task.mechanism {
                    gaps.push(CertificationGap {
                        kind: "mechanism_too_expensive".to_string(),
                        task_id: Some(task.task_id.clone()),
                        detail: format!(
                            "Task '{}' declares '{}' where cheapest sufficient mechanism is '{}'",
                            task.task_id,
                            declared.as_str(),
                            task.mechanism.as_str()
                        ),
                    });
                }
            }
        }
    }

    for rule in allow_all.intersection(&forbid_all) {
        gaps.push(CertificationGap {
            kind: "contradictory_rules".to_string(),
            task_id: None,
            detail: format!(
                "Contradictory manual rules within certified scope for '{}'",
                rule
            ),
        });
    }

    if max_required_mech >= TaskMechanism::Judgment && scope.token_budget.max_input_tokens == 0 {
        gaps.push(CertificationGap {
            kind: "token_budget_insufficient".to_string(),
            task_id: None,
            detail: "Scope includes judgment/generation tasks but max_input_tokens is 0"
                .to_string(),
        });
    }
    if max_required_mech == TaskMechanism::Generation && scope.token_budget.max_output_tokens == 0 {
        gaps.push(CertificationGap {
            kind: "token_budget_insufficient".to_string(),
            task_id: None,
            detail: "Scope includes generation tasks but max_output_tokens is 0".to_string(),
        });
    }

    // 4. Rubric traceability
    checks_run.push("rubric_traceability".to_string());
    if let Some(rubric) = &latest_rubric {
        let trace_by_crit: HashMap<&str, &RubricTrace> = scope
            .rubric_traces
            .iter()
            .map(|t| (t.criterion_id.as_str(), t))
            .collect();
        for crit in &rubric.criteria {
            match trace_by_crit.get(crit.id.as_str()) {
                None => {
                    gaps.push(CertificationGap {
                        kind: "untraceable_rubric_criterion".to_string(),
                        task_id: None,
                        detail: format!(
                            "Rubric criterion '{}' does not trace to any manual section and task",
                            crit.id
                        ),
                    });
                }
                Some(trace) => {
                    if !parsed_manual.sections.contains_key(&trace.manual_section) {
                        gaps.push(CertificationGap {
                            kind: "untraceable_rubric_criterion".to_string(),
                            task_id: Some(trace.task_id.clone()),
                            detail: format!(
                                "Rubric criterion '{}' references unknown manual section '{}'",
                                crit.id, trace.manual_section
                            ),
                        });
                    }
                    if !map_by_id.contains_key(trace.task_id.as_str())
                        || !seen_scope_tasks.contains(trace.task_id.as_str())
                    {
                        gaps.push(CertificationGap {
                            kind: "untraceable_rubric_criterion".to_string(),
                            task_id: Some(trace.task_id.clone()),
                            detail: format!(
                                "Rubric criterion '{}' references task '{}' outside map/scope",
                                crit.id, trace.task_id
                            ),
                        });
                    }
                }
            }
        }
    }

    let passed = gaps.is_empty();

    // Persist append-only signed certification record (pass or fail).
    let cert_path = certification_archive_path(root, name)?;
    if !cert_path.exists() {
        if let Some(parent) = cert_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _writer = ConcurrentTileWriter::create(&cert_path)?;
    }
    let existing = verify_and_load_certifications(&cert_path, name, &agent_id)?;
    let seq = existing.len();
    if seq > MAX_CERTIFICATION_SEQ {
        return Err(StoreError::Validation(format!(
            "Certification sequence limit ({}) exceeded",
            MAX_CERTIFICATION_SEQ
        )));
    }
    let prev_sha256 = existing.last().map(|(_, b)| sha256_hex(b));
    let msg = certification_record_message(
        name,
        &agent_id,
        seq,
        prev_sha256.as_deref(),
        passed,
        &scope.map_version,
        manual_sha256.as_deref(),
        limits_sha256.as_deref(),
        &scope.task_ids,
        certifying_human_id,
        &signer_pk_hex,
    );
    let signature_hex = hex::encode(signing_key.sign(&msg).to_bytes());
    let entry = CertificationRecordEntry {
        schema: CERT_RECORD_SCHEMA.to_string(),
        version: CERT_RECORD_VERSION,
        agent_name: name.to_string(),
        agent_id,
        seq,
        prev_sha256,
        passed,
        checks_run,
        gaps,
        manual_sha256,
        limits_seq,
        limits_sha256,
        rubric_seq,
        rubric_sha256,
        map_version: scope.map_version.clone(),
        certified_task_ids: scope.task_ids.clone(),
        token_budget: scope.token_budget.clone(),
        certifying_human_id: certifying_human_id.to_string(),
        public_key_hex: signer_pk_hex,
        registry_key_seq: reg_key.add_seq,
        signature_hex,
        written_at_ms: now_ms(),
    };

    let bytes = serde_json::to_vec(&entry).map_err(StoreError::Json)?;
    write_document_record_kind(
        &cert_path,
        DOC_KIND_JSON,
        &certification_record_key(seq),
        &bytes,
    )
    .map_err(StoreError::Validation)?;

    // Note: keep charter key referenced only for consistency if needed; we already verified via loader.
    let _ = AGENT_CHARTER_KEY;

    Ok(entry)
}

/// Loads all certification records for an agent and evaluates surveillance currency.
pub fn load_agent_certifications(
    root: &Path,
    name: &str,
    expected_map_version: Option<&str>,
) -> Result<AgentCertificationsView, StoreError> {
    let agent_path = agent_file_path(root, name)?;
    if !agent_path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            agent_path.display()
        )));
    }
    let tile18 = load_matching_tile18_record(&agent_path, name)?;
    let agent_id = format_agent_id(tile18.agent_id);
    let cert_path = certification_archive_path(root, name)?;
    let records_raw = verify_and_load_certifications(&cert_path, name, &agent_id)?;
    let registry = load_signer_registry(root)?;

    let records: Vec<CertificationRecordView> = records_raw
        .into_iter()
        .map(|(entry, bytes)| {
            let record_sha256 = sha256_hex(&bytes);
            let signature_status = signature_status_for_entry(&entry, &registry);
            CertificationRecordView {
                entry,
                record_sha256,
                signature_status,
            }
        })
        .collect();

    let mut surveillance_triggers: Vec<String> = Vec::new();
    let mut currently_certified = false;

    if let Some(latest) = records.last() {
        if !latest.entry.passed {
            surveillance_triggers.push("latest_certification_failed".to_string());
        } else if latest.signature_status != "verified" {
            surveillance_triggers.push("certification_signature_not_verified".to_string());
        } else {
            let current_manual_sha = load_agent_charter_with_manual(root, name)
                .ok()
                .flatten()
                .and_then(|(ch, _)| ch.job_manual.map(|m| m.sha256));
            if current_manual_sha != latest.entry.manual_sha256 {
                surveillance_triggers.push("manual_changed".to_string());
            }

            let current_limits_sha = load_agent_bounds(root, name)
                .ok()
                .and_then(|v| v.current_sha256);
            if current_limits_sha != latest.entry.limits_sha256 {
                surveillance_triggers.push("limits_changed".to_string());
            }

            let (_, current_rubric_sha, _) = latest_rubric_info(root, name)?;
            if current_rubric_sha != latest.entry.rubric_sha256 {
                surveillance_triggers.push("rubric_changed".to_string());
            }

            if let Some(exp_ver) = expected_map_version {
                if exp_ver != latest.entry.map_version {
                    surveillance_triggers.push("map_version_changed".to_string());
                }
            }

            currently_certified = surveillance_triggers.is_empty();
        }
    } else {
        surveillance_triggers.push("no_certification_recorded".to_string());
    }

    Ok(AgentCertificationsView {
        agent_name: name.to_string(),
        agent_id,
        currently_certified,
        surveillance_triggers,
        records,
    })
}

/// Layer 2 job-time scope check at contract signing.
/// Refuses out-of-scope tasks or stale/missing certifications and routes back to Layer 1.
pub fn add_certified_contract(
    root: &Path,
    name: &str,
    input: &JobContractInput,
    task_id: &str,
    expected_map_version: Option<&str>,
    principal_human_id: &str,
    signing_key: &SigningKey,
) -> Result<(JobContractEntry, ContractSignatureEntry), StoreError> {
    let view = load_agent_certifications(root, name, expected_map_version)?;
    if !view.currently_certified {
        return Err(StoreError::Validation(format!(
            "Agent '{}' is not currently certified (triggers: {}); run Layer 1 `agent certify` first",
            name,
            view.surveillance_triggers.join(", ")
        )));
    }
    let latest = view.records.last().ok_or_else(|| {
        StoreError::Validation(format!(
            "No certification record for agent '{}'; run Layer 1 `agent certify` first",
            name
        ))
    })?;
    if !latest.entry.certified_task_ids.iter().any(|t| t == task_id) {
        return Err(StoreError::Validation(format!(
            "Task '{}' is outside agent '{}' certified scope (map version '{}'); extend manual and re-certify via Layer 1",
            task_id, name, latest.entry.map_version
        )));
    }

    sign_pinned_contract(root, name, input, principal_human_id, signing_key)
}
