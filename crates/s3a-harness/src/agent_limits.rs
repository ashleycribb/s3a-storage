//! Signed, append-only read/write/egress limits stored in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - Limits only narrow; they never grant permissions, approvals, or gate bypasses.
//! - No limits recorded means every read, write, and egress check is denied.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `agent_name`, `agent_id`,
//!   `prev_sha256` chains, path/host rules, and Ed25519 signatures.
//! - Every write goes through `ensure_agent_file_writable` first.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use serde::{Deserialize, Serialize};

use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::proxy::HostAllowlist;
use crate::sandbox::{Sandbox, SandboxError};
use crate::store::StoreError;
use crate::{
    load_signer_registry, normalize_signer_pubkey_hex, validate_signer_id, SignerRegistryView,
};

pub const AGENT_LIMITS_PREFIX: &str = "s3a-harness/agent/limits/";
pub const AGENT_LIMITS_SCHEMA: &str = "s3a.agent.limits";
pub const AGENT_LIMITS_VERSION: u32 = 1;
pub const MAX_LIMITS_SEQ: usize = 999_999;
pub const MAX_LIMIT_ENTRIES_PER_LIST: usize = 256;

pub fn agent_limits_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", AGENT_LIMITS_PREFIX, seq)
}

fn list_sha256(items: &[String]) -> String {
    let mut buf = String::new();
    for item in items {
        buf.push_str(item);
        buf.push('\n');
    }
    sha256_hex(buf.as_bytes())
}

#[allow(clippy::too_many_arguments)]
pub fn agent_limits_message(
    agent_name: &str,
    agent_id: &str,
    seq: usize,
    prev_sha256: Option<&str>,
    read_paths: &[String],
    write_paths: &[String],
    egress_hosts: &[String],
    human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    format!(
        "s3a.agent.limits.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq={}\n\
         prev_sha256={}\n\
         read_paths_sha256={}\n\
         write_paths_sha256={}\n\
         egress_hosts_sha256={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        agent_name,
        agent_id,
        seq,
        prev_sha256.unwrap_or("null"),
        list_sha256(read_paths),
        list_sha256(write_paths),
        list_sha256(egress_hosts),
        human_id,
        public_key_hex
    )
    .into_bytes()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AgentLimitsInput {
    pub read_paths: Vec<String>,
    pub write_paths: Vec<String>,
    pub egress_hosts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentLimitsEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub read_paths: Vec<String>,
    pub write_paths: Vec<String>,
    pub egress_hosts: Vec<String>,
    pub human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentLimitsHistoryEntry {
    pub entry: AgentLimitsEntry,
    pub sha256: String,
    pub signature_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentLimitsView {
    pub agent_name: String,
    pub agent_id: String,
    pub current: Option<AgentLimitsEntry>,
    pub current_seq: Option<usize>,
    pub current_sha256: Option<String>,
    pub current_signature_status: Option<String>,
    pub history: Vec<AgentLimitsHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitDenied {
    NoLimitsRecorded,
    OutsideReadPaths(String),
    OutsideWritePaths(String),
    HostNotAllowed(String),
    SandboxViolation(String),
}

impl fmt::Display for LimitDenied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LimitDenied::NoLimitsRecorded => write!(f, "no limits recorded"),
            LimitDenied::OutsideReadPaths(p) => {
                write!(f, "outside declared read paths: {}", p)
            }
            LimitDenied::OutsideWritePaths(p) => {
                write!(f, "outside declared write paths: {}", p)
            }
            LimitDenied::HostNotAllowed(h) => {
                write!(f, "host not in declared egress hosts: {}", h)
            }
            LimitDenied::SandboxViolation(msg) => {
                write!(f, "sandbox violation: {}", msg)
            }
        }
    }
}

impl std::error::Error for LimitDenied {}

pub(crate) fn validate_declared_path(p: &str) -> Result<(), StoreError> {
    if p.is_empty() || p.len() > 512 {
        return Err(StoreError::Validation(format!(
            "Invalid limit path '{}': length must be 1..=512",
            p
        )));
    }
    if p.starts_with('/')
        || p.contains('\\')
        || p.contains(':')
        || p.contains('\0')
        || p.chars().any(|c| c.is_control())
    {
        return Err(StoreError::Validation(format!(
            "Invalid limit path '{}': must be root-relative '/'-separated without '\\', ':', or control characters",
            p
        )));
    }
    for comp in p.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(StoreError::Validation(format!(
                "Invalid limit path '{}': empty, '.', or '..' component not permitted",
                p
            )));
        }
    }
    Ok(())
}

