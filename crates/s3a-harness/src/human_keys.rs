//! Human Ed25519 public key registry stored in Tile 23 (`<root>/humans/registry.s3a`).
//!
//! Design rules:
//! - The registry records human public keys and revocations; it grants NO permission and is not
//!   wired into `EnforcementGate` in this module.
//! - Private keys or seeds are NEVER stored in any `.s3a` file, log, or output.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `prev_sha256` chains,
//!   valid `human_id` and Ed25519 public keys, and state-machine invariants.
//! - Every write calls `ensure_agent_file_writable` first.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use ed25519_dalek::{SigningKey, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::ConcurrentTileWriter;
use serde::{Deserialize, Serialize};

use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::ensure_agent_file_writable;
use crate::store::StoreError;

pub const HUMAN_KEY_PREFIX: &str = "s3a-harness/human/key/";
pub const HUMAN_KEY_SCHEMA: &str = "s3a.human.key";
pub const HUMAN_KEY_VERSION: u32 = 1;
pub const MAX_HUMAN_KEY_SEQ: usize = 999_999;

pub fn human_key_record_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", HUMAN_KEY_PREFIX, seq)
}

pub fn human_registry_path(root: &Path) -> PathBuf {
    root.join("humans").join("registry.s3a")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HumanKeyEntry {
    pub schema: String,
    pub version: u32,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub action: String,
    pub human_id: String,
    pub public_key_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HumanKeyStatus {
    pub human_id: String,
    pub public_key_hex: String,
    pub add_seq: usize,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HumanKeyRegistryView {
    pub entries: Vec<HumanKeyEntry>,
    pub keys: Vec<HumanKeyStatus>,
}

pub(crate) fn validate_human_id(human_id: &str) -> Result<(), StoreError> {
    if human_id.is_empty() || human_id.len() > 128 {
        return Err(StoreError::Validation(
            "human_id must be 1-128 characters".to_string(),
        ));
    }
    if human_id.starts_with('.') {
        return Err(StoreError::Validation(
            "human_id must not start with '.'".to_string(),
        ));
    }
    if !human_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'@' || b == b'-')
    {
        return Err(StoreError::Validation(format!(
            "Invalid human_id '{}': allowed characters are [A-Za-z0-9._@-]",
            human_id
        )));
    }
    Ok(())
}

pub(crate) fn normalize_and_validate_pubkey_hex(raw: &str) -> Result<String, StoreError> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(StoreError::Validation(
            "Public key must be 64 hex characters (32 bytes)".to_string(),
        ));
    }
    let decoded = hex::decode(trimmed)
        .map_err(|e| StoreError::Validation(format!("Invalid public key hex: {}", e)))?;
    let arr: [u8; 32] = decoded
        .try_into()
        .map_err(|_| StoreError::Validation("Public key must be 32 bytes".to_string()))?;
    VerifyingKey::from_bytes(&arr).map_err(|e| {
        StoreError::Validation(format!("Invalid Ed25519 verifying key point: {}", e))
    })?;
    Ok(trimmed.to_ascii_lowercase())
}

/// Loads an Ed25519 `SigningKey` from a 64-hex-char `.key` file.
/// On Unix, refuses key files with any group/other permission bits (`0o077`).
pub fn load_signing_key_file(path: &Path) -> Result<SigningKey, StoreError> {
    let meta = std::fs::metadata(path).map_err(|e| {
        StoreError::Validation(format!("cannot read key '{}': {}", path.display(), e))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(StoreError::Validation(format!(
                "private key '{}' has insecure permissions {:04o} (must be 0600 or stricter)",
                path.display(),
                mode
            )));
        }
    }
    let _ = meta;
    let raw = std::fs::read_to_string(path).map_err(|e| {
        StoreError::Validation(format!("cannot read key '{}': {}", path.display(), e))
    })?;
    let bytes = hex::decode(raw.trim()).map_err(|e| {
        StoreError::Validation(format!("invalid hex in key '{}': {}", path.display(), e))
    })?;
    let sk_bytes: [u8; 32] = bytes.try_into().map_err(|_| {
        StoreError::Validation(format!(
            "private key '{}' must be 32 bytes (64 hex chars)",
            path.display()
        ))
    })?;
    Ok(SigningKey::from_bytes(&sk_bytes))
}

/// Loads and validates a 64-hex-char Ed25519 `.pub` file, returning lowercase hex.
pub fn load_public_key_hex_file(path: &Path) -> Result<String, StoreError> {
    let raw = std::fs::read_to_string(path).map_err(|e| {
        StoreError::Validation(format!(
            "cannot read public key '{}': {}",
            path.display(),
            e
        ))
    })?;
    normalize_and_validate_pubkey_hex(&raw)
}

