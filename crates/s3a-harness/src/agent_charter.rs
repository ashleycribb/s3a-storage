//! Named agent charter & job manual storage in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - The charter describes the job; it NEVER grants any permission or alters enforcement.
//! - Tile 18 (`AgentRegistryRecord`) remains untouched and authoritative.
//! - Sealed agent files fail closed on `set_agent_charter`; reads succeed on sealed files.

use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use s3a_core::document::{DOC_KIND_GENERIC_KV, DOC_KIND_JSON};
use s3a_engine::document::{read_document_record, write_document_record_kind};
use s3a_pack_scholar::records::{
    TOOL_CREDENTIAL_EXPORT, TOOL_CROSSREF_QUERY, TOOL_EXPORT_SNAPSHOT, TOOL_EXTRACT_CLAIMS,
    TOOL_MUTATE_GRAPH, TOOL_OPENALEX_QUERY, TOOL_PUBLISH, TOOL_READ_FILE, TOOL_SYNTHESIZE_EVIDENCE,
    TOOL_TA_SUPERVISOR_CALL,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::store::StoreError;

pub const AGENT_CHARTER_KEY: &str = "s3a-harness/agent/charter.v1.json";
pub const AGENT_JOB_MANUAL_KEY: &str = "s3a-harness/agent/job_manual.v1.md";
pub const AGENT_CHARTER_SCHEMA: &str = "s3a.agent.charter";
pub const AGENT_CHARTER_VERSION: u32 = 1;

/// Exact mapping from charter tool names to Tile 18 `TOOL_*` bitmasks in `s3a_pack_scholar::records`.
pub const TOOL_NAME_MAP: &[(&str, u32)] = &[
    ("read_file", TOOL_READ_FILE),
    ("openalex_query", TOOL_OPENALEX_QUERY),
    ("extract_claims", TOOL_EXTRACT_CLAIMS),
    ("synthesize_evidence", TOOL_SYNTHESIZE_EVIDENCE),
    ("crossref_query", TOOL_CROSSREF_QUERY),
    ("export_snapshot", TOOL_EXPORT_SNAPSHOT),
    ("ta_supervisor_call", TOOL_TA_SUPERVISOR_CALL),
    ("mutate_graph", TOOL_MUTATE_GRAPH),
    ("publish", TOOL_PUBLISH),
    ("credential_export", TOOL_CREDENTIAL_EXPORT),
];

pub fn tool_bit_for_name(name: &str) -> Option<u32> {
    TOOL_NAME_MAP
        .iter()
        .find(|(k, _)| *k == name)
        .map(|(_, bit)| *bit)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentCharterInput {
    pub principal: String,
    pub job_description: String,
    pub prime_directive: String,
    pub goals: Vec<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobManualMeta {
    pub key: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentCharter {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub principal: String,
    pub job_description: String,
    pub prime_directive: String,
    pub goals: Vec<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub job_manual: Option<JobManualMeta>,
    pub written_at_ms: u64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn validate_non_empty(label: &str, value: &str) -> Result<(), StoreError> {
    if value.trim().is_empty() {
        return Err(StoreError::Validation(format!(
            "Charter field '{}' must be a non-empty string",
            label
        )));
    }
    Ok(())
}

/// Validates and stores an agent charter (and optional job manual) into Tile 23 of `<root>/agents/<Name>.s3a`.
pub fn set_agent_charter(
    root: &Path,
    name: &str,
    input: &AgentCharterInput,
    manual: Option<&str>,
    replace: bool,
) -> Result<AgentCharter, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }

    // Fail closed if the agent file is sealed or unverifiable.
    ensure_agent_file_writable(&path)?;

    // Validate required text fields.
    validate_non_empty("principal", &input.principal)?;
    validate_non_empty("job_description", &input.job_description)?;
    validate_non_empty("prime_directive", &input.prime_directive)?;

    if input.goals.is_empty() {
        return Err(StoreError::Validation(
            "Charter field 'goals' must contain at least one item".to_string(),
        ));
    }
    for goal in &input.goals {
        validate_non_empty("goals[]", goal)?;
    }

    let mut seen_skills = HashSet::new();
    for skill in &input.skills {
        validate_non_empty("skills[]", skill)?;
        if !seen_skills.insert(skill.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate skill '{}' in charter",
                skill
            )));
        }
    }

    // Read Tile 18 record for this named agent and check tool masks.
    let tile18_rec = load_matching_tile18_record(&path, name)?;

    let mut seen_tools = HashSet::new();
    for tool_name in &input.tools {
        if !seen_tools.insert(tool_name.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate tool '{}' in charter",
                tool_name
            )));
        }
        let bit = tool_bit_for_name(tool_name).ok_or_else(|| {
            StoreError::Validation(format!("Unknown tool '{}' in charter", tool_name))
        })?;
        if (tile18_rec.denied_tool_mask & bit) != 0 || (tile18_rec.allowed_tool_mask & bit) == 0 {
            return Err(StoreError::Validation(format!(
                "Tool '{}' is not permitted by Tile 18 masks for agent '{}'",
                tool_name, name
            )));
        }
    }

    // Check replace rule before writing anything.
    let existing =
        read_document_record(&path, AGENT_CHARTER_KEY).map_err(StoreError::Validation)?;
    if existing.is_some() && !replace {
        return Err(StoreError::Validation(format!(
            "Charter already exists in {}; pass --replace to overwrite",
            path.display()
        )));
    }

    // Write manual first if provided; otherwise job_manual is None.
    let job_manual = match manual {
        Some(text) => {
            let bytes = text.as_bytes();
            write_document_record_kind(&path, DOC_KIND_GENERIC_KV, AGENT_JOB_MANUAL_KEY, bytes)
                .map_err(StoreError::Validation)?;
            Some(JobManualMeta {
                key: AGENT_JOB_MANUAL_KEY.to_string(),
                bytes: bytes.len() as u64,
                sha256: sha256_hex(bytes),
            })
        }
        None => None,
    };

    let charter = AgentCharter {
        schema: AGENT_CHARTER_SCHEMA.to_string(),
        version: AGENT_CHARTER_VERSION,
        agent_name: name.to_string(),
        agent_id: format_agent_id(tile18_rec.agent_id),
        principal: input.principal.clone(),
        job_description: input.job_description.clone(),
        prime_directive: input.prime_directive.clone(),
        goals: input.goals.clone(),
        skills: input.skills.clone(),
        tools: input.tools.clone(),
        job_manual,
        written_at_ms: now_ms(),
    };

    let charter_bytes = serde_json::to_vec(&charter)?;
    write_document_record_kind(&path, DOC_KIND_JSON, AGENT_CHARTER_KEY, &charter_bytes)
        .map_err(StoreError::Validation)?;

    Ok(charter)
}

