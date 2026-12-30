//! Durable single-use sign-off nonce log stored in Tile 23 (`<root>/humans/signoff-nonces.s3a`).
//!
//! Design rules:
//! - Every nonce record is stored via `s3a_engine::document::write_document_record_kind` with
//!   `DOC_KIND_JSON` under `s3a-harness/human/signoff-nonce/<seq>.v1.json`.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `prev_sha256` chains,
//!   valid `human_id`, non-empty `nonce`, and canonical 64-hex `args_sha256`.
//! - Before opening or writing an existing nonce file, `ensure_s3a_writable` is called;
//!   a missing file may be created with `ConcurrentTileWriter::create`.
//! - Durable read, replay check, and append run under an exclusive in-process mutex plus
//!   an atomic cross-process lock file (`create_new`), failing closed on any contention
//!   timeout, I/O error, seal, or corruption.
//! - Private keys or seeds are never stored here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::ConcurrentTileWriter;
use serde::{Deserialize, Serialize};

use crate::agent_memory::{parse_seq_filename, sha256_hex};
use crate::named_agent::ensure_s3a_writable;
use crate::store::StoreError;
use crate::validate_signer_id;

pub const SIGNOFF_NONCE_PREFIX: &str = "s3a-harness/human/signoff-nonce/";
pub const SIGNOFF_NONCE_SCHEMA: &str = "s3a.human.signoff-nonce";
pub const SIGNOFF_NONCE_VERSION: u32 = 1;
pub const MAX_SIGNOFF_NONCE_SEQ: usize = 999_999;

const LOCK_TIMEOUT: Duration = Duration::from_secs(2);
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(5);

pub fn signoff_nonce_record_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", SIGNOFF_NONCE_PREFIX, seq)
}

pub fn signoff_nonces_path(root: &Path) -> PathBuf {
    root.join("humans").join("signoff-nonces.s3a")
}

fn signoff_nonces_lock_path(root: &Path) -> PathBuf {
    root.join("humans").join(".signoff-nonces.lock")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignOffNonceEntry {
    pub schema: String,
    pub version: u32,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub human_id: String,
    pub nonce: String,
    pub agent_id: String,
    pub action: String,
    pub args_sha256: String,
    pub expires_at: u64,
    pub used_at: u64,
}

pub(crate) struct SignOffNonceInput<'a> {
    pub(crate) human_id: &'a str,
    pub(crate) nonce: &'a str,
    pub(crate) agent_id: &'a str,
    pub(crate) action: &'a str,
    pub(crate) args_sha256: &'a str,
    pub(crate) expires_at: u64,
    pub(crate) used_at: u64,
}

struct NonceStoreState {
    entries: Vec<SignOffNonceEntry>,
    used: HashSet<String>,
    last_sha256: Option<String>,
}

fn process_lock_for(root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let canonical = std::fs::canonicalize(root)
        .unwrap_or_else(|_| root.to_path_buf())
        .join("humans");
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(canonical)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

struct FileLockGuard {
    path: PathBuf,
    _file: File,
}

impl FileLockGuard {
    fn acquire(lock_path: &Path) -> Result<Self, String> {
        let deadline = Instant::now() + LOCK_TIMEOUT;
        loop {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(lock_path)
            {
                Ok(file) => {
                    return Ok(Self {
                        path: lock_path.to_path_buf(),
                        _file: file,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "sign-off nonce store lock '{}' is held by another process",
                            lock_path.display()
                        ));
                    }
                    std::thread::sleep(LOCK_POLL_INTERVAL);
                }
                Err(e) => {
                    return Err(format!(
                        "cannot acquire sign-off nonce store lock '{}': {}",
                        lock_path.display(),
                        e
                    ));
                }
            }
        }
    }
}