pub(crate) struct RegistryState {
    pub(crate) entries_with_bytes: Vec<(HumanKeyEntry, Vec<u8>)>,
    pub(crate) keys: Vec<HumanKeyStatus>,
    pub(crate) active_by_human: HashMap<String, (String, usize)>,
    pub(crate) owner_of_pubkey: HashMap<String, String>,
    pub(crate) revoked_pubkeys: HashSet<String>,
}

pub(crate) fn verify_and_load_registry(path: &Path) -> Result<RegistryState, StoreError> {
    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut seq_keys: BTreeMap<usize, String> = BTreeMap::new();
    for meta in docs {
        if let Some(rest) = meta.key.strip_prefix(HUMAN_KEY_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Invalid human key record key '{}'", meta.key))
            })?;
            seq_keys.insert(seq, meta.key);
        }
    }

    let mut entries_with_bytes = Vec::with_capacity(seq_keys.len());
    let mut keys: Vec<HumanKeyStatus> = Vec::new();
    let mut active_by_human: HashMap<String, (String, usize)> = HashMap::new();
    let mut owner_of_pubkey: HashMap<String, String> = HashMap::new();
    let mut revoked_pubkeys: HashSet<String> = HashSet::new();
    let mut prev_bytes: Option<Vec<u8>> = None;

    for (expected_seq, (seq, key)) in seq_keys.iter().enumerate() {
        if *seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Human key registry gap: expected seq {}, found {} ({})",
                expected_seq, seq, key
            )));
        }
        let raw = read_document_record(path, key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::Validation(format!("Missing human key record '{}'", key)))?;
        let entry: HumanKeyEntry = serde_json::from_slice(&raw)?;
        if entry.schema != HUMAN_KEY_SCHEMA || entry.version != HUMAN_KEY_VERSION {
            return Err(StoreError::Validation(format!(
                "Invalid human key schema/version in '{}'",
                key
            )));
        }
        if entry.seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Human key entry '{}' seq mismatch",
                key
            )));
        }
        let expected_prev = prev_bytes.as_ref().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Human key prev_sha256 mismatch at '{}'",
                key
            )));
        }
        validate_human_id(&entry.human_id)?;
        let norm_pk = normalize_and_validate_pubkey_hex(&entry.public_key_hex)?;
        if entry.public_key_hex != norm_pk {
            return Err(StoreError::Validation(format!(
                "Non-canonical public_key_hex in '{}'",
                key
            )));
        }

        match entry.action.as_str() {
            "add" => {
                if revoked_pubkeys.contains(&entry.public_key_hex) {
                    return Err(StoreError::Validation(format!(
                        "Revoked public key re-added at '{}'",
                        key
                    )));
                }
                if let Some(existing_owner) = owner_of_pubkey.get(&entry.public_key_hex) {
                    return Err(StoreError::Validation(format!(
                        "Duplicate public key at '{}' (already owned by '{}')",
                        key, existing_owner
                    )));
                }
                if active_by_human.contains_key(&entry.human_id) {
                    return Err(StoreError::Validation(format!(
                        "Second active key for '{}' at '{}'",
                        entry.human_id, key
                    )));
                }
                active_by_human.insert(
                    entry.human_id.clone(),
                    (entry.public_key_hex.clone(), entry.seq),
                );
                owner_of_pubkey.insert(entry.public_key_hex.clone(), entry.human_id.clone());
                keys.push(HumanKeyStatus {
                    human_id: entry.human_id.clone(),
                    public_key_hex: entry.public_key_hex.clone(),
                    add_seq: entry.seq,
                    status: "active".to_string(),
                });
            }
            "revoke" => {
                let is_active_match = active_by_human
                    .get(&entry.human_id)
                    .map(|(pk, _)| pk == &entry.public_key_hex)
                    .unwrap_or(false);
                if !is_active_match {
                    return Err(StoreError::Validation(format!(
                        "Revoke of inactive key at '{}'",
                        key
                    )));
                }
                active_by_human.remove(&entry.human_id);
                revoked_pubkeys.insert(entry.public_key_hex.clone());
                if let Some(st) = keys.iter_mut().find(|k| {
                    k.human_id == entry.human_id && k.public_key_hex == entry.public_key_hex
                }) {
                    st.status = "revoked".to_string();
                }
            }
            other => {
                return Err(StoreError::Validation(format!(
                    "Invalid human key action '{}' at '{}'",
                    other, key
                )));
            }
        }

        prev_bytes = Some(raw.clone());
        entries_with_bytes.push((entry, raw));
    }

    Ok(RegistryState {
        entries_with_bytes,
        keys,
        active_by_human,
        owner_of_pubkey,
        revoked_pubkeys,
    })
}

