//! Short-term and long-term memory stored in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - Memory is an append-only record of agent notes; it grants NO permission and is never an approval.
//! - Every read verifies key shape, contiguous `seq` (`0..n`), `agent_name`, `agent_id`, `session_id`,
//!   and the `prev_sha256` hash chain, failing closed on any tampering or gap.
//! - Every write goes through `ensure_agent_file_writable` first.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::store::StoreError;

pub const AGENT_MEMORY_KEY_PREFIX: &str = "s3a-harness/agent/memory/";
pub const AGENT_MEMORY_LONG_PREFIX: &str = "s3a-harness/agent/memory/long/";
pub const AGENT_MEMORY_SHORT_PREFIX: &str = "s3a-harness/agent/memory/short/";
pub const AGENT_MEMORY_SCHEMA: &str = "s3a.agent.memory";
pub const AGENT_MEMORY_VERSION: u32 = 1;
pub const MAX_MEMORY_SEQ: usize = 999_999;

pub fn long_memory_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", AGENT_MEMORY_LONG_PREFIX, seq)
}

pub fn short_memory_key(session_id: &str, seq: usize) -> String {
    format!(
        "{}{}/{:06}.v1.json",
        AGENT_MEMORY_SHORT_PREFIX, session_id, seq
    )
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    LongTerm,
    ShortTerm,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentMemoryInput {
    pub text: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentMemoryEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub scope: MemoryScope,
    pub session_id: Option<String>,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub text: String,
    pub tags: Vec<String>,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentMemoryView {
    pub agent_name: String,
    pub agent_id: String,
    pub long_term: Vec<AgentMemoryEntry>,
    pub short_term: Vec<AgentMemoryEntry>,
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn normalize_session_uuid(raw: &str) -> Result<String, StoreError> {
    let parsed = Uuid::parse_str(raw.trim())
        .map_err(|e| StoreError::Validation(format!("Invalid session UUID '{}': {}", raw, e)))?;
    Ok(parsed.hyphenated().to_string())
}

pub(crate) fn parse_seq_filename(stem_and_ext: &str) -> Option<usize> {
    let num_str = stem_and_ext.strip_suffix(".v1.json")?;
    if num_str.len() != 6 || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    num_str.parse::<usize>().ok()
}

enum ParsedMemoryKey {
    Long(usize),
    Short(String, usize),
}

fn parse_memory_key(key: &str) -> Result<ParsedMemoryKey, StoreError> {
    if let Some(rest) = key.strip_prefix(AGENT_MEMORY_LONG_PREFIX) {
        if let Some(seq) = parse_seq_filename(rest) {
            return Ok(ParsedMemoryKey::Long(seq));
        }
        return Err(StoreError::Validation(format!(
            "Invalid long-term memory key '{}'",
            key
        )));
    }
    if let Some(rest) = key.strip_prefix(AGENT_MEMORY_SHORT_PREFIX) {
        let mut parts = rest.splitn(2, '/');
        if let (Some(sess), Some(file)) = (parts.next(), parts.next()) {
            if let Ok(norm_uuid) = normalize_session_uuid(sess) {
                if sess == norm_uuid {
                    if let Some(seq) = parse_seq_filename(file) {
                        return Ok(ParsedMemoryKey::Short(norm_uuid, seq));
                    }
                }
            }
        }
        return Err(StoreError::Validation(format!(
            "Invalid short-term memory key '{}'",
            key
        )));
    }
    Err(StoreError::Validation(format!(
        "Invalid memory key under {}: '{}'",
        AGENT_MEMORY_KEY_PREFIX, key
    )))
}

pub(crate) struct VerifiedStreams {
    pub(crate) agent_id: String,
    pub(crate) long_term: Vec<(AgentMemoryEntry, Vec<u8>)>,
    pub(crate) short_term: BTreeMap<String, Vec<(AgentMemoryEntry, Vec<u8>)>>,
}

pub(crate) fn verify_and_load_all_streams(
    path: &Path,
    name: &str,
) -> Result<VerifiedStreams, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let tile18_rec = load_matching_tile18_record(path, name)?;
    let expected_agent_id = format_agent_id(tile18_rec.agent_id);

    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut long_keys: BTreeMap<usize, String> = BTreeMap::new();
    let mut short_keys: BTreeMap<String, BTreeMap<usize, String>> = BTreeMap::new();

    for meta in docs {
        if !meta.key.starts_with(AGENT_MEMORY_KEY_PREFIX) {
            continue;
        }
        match parse_memory_key(&meta.key)? {
            ParsedMemoryKey::Long(seq) => {
                long_keys.insert(seq, meta.key);
            }
            ParsedMemoryKey::Short(sess, seq) => {
                short_keys.entry(sess).or_default().insert(seq, meta.key);
            }
        }
    }

    let verify_stream = |keys: &BTreeMap<usize, String>,
                         expected_scope: MemoryScope,
                         expected_session: Option<&str>|
     -> Result<Vec<(AgentMemoryEntry, Vec<u8>)>, StoreError> {
        let mut out = Vec::with_capacity(keys.len());
        let mut prev_bytes: Option<Vec<u8>> = None;

        for (expected_seq, (seq, key)) in keys.iter().enumerate() {
            if *seq != expected_seq {
                return Err(StoreError::Validation(format!(
                    "Memory stream gap detected: expected seq {}, found {} ({})",
                    expected_seq, seq, key
                )));
            }
            let raw = read_document_record(path, key)
                .map_err(StoreError::Validation)?
                .ok_or_else(|| {
                    StoreError::Validation(format!("Missing memory record for key '{}'", key))
                })?;
            let entry: AgentMemoryEntry = serde_json::from_slice(&raw)?;

            if entry.schema != AGENT_MEMORY_SCHEMA || entry.version != AGENT_MEMORY_VERSION {
                return Err(StoreError::Validation(format!(
                    "Invalid memory schema/version in '{}'",
                    key
                )));
            }
            if entry.agent_name != name || entry.agent_id != expected_agent_id {
                return Err(StoreError::Validation(format!(
                    "Memory entry '{}' belongs to '{}' ({}), expected '{}' ({})",
                    key, entry.agent_name, entry.agent_id, name, expected_agent_id
                )));
            }
            if entry.scope != expected_scope || entry.seq != expected_seq {
                return Err(StoreError::Validation(format!(
                    "Memory entry '{}' scope/seq mismatch",
                    key
                )));
            }
            if let Some(exp_sess) = expected_session {
                if entry.session_id.as_deref() != Some(exp_sess) {
                    return Err(StoreError::Validation(format!(
                        "Memory entry '{}' session_id mismatch",
                        key
                    )));
                }
            }
            let expected_prev = prev_bytes.as_ref().map(|b| sha256_hex(b));
            if entry.prev_sha256 != expected_prev {
                return Err(StoreError::Validation(format!(
                    "Memory prev_sha256 mismatch at '{}' (expected {:?}, got {:?})",
                    key, expected_prev, entry.prev_sha256
                )));
            }
            prev_bytes = Some(raw.clone());
            out.push((entry, raw));
        }
        Ok(out)
    };

    let long_term = verify_stream(&long_keys, MemoryScope::LongTerm, None)?;
    let mut short_term = BTreeMap::new();
    for (sess, map) in &short_keys {
        short_term.insert(
            sess.clone(),
            verify_stream(map, MemoryScope::ShortTerm, Some(sess.as_str()))?,
        );
    }

    Ok(VerifiedStreams {
        agent_id: expected_agent_id,
        long_term,
        short_term,
    })
}

/// Appends a verified memory entry to `<root>/agents/<Name>.s3a` in Tile 23.
pub fn append_agent_memory(
    root: &Path,
    name: &str,
    scope: MemoryScope,
    input: &AgentMemoryInput,
) -> Result<AgentMemoryEntry, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }

    // 1. Sealed-write guard (fails closed on sealed or unreadable files).
    ensure_agent_file_writable(&path)?;

    // 2. Validate input fields.
    if input.text.trim().is_empty() {
        return Err(StoreError::Validation(
            "Memory 'text' must be non-empty".to_string(),
        ));
    }
    let mut seen_tags = HashSet::new();
    for tag in &input.tags {
        if tag.trim().is_empty() {
            return Err(StoreError::Validation(
                "Memory tags must be non-empty strings".to_string(),
            ));
        }
        if !seen_tags.insert(tag.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate memory tag '{}'",
                tag
            )));
        }
    }
    let normalized_session = match (scope, input.session_id.as_deref()) {
        (MemoryScope::ShortTerm, None) => {
            return Err(StoreError::Validation(
                "Short-term memory requires --session <uuid>".to_string(),
            ));
        }
        (MemoryScope::ShortTerm, Some(s)) | (MemoryScope::LongTerm, Some(s)) => {
            Some(normalize_session_uuid(s)?)
        }
        (MemoryScope::LongTerm, None) => None,
    };

    // 3. Load and verify existing streams before appending.
    let streams = verify_and_load_all_streams(&path, name)?;
    let (next_seq, prev_sha256, key) = match scope {
        MemoryScope::LongTerm => {
            let seq = streams.long_term.len();
            if seq > MAX_MEMORY_SEQ {
                return Err(StoreError::Validation(
                    "Long-term memory stream exceeded max seq 999999".to_string(),
                ));
            }
            let prev = streams.long_term.last().map(|(_, bytes)| sha256_hex(bytes));
            (seq, prev, long_memory_key(seq))
        }
        MemoryScope::ShortTerm => {
            let sess = normalized_session.as_deref().unwrap();
            let existing = streams.short_term.get(sess);
            let seq = existing.map(|v| v.len()).unwrap_or(0);
            if seq > MAX_MEMORY_SEQ {
                return Err(StoreError::Validation(
                    "Short-term memory stream exceeded max seq 999999".to_string(),
                ));
            }
            let prev = existing
                .and_then(|v| v.last())
                .map(|(_, bytes)| sha256_hex(bytes));
            (seq, prev, short_memory_key(sess, seq))
        }
    };

    let entry = AgentMemoryEntry {
        schema: AGENT_MEMORY_SCHEMA.to_string(),
        version: AGENT_MEMORY_VERSION,
        agent_name: name.to_string(),
        agent_id: streams.agent_id,
        scope,
        session_id: normalized_session,
        seq: next_seq,
        prev_sha256,
        text: input.text.clone(),
        tags: input.tags.clone(),
        written_at_ms: now_ms(),
    };

    let bytes = serde_json::to_vec(&entry)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;

    Ok(entry)
}