impl Drop for FileLockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn validate_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn verify_and_load_nonces(path: &Path) -> Result<NonceStoreState, StoreError> {
    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut seq_keys: BTreeMap<usize, String> = BTreeMap::new();
    for meta in docs {
        if let Some(rest) = meta.key.strip_prefix(SIGNOFF_NONCE_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Invalid sign-off nonce record key '{}'", meta.key))
            })?;
            seq_keys.insert(seq, meta.key);
        }
    }

    let mut entries = Vec::with_capacity(seq_keys.len());
    let mut used = HashSet::with_capacity(seq_keys.len());
    let mut prev_bytes: Option<Vec<u8>> = None;

    for (expected_seq, (seq, key)) in seq_keys.iter().enumerate() {
        if *seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Sign-off nonce chain gap: expected seq {}, found {} ({})",
                expected_seq, seq, key
            )));
        }
        let raw = read_document_record(path, key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::Validation(format!("Missing sign-off nonce record '{}'", key))
            })?;
        let entry: SignOffNonceEntry = serde_json::from_slice(&raw)?;
        if entry.schema != SIGNOFF_NONCE_SCHEMA || entry.version != SIGNOFF_NONCE_VERSION {
            return Err(StoreError::Validation(format!(
                "Invalid sign-off nonce schema/version in '{}'",
                key
            )));
        }
        if entry.seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Sign-off nonce entry '{}' seq mismatch",
                key
            )));
        }
        let expected_prev = prev_bytes.as_ref().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Sign-off nonce prev_sha256 mismatch at '{}'",
                key
            )));
        }
        validate_signer_id(&entry.human_id)?;
        if entry.nonce.is_empty() {
            return Err(StoreError::Validation(format!(
                "Empty sign-off nonce in '{}'",
                key
            )));
        }
        if !validate_sha256_hex(&entry.args_sha256) {
            return Err(StoreError::Validation(format!(
                "Invalid args_sha256 in sign-off nonce '{}'",
                key
            )));
        }
        let nonce_key = format!("{}:{}", entry.human_id, entry.nonce);
        if !used.insert(nonce_key) {
            return Err(StoreError::Validation(format!(
                "Duplicate sign-off nonce for '{}' at '{}'",
                entry.human_id, key
            )));
        }
        prev_bytes = Some(raw);
        entries.push(entry);
    }

    let last_sha256 = prev_bytes.as_ref().map(|b| sha256_hex(b));
    Ok(NonceStoreState {
        entries,
        used,
        last_sha256,
    })
}

/// Loads and verifies all used sign-off nonces from `<root>/humans/signoff-nonces.s3a`.
/// A missing nonce file returns an empty list; a present but unverifiable file returns `Err`.
pub fn load_signoff_nonces(root: &Path) -> Result<Vec<SignOffNonceEntry>, StoreError> {
    let path = signoff_nonces_path(root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let state = verify_and_load_nonces(&path)?;
    Ok(state.entries)
}

/// Atomically verifies that `(human_id, nonce)` has not been used and appends it to
/// `<root>/humans/signoff-nonces.s3a`. Fails closed on any error, seal, corruption, or lock contention.
pub(crate) fn check_and_record_nonce(
    root: &Path,
    input: &SignOffNonceInput<'_>,
) -> Result<(), String> {
    validate_signer_id(input.human_id).map_err(|e| e.to_string())?;
    if input.nonce.is_empty() {
        return Err("sign-off nonce must not be empty".to_string());
    }
    if !validate_sha256_hex(input.args_sha256) {
        return Err("sign-off args_sha256 must be 64 lowercase hex characters".to_string());
    }

    let proc_lock = process_lock_for(root);
    let _proc_guard = proc_lock.lock().unwrap_or_else(|e| e.into_inner());

    let path = signoff_nonces_path(root);
    if path.exists() {
        ensure_s3a_writable(&path).map_err(|e| e.to_string())?;
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "cannot create sign-off nonce directory '{}': {}",
                parent.display(),
                e
            )
        })?;
    }

    let lock_path = signoff_nonces_lock_path(root);
    let _file_guard = FileLockGuard::acquire(&lock_path)?;

    let state = if path.exists() {
        ensure_s3a_writable(&path).map_err(|e| e.to_string())?;
        verify_and_load_nonces(&path)
            .map_err(|e| format!("sign-off nonce store unverifiable: {e}"))?
    } else {
        NonceStoreState {
            entries: Vec::new(),
            used: HashSet::new(),
            last_sha256: None,
        }
    };

    let nonce_key = format!("{}:{}", input.human_id, input.nonce);
    if state.used.contains(&nonce_key) {
        return Err("sign-off already used".to_string());
    }

    let seq = state.entries.len();
    if seq > MAX_SIGNOFF_NONCE_SEQ {
        return Err("sign-off nonce store exceeded max seq 999999".to_string());
    }

    if !path.exists() {
        let _writer = ConcurrentTileWriter::create(&path).map_err(|e| {
            format!(
                "cannot create sign-off nonce store '{}': {}",
                path.display(),
                e
            )
        })?;
    }

    let key = signoff_nonce_record_key(seq);
    let entry = SignOffNonceEntry {
        schema: SIGNOFF_NONCE_SCHEMA.to_string(),
        version: SIGNOFF_NONCE_VERSION,
        seq,
        prev_sha256: state.last_sha256,
        human_id: input.human_id.to_string(),
        nonce: input.nonce.to_string(),
        agent_id: input.agent_id.to_string(),
        action: input.action.to_string(),
        args_sha256: input.args_sha256.to_string(),
        expires_at: input.expires_at,
        used_at: input.used_at,
    };
    let bytes = serde_json::to_vec(&entry)
        .map_err(|e| format!("failed to serialize sign-off nonce entry: {e}"))?;
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(|e| format!("failed to append sign-off nonce: {e}"))?;

    Ok(())
}