pub(crate) fn validate_path_list(paths: &[String], kind: &str) -> Result<(), StoreError> {
    if paths.len() > MAX_LIMIT_ENTRIES_PER_LIST {
        return Err(StoreError::Validation(format!(
            "{} exceeds maximum of {} entries",
            kind, MAX_LIMIT_ENTRIES_PER_LIST
        )));
    }
    let mut seen = HashSet::with_capacity(paths.len());
    for p in paths {
        validate_declared_path(p)?;
        if !seen.insert(p.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate entry '{}' in {}",
                p, kind
            )));
        }
    }
    Ok(())
}

fn is_valid_hostname_body(host: &str) -> bool {
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
    {
        return false;
    }
    for label in host.split('.') {
        if label.is_empty() || label.starts_with('-') || label.ends_with('-') {
            return false;
        }
    }
    true
}

fn validate_declared_host(h: &str) -> Result<(), StoreError> {
    if h.is_empty() || h != h.to_ascii_lowercase() {
        return Err(StoreError::Validation(format!(
            "Invalid egress host '{}': must be non-empty lowercase",
            h
        )));
    }
    if h == "*"
        || h.contains("://")
        || h.contains(':')
        || h.contains('/')
        || h.contains('@')
        || h.contains('?')
        || h.contains('#')
        || h.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(StoreError::Validation(format!(
            "Invalid egress host '{}': scheme, port, path, '@', whitespace, or bare '*' not permitted",
            h
        )));
    }
    if let Some(rest) = h.strip_prefix("*.") {
        if !is_valid_hostname_body(rest) {
            return Err(StoreError::Validation(format!(
                "Invalid wildcard egress host '{}'",
                h
            )));
        }
        // Refuse IP-literal wildcards (all labels numeric, e.g. *.127.0.0.1).
        if rest
            .split('.')
            .all(|lbl| lbl.chars().all(|c| c.is_ascii_digit()))
        {
            return Err(StoreError::Validation(format!(
                "Invalid wildcard egress host '{}': IP-literal wildcards are refused",
                h
            )));
        }
        return Ok(());
    }
    if h.contains('*') || !is_valid_hostname_body(h) {
        return Err(StoreError::Validation(format!(
            "Invalid egress host '{}': must be exact host or '*.' wildcard host",
            h
        )));
    }
    Ok(())
}

pub(crate) fn validate_host_list(hosts: &[String]) -> Result<(), StoreError> {
    if hosts.len() > MAX_LIMIT_ENTRIES_PER_LIST {
        return Err(StoreError::Validation(format!(
            "egress_hosts exceeds maximum of {} entries",
            MAX_LIMIT_ENTRIES_PER_LIST
        )));
    }
    let mut seen = HashSet::with_capacity(hosts.len());
    for h in hosts {
        validate_declared_host(h)?;
        if !seen.insert(h.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate entry '{}' in egress_hosts",
                h
            )));
        }
    }
    Ok(())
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

fn signature_status_for_entry(entry: &AgentLimitsEntry, registry: &SignerRegistryView) -> String {
    match registry
        .keys
        .iter()
        .find(|k| k.human_id == entry.human_id && k.public_key_hex == entry.public_key_hex)
    {
        Some(k) if k.status == "active" => "verified".to_string(),
        Some(_) => "key_revoked".to_string(),
        None => "key_not_registered".to_string(),
    }
}

type LoadedLimits = (String, Vec<(AgentLimitsEntry, Vec<u8>)>);

