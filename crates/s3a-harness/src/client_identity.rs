//! Client identity record stored in Tile 23 (`<root>/client/identity.s3a`).
//!
//! Design rules:
//! - Records the client name and project number/name for one harness root; grants NO permission.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `prev_sha256` chains,
//!   and field invariants, failing closed on any tampering or gap.
//! - Every write calls `ensure_agent_file_writable` first.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::ConcurrentTileWriter;
use serde::{Deserialize, Serialize};

use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::ensure_agent_file_writable;
use crate::store::StoreError;

pub const CLIENT_IDENTITY_PREFIX: &str = "s3a-harness/client/identity/";
pub const CLIENT_IDENTITY_SCHEMA: &str = "s3a.harness.client";
pub const CLIENT_IDENTITY_VERSION: u32 = 1;
pub const MAX_CLIENT_IDENTITY_SEQ: usize = 999_999;

pub fn client_identity_record_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", CLIENT_IDENTITY_PREFIX, seq)
}

pub fn client_identity_path(root: &Path) -> PathBuf {
    root.join("client").join("identity.s3a")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClientIdentityInput {
    pub client_name: String,
    pub project_number: Option<String>,
    pub project_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientIdentityEntry {
    pub schema: String,
    pub version: u32,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub client_name: String,
    pub project_number: Option<String>,
    pub project_name: Option<String>,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientIdentityView {
    pub current: Option<ClientIdentityEntry>,
    pub current_seq: Option<usize>,
    pub current_sha256: Option<String>,
    pub history: Vec<ClientIdentityEntry>,
}

fn validate_text_field(label: &str, value: &str) -> Result<(), StoreError> {
    let char_count = value.chars().count();
    if char_count == 0 || char_count > 200 {
        return Err(StoreError::Validation(format!(
            "{} must be 1-200 characters",
            label
        )));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(StoreError::Validation(format!(
            "{} must not contain control characters",
            label
        )));
    }
    if value.trim() != value {
        return Err(StoreError::Validation(format!(
            "{} must not have leading or trailing whitespace",
            label
        )));
    }
    Ok(())
}

fn validate_project_number(value: &str) -> Result<(), StoreError> {
    if value.is_empty() || value.len() > 64 {
        return Err(StoreError::Validation(
            "project_number must be 1-64 characters".to_string(),
        ));
    }
    if value.starts_with('.') || value.starts_with('/') {
        return Err(StoreError::Validation(
            "project_number must not start with '.' or '/'".to_string(),
        ));
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
    {
        return Err(StoreError::Validation(format!(
            "Invalid project_number '{}': allowed characters are [A-Za-z0-9._/-]",
            value
        )));
    }
    Ok(())
}

fn validate_input_fields(
    client_name: &str,
    project_number: Option<&str>,
    project_name: Option<&str>,
) -> Result<(), StoreError> {
    validate_text_field("client_name", client_name)?;
    if let Some(num) = project_number {
        validate_project_number(num)?;
    }
    if let Some(pname) = project_name {
        validate_text_field("project_name", pname)?;
    }
    if project_number.is_none() && project_name.is_none() {
        return Err(StoreError::Validation(
            "At least one of project_number or project_name is required".to_string(),
        ));
    }
    Ok(())
}

pub fn load_client_identity(root: &Path) -> Result<ClientIdentityView, StoreError> {
    let path = client_identity_path(root);
    if !path.exists() {
        return Ok(ClientIdentityView {
            current: None,
            current_seq: None,
            current_sha256: None,
            history: Vec::new(),
        });
    }

    let docs = list_all_documents(&path).map_err(StoreError::Validation)?;
    let mut seq_keys: BTreeMap<usize, String> = BTreeMap::new();
    for meta in docs {
        if let Some(rest) = meta.key.strip_prefix(CLIENT_IDENTITY_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Invalid client identity key '{}'", meta.key))
            })?;
            seq_keys.insert(seq, meta.key);
        }
    }

    let mut history = Vec::with_capacity(seq_keys.len());
    let mut prev_bytes: Option<Vec<u8>> = None;

    for (expected_seq, (seq, key)) in seq_keys.iter().enumerate() {
        if *seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Client identity sequence gap: expected seq {}, found {} ({})",
                expected_seq, seq, key
            )));
        }
        let raw = read_document_record(&path, key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::Validation(format!("Missing client identity record '{}'", key))
            })?;
        let entry: ClientIdentityEntry = serde_json::from_slice(&raw)?;
        if entry.schema != CLIENT_IDENTITY_SCHEMA || entry.version != CLIENT_IDENTITY_VERSION {
            return Err(StoreError::Validation(format!(
                "Invalid client identity schema/version in '{}'",
                key
            )));
        }
        if entry.seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Client identity entry '{}' seq mismatch",
                key
            )));
        }
        let expected_prev = prev_bytes.as_ref().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Client identity prev_sha256 mismatch at '{}'",
                key
            )));
        }
        validate_input_fields(
            &entry.client_name,
            entry.project_number.as_deref(),
            entry.project_name.as_deref(),
        )?;

        prev_bytes = Some(raw);
        history.push(entry);
    }

    let current_sha256 = prev_bytes.as_ref().map(|b| sha256_hex(b));
    let current = history.last().cloned();
    let current_seq = current.as_ref().map(|e| e.seq);

    Ok(ClientIdentityView {
        current,
        current_seq,
        current_sha256,
        history,
    })
}

pub fn set_client_identity(
    root: &Path,
    input: &ClientIdentityInput,
) -> Result<ClientIdentityEntry, StoreError> {
    validate_input_fields(
        &input.client_name,
        input.project_number.as_deref(),
        input.project_name.as_deref(),
    )?;

    let path = client_identity_path(root);
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _writer = ConcurrentTileWriter::create(&path)?;
    }
    ensure_agent_file_writable(&path)?;

    let view = load_client_identity(root)?;
    if let Some(cur) = &view.current {
        if cur.client_name == input.client_name
            && cur.project_number == input.project_number
            && cur.project_name == input.project_name
        {
            return Err(StoreError::Validation(
                "Client identity has no change from current entry".to_string(),
            ));
        }
    }

    let next_seq = view.history.len();
    if next_seq > MAX_CLIENT_IDENTITY_SEQ {
        return Err(StoreError::Validation(format!(
            "Client identity sequence limit ({}) exceeded",
            MAX_CLIENT_IDENTITY_SEQ
        )));
    }

    let entry = ClientIdentityEntry {
        schema: CLIENT_IDENTITY_SCHEMA.to_string(),
        version: CLIENT_IDENTITY_VERSION,
        seq: next_seq,
        prev_sha256: view.current_sha256,
        client_name: input.client_name.clone(),
        project_number: input.project_number.clone(),
        project_name: input.project_name.clone(),
        written_at_ms: now_ms(),
    };

    let bytes = serde_json::to_vec(&entry)?;
    let key = client_identity_record_key(next_seq);
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;

    Ok(entry)
}