/// Registers a new active Ed25519 public key for `human_id` in `<root>/humans/registry.s3a`.
/// Creates `<root>/humans/registry.s3a` via `ConcurrentTileWriter::create` if missing.
pub fn add_human_key(
    root: &Path,
    human_id: &str,
    public_key_hex: &str,
) -> Result<HumanKeyEntry, StoreError> {
    validate_human_id(human_id)?;
    let norm_pk = normalize_and_validate_pubkey_hex(public_key_hex)?;

    let path = human_registry_path(root);
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _writer = ConcurrentTileWriter::create(&path)?;
    }
    ensure_agent_file_writable(&path)?;

    let state = verify_and_load_registry(&path)?;
    if state.revoked_pubkeys.contains(&norm_pk) {
        return Err(StoreError::Validation(
            "Revoked public key can never be added again".to_string(),
        ));
    }
    if let Some(owner) = state.owner_of_pubkey.get(&norm_pk) {
        return Err(StoreError::Validation(format!(
            "Public key already registered to '{}'",
            owner
        )));
    }
    if state.active_by_human.contains_key(human_id) {
        return Err(StoreError::Validation(format!(
            "Human '{}' already has an active key; revoke it first",
            human_id
        )));
    }

    let seq = state.entries_with_bytes.len();
    if seq > MAX_HUMAN_KEY_SEQ {
        return Err(StoreError::Validation(
            "Human key registry exceeded max seq 999999".to_string(),
        ));
    }
    let prev_sha256 = state.entries_with_bytes.last().map(|(_, b)| sha256_hex(b));
    let key = human_key_record_key(seq);

    let entry = HumanKeyEntry {
        schema: HUMAN_KEY_SCHEMA.to_string(),
        version: HUMAN_KEY_VERSION,
        seq,
        prev_sha256,
        action: "add".to_string(),
        human_id: human_id.to_string(),
        public_key_hex: norm_pk,
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

/// Revokes an active Ed25519 public key for `human_id` in `<root>/humans/registry.s3a`.
pub fn revoke_human_key(
    root: &Path,
    human_id: &str,
    public_key_hex: &str,
) -> Result<HumanKeyEntry, StoreError> {
    validate_human_id(human_id)?;
    let norm_pk = normalize_and_validate_pubkey_hex(public_key_hex)?;

    let path = human_registry_path(root);
    ensure_agent_file_writable(&path)?;

    let state = verify_and_load_registry(&path)?;
    let is_active = state
        .active_by_human
        .get(human_id)
        .map(|(pk, _)| pk == &norm_pk)
        .unwrap_or(false);
    if !is_active {
        return Err(StoreError::Validation(format!(
            "Key is not active for human '{}'",
            human_id
        )));
    }

    let seq = state.entries_with_bytes.len();
    if seq > MAX_HUMAN_KEY_SEQ {
        return Err(StoreError::Validation(
            "Human key registry exceeded max seq 999999".to_string(),
        ));
    }
    let prev_sha256 = state.entries_with_bytes.last().map(|(_, b)| sha256_hex(b));
    let key = human_key_record_key(seq);

    let entry = HumanKeyEntry {
        schema: HUMAN_KEY_SCHEMA.to_string(),
        version: HUMAN_KEY_VERSION,
        seq,
        prev_sha256,
        action: "revoke".to_string(),
        human_id: human_id.to_string(),
        public_key_hex: norm_pk,
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

/// Loads and verifies all entries from `<root>/humans/registry.s3a`.
/// A missing registry file returns an empty view; a present but unverifiable file returns `Err`.
pub fn load_human_keys(root: &Path) -> Result<HumanKeyRegistryView, StoreError> {
    let path = human_registry_path(root);
    if !path.exists() {
        return Ok(HumanKeyRegistryView {
            entries: Vec::new(),
            keys: Vec::new(),
        });
    }
    let state = verify_and_load_registry(&path)?;
    let entries = state
        .entries_with_bytes
        .into_iter()
        .map(|(e, _)| e)
        .collect();
    Ok(HumanKeyRegistryView {
        entries,
        keys: state.keys,
    })
}