fn verify_and_load_limits(path: &Path, name: &str) -> Result<LoadedLimits, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let tile18 = load_matching_tile18_record(path, name)?;
    let expected_agent_id = format_agent_id(tile18.agent_id);

    let all_docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut seq_map: BTreeMap<usize, String> = BTreeMap::new();
    for meta in all_docs {
        if let Some(rest) = meta.key.strip_prefix(AGENT_LIMITS_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed limits key '{}'", meta.key))
            })?;
            if seq > MAX_LIMITS_SEQ {
                return Err(StoreError::Validation(format!(
                    "Limits seq {} exceeds max {}",
                    seq, MAX_LIMITS_SEQ
                )));
            }
            if seq_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate limits seq {}",
                    seq
                )));
            }
        }
    }

    let mut out = Vec::with_capacity(seq_map.len());
    for (expected_seq, (seq, key)) in seq_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Limits sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::NotFound(format!("Missing limits record '{}'", key)))?;
        let entry: AgentLimitsEntry = serde_json::from_slice(&bytes).map_err(StoreError::Json)?;

        if entry.schema != AGENT_LIMITS_SCHEMA || entry.version != AGENT_LIMITS_VERSION {
            return Err(StoreError::Validation(format!(
                "Unexpected limits schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Limits entry '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Limits seq mismatch in '{}': expected {}, got {}",
                key, seq, entry.seq
            )));
        }
        let expected_prev = out.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Limits '{}' prev_sha256 mismatch",
                key
            )));
        }

        validate_path_list(&entry.read_paths, "read_paths")?;
        validate_path_list(&entry.write_paths, "write_paths")?;
        validate_host_list(&entry.egress_hosts)?;
        validate_signer_id(&entry.human_id)?;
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
        let msg = agent_limits_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.seq,
            entry.prev_sha256.as_deref(),
            &entry.read_paths,
            &entry.write_paths,
            &entry.egress_hosts,
            &entry.human_id,
            &entry.public_key_hex,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!(
                "Limits '{}' signature verification failed: {}",
                key, e
            ))
        })?;

        out.push((entry, bytes));
    }

    Ok((expected_agent_id, out))
}