/// Loads the stored charter and (if referenced) verifies and returns the job manual text.
pub fn load_agent_charter_with_manual(
    root: &Path,
    name: &str,
) -> Result<Option<(AgentCharter, Option<String>)>, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }

    let Some(raw_charter) =
        read_document_record(&path, AGENT_CHARTER_KEY).map_err(StoreError::Validation)?
    else {
        return Ok(None);
    };

    let charter: AgentCharter = serde_json::from_slice(&raw_charter)?;

    // NA-10: the loader used to verify only the job manual. A stored
    // charter is a record like any other: its schema, agent binding,
    // and tools are load-checked too, or a tampered charter loads
    // silently. (Vectors err_charter_bad_schema, err_charter_wrong_agent,
    // and err_charter_tile18_tools exposed this.)
    if charter.schema != AGENT_CHARTER_SCHEMA || charter.version != AGENT_CHARTER_VERSION {
        return Err(StoreError::Validation(format!(
            "Invalid charter schema/version in '{}'",
            AGENT_CHARTER_KEY
        )));
    }
    let tile18_rec = load_matching_tile18_record(&path, name)?;
    if charter.agent_name != name || charter.agent_id != format_agent_id(tile18_rec.agent_id) {
        return Err(StoreError::Validation(format!(
            "Charter '{}' does not belong to agent '{}'",
            charter.agent_name, name
        )));
    }
    for tool_name in &charter.tools {
        let bit = tool_bit_for_name(tool_name).ok_or_else(|| {
            StoreError::Validation(format!("Unknown tool '{}' in charter", tool_name))
        })?;
        if (tile18_rec.denied_tool_mask & bit) != 0 || (tile18_rec.allowed_tool_mask & bit) == 0 {
            return Err(StoreError::Validation(format!(
                "Tool '{}' is not permitted by Tile 18 masks for agent '{}'",
                tool_name, name
            )));
        }
    }

    let manual_text = match &charter.job_manual {
        None => None,
        Some(meta) => {
            let raw_manual = read_document_record(&path, &meta.key)
                .map_err(StoreError::Validation)?
                .ok_or_else(|| {
                    StoreError::Validation(format!(
                        "Charter references missing job manual key '{}'",
                        meta.key
                    ))
                })?;
            if raw_manual.len() as u64 != meta.bytes {
                return Err(StoreError::Validation(format!(
                    "Job manual byte length mismatch: expected {}, got {}",
                    meta.bytes,
                    raw_manual.len()
                )));
            }
            let actual_sha = sha256_hex(&raw_manual);
            if actual_sha != meta.sha256 {
                return Err(StoreError::Validation(format!(
                    "Job manual SHA-256 mismatch: expected {}, got {}",
                    meta.sha256, actual_sha
                )));
            }
            let text = String::from_utf8(raw_manual).map_err(|e| {
                StoreError::Validation(format!("Job manual is not valid UTF-8: {}", e))
            })?;
            Some(text)
        }
    };

    Ok(Some((charter, manual_text)))
}

/// Loads the stored charter from `<root>/agents/<Name>.s3a`, verifying manual integrity if present.
pub fn load_agent_charter(root: &Path, name: &str) -> Result<Option<AgentCharter>, StoreError> {
    Ok(load_agent_charter_with_manual(root, name)?.map(|(c, _)| c))
}