/// Loads and verifies long-term memory and (optionally) one session's short-term memory.
/// Works on both unsealed and sealed files.
pub fn load_agent_memory(
    root: &Path,
    name: &str,
    session_id: Option<&str>,
) -> Result<AgentMemoryView, StoreError> {
    let path = agent_file_path(root, name)?;
    let norm_sess = session_id.map(normalize_session_uuid).transpose()?;
    let streams = verify_and_load_all_streams(&path, name)?;

    let long_term = streams.long_term.into_iter().map(|(e, _)| e).collect();
    let short_term = match norm_sess {
        Some(ref sess) => streams
            .short_term
            .get(sess)
            .map(|v| v.iter().map(|(e, _)| e.clone()).collect())
            .unwrap_or_default(),
        None => Vec::new(),
    };

    Ok(AgentMemoryView {
        agent_name: name.to_string(),
        agent_id: streams.agent_id,
        long_term,
        short_term,
    })
}

/// Lists sorted `(session_uuid, entry_count)` pairs for all short-term memory streams.
pub fn list_memory_sessions(root: &Path, name: &str) -> Result<Vec<(String, usize)>, StoreError> {
    let path = agent_file_path(root, name)?;
    let streams = verify_and_load_all_streams(&path, name)?;
    Ok(streams
        .short_term
        .into_iter()
        .map(|(sess, v)| (sess, v.len()))
        .collect())
}