pub fn set_agent_limits(
    root: &Path,
    name: &str,
    input: &AgentLimitsInput,
    human_id: &str,
    signing_key: &SigningKey,
) -> Result<AgentLimitsEntry, StoreError> {
    validate_signer_id(human_id)?;
    validate_path_list(&input.read_paths, "read_paths")?;
    validate_path_list(&input.write_paths, "write_paths")?;
    validate_host_list(&input.egress_hosts)?;

    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let (agent_id, existing) = verify_and_load_limits(&path, name)?;
    if let Some((last, _)) = existing.last() {
        if last.read_paths == input.read_paths
            && last.write_paths == input.write_paths
            && last.egress_hosts == input.egress_hosts
        {
            return Err(StoreError::Validation(
                "Agent limits unchanged from current version (no change)".to_string(),
            ));
        }
    }

    let registry = load_signer_registry(root)?;
    let signer_pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let reg_key = registry
        .keys
        .iter()
        .find(|k| k.human_id == human_id && k.status == "active")
        .ok_or_else(|| {
            StoreError::Validation(format!("No active registered key for human '{}'", human_id))
        })?;
    if reg_key.public_key_hex != signer_pk_hex {
        return Err(StoreError::Validation(format!(
            "Signing key does not match active registered key for human '{}'",
            human_id
        )));
    }

    let seq = existing.len();
    if seq > MAX_LIMITS_SEQ {
        return Err(StoreError::Validation(format!(
            "Limits sequence limit ({}) exceeded",
            MAX_LIMITS_SEQ
        )));
    }
    let prev_sha256 = existing.last().map(|(_, b)| sha256_hex(b));
    let msg = agent_limits_message(
        name,
        &agent_id,
        seq,
        prev_sha256.as_deref(),
        &input.read_paths,
        &input.write_paths,
        &input.egress_hosts,
        human_id,
        &signer_pk_hex,
    );
    let signature_hex = hex::encode(signing_key.sign(&msg).to_bytes());

    let entry = AgentLimitsEntry {
        schema: AGENT_LIMITS_SCHEMA.to_string(),
        version: AGENT_LIMITS_VERSION,
        agent_name: name.to_string(),
        agent_id,
        seq,
        prev_sha256,
        read_paths: input.read_paths.clone(),
        write_paths: input.write_paths.clone(),
        egress_hosts: input.egress_hosts.clone(),
        human_id: human_id.to_string(),
        public_key_hex: signer_pk_hex,
        registry_key_seq: reg_key.add_seq,
        signature_hex,
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry).map_err(StoreError::Json)?;
    let key = agent_limits_key(seq);
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

pub fn load_agent_limits(root: &Path, name: &str) -> Result<AgentLimitsView, StoreError> {
    let path = agent_file_path(root, name)?;
    let (agent_id, entries) = verify_and_load_limits(&path, name)?;
    let registry = load_signer_registry(root)?;

    let history: Vec<AgentLimitsHistoryEntry> = entries
        .into_iter()
        .map(|(entry, bytes)| {
            let signature_status = signature_status_for_entry(&entry, &registry);
            AgentLimitsHistoryEntry {
                entry,
                sha256: sha256_hex(&bytes),
                signature_status,
            }
        })
        .collect();

    let current_entry = history.last().cloned();
    Ok(AgentLimitsView {
        agent_name: name.to_string(),
        agent_id,
        current: current_entry.as_ref().map(|h| h.entry.clone()),
        current_seq: current_entry.as_ref().map(|h| h.entry.seq),
        current_sha256: current_entry.as_ref().map(|h| h.sha256.clone()),
        current_signature_status: current_entry.map(|h| h.signature_status),
        history,
    })
}

fn declared_path_target(root: &Path, declared: &str) -> PathBuf {
    let mut target = root.to_path_buf();
    for comp in declared.split('/') {
        target.push(comp);
    }
    target
}

fn path_within_declared(resolved: &Path, root: &Path, declared_list: &[String]) -> bool {
    declared_list
        .iter()
        .any(|declared| resolved.starts_with(declared_path_target(root, declared)))
}

pub fn check_read(
    view: &AgentLimitsView,
    sandbox: &Sandbox,
    requested: &str,
) -> Result<PathBuf, LimitDenied> {
    let Some(current) = &view.current else {
        return Err(LimitDenied::NoLimitsRecorded);
    };
    let resolved = sandbox
        .resolve_read_path(requested)
        .map_err(|e| LimitDenied::SandboxViolation(e.to_string()))?;
    if path_within_declared(&resolved, sandbox.root(), &current.read_paths) {
        Ok(resolved)
    } else {
        Err(LimitDenied::OutsideReadPaths(requested.to_string()))
    }
}

fn resolve_missing_write_target(
    sandbox: &Sandbox,
    requested: &str,
) -> Result<PathBuf, LimitDenied> {
    let p = Path::new(requested);
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        sandbox.root().join(p)
    };
    let mut rest = Vec::new();
    let mut cur = joined.as_path();
    loop {
        if let Ok(c) = cur.canonicalize() {
            let mut full = c;
            for part in rest.iter().rev() {
                full.push(part);
            }
            return if full.starts_with(sandbox.root()) {
                Ok(full)
            } else {
                Err(LimitDenied::SandboxViolation(
                    SandboxError::OutsideRoot(requested.to_string()).to_string(),
                ))
            };
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent;
            }
            _ => {
                return Err(LimitDenied::SandboxViolation(
                    SandboxError::OutsideRoot(requested.to_string()).to_string(),
                ))
            }
        }
    }
}

pub fn check_write(
    view: &AgentLimitsView,
    sandbox: &Sandbox,
    requested: &str,
) -> Result<PathBuf, LimitDenied> {
    let Some(current) = &view.current else {
        return Err(LimitDenied::NoLimitsRecorded);
    };
    let resolved = match sandbox.resolve_read_path(requested) {
        Ok(p) => p,
        Err(SandboxError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            resolve_missing_write_target(sandbox, requested)?
        }
        Err(e) => return Err(LimitDenied::SandboxViolation(e.to_string())),
    };
    if path_within_declared(&resolved, sandbox.root(), &current.write_paths) {
        Ok(resolved)
    } else {
        Err(LimitDenied::OutsideWritePaths(requested.to_string()))
    }
}

pub fn check_egress(view: &AgentLimitsView, host_or_url: &str) -> Result<(), LimitDenied> {
    let Some(current) = &view.current else {
        return Err(LimitDenied::NoLimitsRecorded);
    };
    let allowlist = HostAllowlist::new(current.egress_hosts.iter().map(|s| s.as_str()));
    if allowlist.is_allowed(host_or_url) {
        Ok(())
    } else {
        Err(LimitDenied::HostNotAllowed(host_or_url.to_string()))
    }
}
