//! Signed, append-only memory amendments stored in Tile 23 (`<root>/agents/<Name>.s3a`).
//!
//! Design rules:
//! - Amendments live under `s3a-harness/agent/memory-amendment/<seq>.v1.json` (never under
//!   `s3a-harness/agent/memory/`, so 022 raw memory streams stay untouched).
//! - Only a registered human key can sign an amendment; the original 022 memory documents are
//!   never deleted or overwritten.
//! - Forget hides entries in the effective view (`text: None`); it does NOT erase bytes from `.s3a`.
//!
//! Canonical signed message (`memory_amendment_message`):
//! ```text
//! s3a.agent.memory.amendment.v1
//! agent_name=<agent_name>
//! agent_id=<agent_id>
//! seq=<decimal>
//! prev_sha256=<hex or "null">
//! action=<forget|correct|summarize>
//! targets_sha256=<hex SHA-256 of canonical targets lines>
//! text_sha256=<hex SHA-256 of UTF-8 text, or "null">
//! reason_sha256=<hex SHA-256 of UTF-8 reason>
//! human_id=<human_id>
//! public_key_hex=<hex>
//! ```
//! where `targets_sha256` is the SHA-256 of `<scope>|<session_id or "">|<seq>|<sha256>\n`
//! for each target in stored order.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use serde::{Deserialize, Serialize};

use crate::agent_memory::{
    normalize_session_uuid, now_ms, parse_seq_filename, sha256_hex, verify_and_load_all_streams,
    AgentMemoryEntry, MemoryScope, VerifiedStreams,
};
use crate::human_keys::{load_human_keys, normalize_and_validate_pubkey_hex, validate_human_id};
use crate::named_agent::{agent_file_path, ensure_agent_file_writable};
use crate::store::StoreError;

pub const MEMORY_AMENDMENT_PREFIX: &str = "s3a-harness/agent/memory-amendment/";
pub const MEMORY_AMENDMENT_SCHEMA: &str = "s3a.agent.memory.amendment";
pub const MEMORY_AMENDMENT_VERSION: u32 = 1;
pub const MAX_AMENDMENT_SEQ: usize = 999_999;
pub const MAX_AMENDMENT_TEXT_BYTES: usize = 65_536;
pub const MAX_AMENDMENT_REASON_CHARS: usize = 2_000;

pub fn memory_amendment_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", MEMORY_AMENDMENT_PREFIX, seq)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AmendmentAction {
    Forget,
    Correct,
    Summarize,
}

impl AmendmentAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            AmendmentAction::Forget => "forget",
            AmendmentAction::Correct => "correct",
            AmendmentAction::Summarize => "summarize",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AmendmentTargetInput {
    pub scope: MemoryScope,
    #[serde(default)]
    pub session_id: Option<String>,
    pub seq: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmendmentTargetRef {
    pub scope: MemoryScope,
    pub session_id: Option<String>,
    pub seq: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MemoryAmendmentInput {
    pub action: AmendmentAction,
    pub targets: Vec<AmendmentTargetInput>,
    #[serde(default)]
    pub text: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryAmendmentEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub action: AmendmentAction,
    pub targets: Vec<AmendmentTargetRef>,
    pub text: Option<String>,
    pub reason: String,
    pub human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EffectiveMemoryEntry {
    pub scope: MemoryScope,
    pub session_id: Option<String>,
    pub seq: usize,
    pub tags: Vec<String>,
    pub written_at_ms: u64,
    pub status: String,
    pub text: Option<String>,
    pub amendment_seq: Option<usize>,
    pub human_id: Option<String>,
    pub reason: Option<String>,
    pub signature_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemorySummaryItem {
    pub amendment_seq: usize,
    pub scope: MemoryScope,
    pub session_id: Option<String>,
    pub target_seqs: Vec<usize>,
    pub text: String,
    pub reason: String,
    pub human_id: String,
    pub signature_status: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EffectiveMemoryView {
    pub agent_name: String,
    pub agent_id: String,
    pub long_term: Vec<EffectiveMemoryEntry>,
    pub short_term: Vec<EffectiveMemoryEntry>,
    pub long_term_summaries: Vec<MemorySummaryItem>,
    pub short_term_summaries: Vec<MemorySummaryItem>,
}

fn scope_wire(scope: MemoryScope) -> &'static str {
    match scope {
        MemoryScope::LongTerm => "long_term",
        MemoryScope::ShortTerm => "short_term",
    }
}

pub fn targets_canonical_sha256(targets: &[AmendmentTargetRef]) -> String {
    let mut buf = String::new();
    for t in targets {
        buf.push_str(&format!(
            "{}|{}|{}|{}\n",
            scope_wire(t.scope),
            t.session_id.as_deref().unwrap_or(""),
            t.seq,
            t.sha256
        ));
    }
    sha256_hex(buf.as_bytes())
}

#[allow(clippy::too_many_arguments)]
pub fn memory_amendment_message(
    agent_name: &str,
    agent_id: &str,
    seq: usize,
    prev_sha256: Option<&str>,
    action: AmendmentAction,
    targets_sha256: &str,
    text_sha256: Option<&str>,
    reason_sha256: &str,
    human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    let s = format!(
        "s3a.agent.memory.amendment.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq={}\n\
         prev_sha256={}\n\
         action={}\n\
         targets_sha256={}\n\
         text_sha256={}\n\
         reason_sha256={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        agent_name,
        agent_id,
        seq,
        prev_sha256.unwrap_or("null"),
        action.as_str(),
        targets_sha256,
        text_sha256.unwrap_or("null"),
        reason_sha256,
        human_id,
        public_key_hex
    );
    s.into_bytes()
}

fn validate_reason(reason: &str) -> Result<(), StoreError> {
    let count = reason.chars().count();
    if count == 0 || count > MAX_AMENDMENT_REASON_CHARS {
        return Err(StoreError::Validation(format!(
            "Amendment reason must be 1-{} characters",
            MAX_AMENDMENT_REASON_CHARS
        )));
    }
    if reason.trim() != reason {
        return Err(StoreError::Validation(
            "Amendment reason must not have leading or trailing whitespace".to_string(),
        ));
    }
    Ok(())
}

fn validate_amendment_text(text: &str) -> Result<(), StoreError> {
    if text.trim().is_empty() {
        return Err(StoreError::Validation(
            "Amendment text must not be empty".to_string(),
        ));
    }
    if text.len() > MAX_AMENDMENT_TEXT_BYTES {
        return Err(StoreError::Validation(format!(
            "Amendment text exceeds {} bytes",
            MAX_AMENDMENT_TEXT_BYTES
        )));
    }
    Ok(())
}

fn scope_ord(scope: MemoryScope) -> u8 {
    match scope {
        MemoryScope::LongTerm => 0,
        MemoryScope::ShortTerm => 1,
    }
}

type TargetLookupKey = (u8, Option<String>, usize);
type LoadedAmendments = (
    Vec<(MemoryAmendmentEntry, Vec<u8>)>,
    HashMap<TargetLookupKey, String>,
);

fn build_target_hash_map(streams: &VerifiedStreams) -> HashMap<TargetLookupKey, String> {
    let mut map = HashMap::new();
    for (entry, raw) in &streams.long_term {
        map.insert(
            (scope_ord(MemoryScope::LongTerm), None, entry.seq),
            sha256_hex(raw),
        );
    }
    for (sess, entries) in &streams.short_term {
        for (entry, raw) in entries {
            map.insert(
                (
                    scope_ord(MemoryScope::ShortTerm),
                    Some(sess.clone()),
                    entry.seq,
                ),
                sha256_hex(raw),
            );
        }
    }
    map
}

fn verify_and_load_amendments(
    path: &Path,
    name: &str,
    streams: &VerifiedStreams,
) -> Result<LoadedAmendments, StoreError> {
    let target_hashes = build_target_hash_map(streams);
    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut seq_keys: BTreeMap<usize, String> = BTreeMap::new();
    for meta in docs {
        if let Some(rest) = meta.key.strip_prefix(MEMORY_AMENDMENT_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Invalid memory amendment key '{}'", meta.key))
            })?;
            seq_keys.insert(seq, meta.key);
        }
    }

    let mut out = Vec::with_capacity(seq_keys.len());
    let mut prev_bytes: Option<Vec<u8>> = None;
    let mut closed_targets: HashSet<TargetLookupKey> = HashSet::new();

    for (expected_seq, (seq, key)) in seq_keys.iter().enumerate() {
        if *seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Memory amendment sequence gap: expected seq {}, found {} ({})",
                expected_seq, seq, key
            )));
        }
        let raw = read_document_record(path, key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::Validation(format!("Missing memory amendment '{}'", key)))?;
        let entry: MemoryAmendmentEntry = serde_json::from_slice(&raw)?;

        if entry.schema != MEMORY_AMENDMENT_SCHEMA || entry.version != MEMORY_AMENDMENT_VERSION {
            return Err(StoreError::Validation(format!(
                "Invalid amendment schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != streams.agent_id {
            return Err(StoreError::Validation(format!(
                "Amendment '{}' agent mismatch",
                key
            )));
        }
        if entry.seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Amendment '{}' seq mismatch",
                key
            )));
        }
        let expected_prev = prev_bytes.as_ref().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Amendment '{}' prev_sha256 mismatch",
                key
            )));
        }
        validate_human_id(&entry.human_id)?;
        validate_reason(&entry.reason)?;
        let norm_pk = normalize_and_validate_pubkey_hex(&entry.public_key_hex)?;
        if entry.public_key_hex != norm_pk {
            return Err(StoreError::Validation(format!(
                "Non-canonical public_key_hex in '{}'",
                key
            )));
        }

        // Validate targets and pin hashes against the current memory documents
        if entry.targets.is_empty() {
            return Err(StoreError::Validation(format!(
                "Amendment '{}' has no targets",
                key
            )));
        }
        let mut seen = HashSet::new();
        for t in &entry.targets {
            let tk = (scope_ord(t.scope), t.session_id.clone(), t.seq);
            if !seen.insert(tk.clone()) {
                return Err(StoreError::Validation(format!(
                    "Duplicate target in amendment '{}'",
                    key
                )));
            }
            if closed_targets.contains(&tk) {
                return Err(StoreError::Validation(format!(
                    "Target already forgotten or summarized before '{}'",
                    key
                )));
            }
            let actual_hash = target_hashes.get(&tk).ok_or_else(|| {
                StoreError::Validation(format!("Amendment '{}' references missing target", key))
            })?;
            if actual_hash != &t.sha256 {
                return Err(StoreError::Validation(format!(
                    "Target hash mismatch in amendment '{}' for seq {}",
                    key, t.seq
                )));
            }
        }

        match entry.action {
            AmendmentAction::Forget => {
                if entry.text.is_some() {
                    return Err(StoreError::Validation(format!(
                        "Forget amendment '{}' must have null text",
                        key
                    )));
                }
                for t in &entry.targets {
                    closed_targets.insert((scope_ord(t.scope), t.session_id.clone(), t.seq));
                }
            }
            AmendmentAction::Correct => {
                if entry.targets.len() != 1 {
                    return Err(StoreError::Validation(format!(
                        "Correct amendment '{}' must have exactly 1 target",
                        key
                    )));
                }
                let txt = entry.text.as_deref().ok_or_else(|| {
                    StoreError::Validation(format!("Correct amendment '{}' missing text", key))
                })?;
                validate_amendment_text(txt)?;
            }
            AmendmentAction::Summarize => {
                if entry.targets.len() < 2 {
                    return Err(StoreError::Validation(format!(
                        "Summarize amendment '{}' requires at least 2 targets",
                        key
                    )));
                }
                let first_scope = entry.targets[0].scope;
                let first_sess = &entry.targets[0].session_id;
                if !entry
                    .targets
                    .iter()
                    .all(|t| t.scope == first_scope && &t.session_id == first_sess)
                {
                    return Err(StoreError::Validation(format!(
                        "Summarize amendment '{}' targets must share scope and session",
                        key
                    )));
                }
                let txt = entry.text.as_deref().ok_or_else(|| {
                    StoreError::Validation(format!("Summarize amendment '{}' missing text", key))
                })?;
                validate_amendment_text(txt)?;
                for t in &entry.targets {
                    closed_targets.insert((scope_ord(t.scope), t.session_id.clone(), t.seq));
                }
            }
        }

        // Verify Ed25519 signature against the entry's own public_key_hex
        let pk_bytes = hex::decode(&entry.public_key_hex).map_err(|e| {
            StoreError::Validation(format!("Invalid public_key_hex in '{}': {}", key, e))
        })?;
        let pk_arr: [u8; 32] = pk_bytes.try_into().map_err(|_| {
            StoreError::Validation(format!("Invalid public_key_hex length in '{}'", key))
        })?;
        let vk = VerifyingKey::from_bytes(&pk_arr).map_err(|e| {
            StoreError::Validation(format!("Invalid verifying key in '{}': {}", key, e))
        })?;
        let sig_bytes = hex::decode(&entry.signature_hex).map_err(|e| {
            StoreError::Validation(format!("Invalid signature_hex in '{}': {}", key, e))
        })?;
        let sig_arr: [u8; 64] = sig_bytes.try_into().map_err(|_| {
            StoreError::Validation(format!("Invalid signature_hex length in '{}'", key))
        })?;
        let sig = Signature::from_bytes(&sig_arr);

        let targets_sha = targets_canonical_sha256(&entry.targets);
        let text_sha = entry.text.as_deref().map(|t| sha256_hex(t.as_bytes()));
        let reason_sha = sha256_hex(entry.reason.as_bytes());
        let msg = memory_amendment_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.seq,
            entry.prev_sha256.as_deref(),
            entry.action,
            &targets_sha,
            text_sha.as_deref(),
            &reason_sha,
            &entry.human_id,
            &entry.public_key_hex,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!("Invalid signature in amendment '{}': {}", key, e))
        })?;

        prev_bytes = Some(raw);
        out.push((entry, prev_bytes.clone().unwrap()));
    }

    Ok((out, target_hashes))
}

/// Appends a signed memory amendment (`forget`, `correct`, or `summarize`) to `<root>/agents/<Name>.s3a`.
pub fn amend_agent_memory(
    root: &Path,
    name: &str,
    input: &MemoryAmendmentInput,
    human_id: &str,
    signing_key: &SigningKey,
) -> Result<MemoryAmendmentEntry, StoreError> {
    validate_human_id(human_id)?;
    validate_reason(&input.reason)?;

    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let streams = verify_and_load_all_streams(&path, name)?;
    let (existing_amendments, target_hashes) = verify_and_load_amendments(&path, name, &streams)?;

    let registry = load_human_keys(root)?;
    let signer_pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let reg_key = registry
        .keys
        .iter()
        .find(|k| k.human_id == human_id && k.status == "active")
        .ok_or_else(|| {
            StoreError::Validation(format!(
                "Human '{}' has no active key in registry",
                human_id
            ))
        })?;
    if reg_key.public_key_hex != signer_pk_hex {
        return Err(StoreError::Validation(format!(
            "Signing key does not match active registered key for '{}'",
            human_id
        )));
    }

    // Determine currently closed (forgotten/summarized) targets
    let mut closed_targets: HashSet<TargetLookupKey> = HashSet::new();
    for (am, _) in &existing_amendments {
        if matches!(
            am.action,
            AmendmentAction::Forget | AmendmentAction::Summarize
        ) {
            for t in &am.targets {
                closed_targets.insert((scope_ord(t.scope), t.session_id.clone(), t.seq));
            }
        }
    }

    if input.targets.is_empty() {
        return Err(StoreError::Validation(
            "Amendment requires at least one target".to_string(),
        ));
    }

    let mut resolved_targets = Vec::with_capacity(input.targets.len());
    let mut seen = HashSet::new();
    for t in &input.targets {
        let norm_sess = match (t.scope, &t.session_id) {
            (MemoryScope::LongTerm, None) => None,
            (MemoryScope::LongTerm, Some(_)) => {
                return Err(StoreError::Validation(
                    "Long-term target cannot specify a session_id".to_string(),
                ));
            }
            (MemoryScope::ShortTerm, Some(s)) => Some(normalize_session_uuid(s)?),
            (MemoryScope::ShortTerm, None) => {
                return Err(StoreError::Validation(
                    "Short-term target requires a session_id".to_string(),
                ));
            }
        };
        let tk = (scope_ord(t.scope), norm_sess.clone(), t.seq);
        if !seen.insert(tk.clone()) {
            return Err(StoreError::Validation(
                "Duplicate target in amendment".to_string(),
            ));
        }
        if closed_targets.contains(&tk) {
            return Err(StoreError::Validation(
                "Target is already forgotten or summarized".to_string(),
            ));
        }
        let target_sha = target_hashes.get(&tk).ok_or_else(|| {
            StoreError::NotFound(format!("Memory target seq {} not found", t.seq))
        })?;
        resolved_targets.push(AmendmentTargetRef {
            scope: t.scope,
            session_id: norm_sess,
            seq: t.seq,
            sha256: target_sha.clone(),
        });
    }

    match input.action {
        AmendmentAction::Forget => {
            if input.text.is_some() {
                return Err(StoreError::Validation(
                    "Forget amendment cannot include text".to_string(),
                ));
            }
        }
        AmendmentAction::Correct => {
            if resolved_targets.len() != 1 {
                return Err(StoreError::Validation(
                    "Correct amendment requires exactly 1 target".to_string(),
                ));
            }
            let txt = input.text.as_deref().ok_or_else(|| {
                StoreError::Validation("Correct amendment requires text".to_string())
            })?;
            validate_amendment_text(txt)?;
        }
        AmendmentAction::Summarize => {
            if resolved_targets.len() < 2 {
                return Err(StoreError::Validation(
                    "Summarize amendment requires at least 2 targets".to_string(),
                ));
            }
            let first_scope = resolved_targets[0].scope;
            let first_sess = &resolved_targets[0].session_id;
            if !resolved_targets
                .iter()
                .all(|t| t.scope == first_scope && &t.session_id == first_sess)
            {
                return Err(StoreError::Validation(
                    "Summarize targets must all share the same scope and session".to_string(),
                ));
            }
            let txt = input.text.as_deref().ok_or_else(|| {
                StoreError::Validation("Summarize amendment requires text".to_string())
            })?;
            validate_amendment_text(txt)?;
        }
    }

    let next_seq = existing_amendments.len();
    if next_seq > MAX_AMENDMENT_SEQ {
        return Err(StoreError::Validation(format!(
            "Amendment sequence limit ({}) exceeded",
            MAX_AMENDMENT_SEQ
        )));
    }
    let prev_sha256 = existing_amendments.last().map(|(_, b)| sha256_hex(b));
    let targets_sha = targets_canonical_sha256(&resolved_targets);
    let text_sha = input.text.as_deref().map(|t| sha256_hex(t.as_bytes()));
    let reason_sha = sha256_hex(input.reason.as_bytes());

    let msg = memory_amendment_message(
        name,
        &streams.agent_id,
        next_seq,
        prev_sha256.as_deref(),
        input.action,
        &targets_sha,
        text_sha.as_deref(),
        &reason_sha,
        human_id,
        &signer_pk_hex,
    );
    let sig = signing_key.sign(&msg);
    let signature_hex = hex::encode(sig.to_bytes());

    let entry = MemoryAmendmentEntry {
        schema: MEMORY_AMENDMENT_SCHEMA.to_string(),
        version: MEMORY_AMENDMENT_VERSION,
        agent_name: name.to_string(),
        agent_id: streams.agent_id,
        seq: next_seq,
        prev_sha256,
        action: input.action,
        targets: resolved_targets,
        text: input.text.clone(),
        reason: input.reason.clone(),
        human_id: human_id.to_string(),
        public_key_hex: signer_pk_hex,
        registry_key_seq: reg_key.add_seq,
        signature_hex,
        written_at_ms: now_ms(),
    };

    let bytes = serde_json::to_vec(&entry)?;
    let key = memory_amendment_key(next_seq);
    write_document_record_kind(&path, DOC_KIND_JSON, &key, &bytes)
        .map_err(StoreError::Validation)?;

    Ok(entry)
}

fn signature_status_for_entry(
    entry: &MemoryAmendmentEntry,
    registry: &crate::human_keys::HumanKeyRegistryView,
) -> String {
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

fn apply_amendments_to_entries(
    raw_entries: &[(AgentMemoryEntry, Vec<u8>)],
    amendments: &[(MemoryAmendmentEntry, Vec<u8>)],
    registry: &crate::human_keys::HumanKeyRegistryView,
) -> Vec<EffectiveMemoryEntry> {
    let mut out: Vec<EffectiveMemoryEntry> = raw_entries
        .iter()
        .map(|(e, _)| EffectiveMemoryEntry {
            scope: e.scope,
            session_id: e.session_id.clone(),
            seq: e.seq,
            tags: e.tags.clone(),
            written_at_ms: e.written_at_ms,
            status: "current".to_string(),
            text: Some(e.text.clone()),
            amendment_seq: None,
            human_id: None,
            reason: None,
            signature_status: None,
        })
        .collect();

    for (am, _) in amendments {
        let sig_status = signature_status_for_entry(am, registry);
        for t in &am.targets {
            if let Some(item) = out.iter_mut().find(|item| {
                item.scope == t.scope && item.session_id == t.session_id && item.seq == t.seq
            }) {
                item.amendment_seq = Some(am.seq);
                item.human_id = Some(am.human_id.clone());
                item.reason = Some(am.reason.clone());
                item.signature_status = Some(sig_status.clone());
                match am.action {
                    AmendmentAction::Forget => {
                        item.status = "forgotten".to_string();
                        item.text = None;
                    }
                    AmendmentAction::Correct => {
                        item.status = "corrected".to_string();
                        item.text = am.text.clone();
                    }
                    AmendmentAction::Summarize => {
                        item.status = "summarized".to_string();
                        item.text = None;
                    }
                }
            }
        }
    }
    out
}

/// Loads the effective memory view of `<root>/agents/<Name>.s3a` after applying all verified
/// human-signed amendments.
///
/// Any future code that hands memory to an agent MUST use `load_effective_agent_memory`
/// (never the raw `load_agent_memory` view) so forgotten or replaced entries are not exposed.
pub fn load_effective_agent_memory(
    root: &Path,
    name: &str,
    session: Option<&str>,
) -> Result<EffectiveMemoryView, StoreError> {
    let path = agent_file_path(root, name)?;
    let streams = verify_and_load_all_streams(&path, name)?;
    let (amendments, _) = verify_and_load_amendments(&path, name, &streams)?;
    let registry = load_human_keys(root)?;

    let long_term = apply_amendments_to_entries(&streams.long_term, &amendments, &registry);
    let norm_session = match session {
        Some(s) => Some(normalize_session_uuid(s)?),
        None => None,
    };
    let short_term = match &norm_session {
        Some(sess) => match streams.short_term.get(sess) {
            Some(raw) => apply_amendments_to_entries(raw, &amendments, &registry),
            None => Vec::new(),
        },
        None => Vec::new(),
    };

    let mut long_term_summaries = Vec::new();
    let mut short_term_summaries = Vec::new();
    for (am, _) in &amendments {
        if am.action == AmendmentAction::Summarize {
            let sig_status = signature_status_for_entry(am, &registry);
            let scope = am.targets[0].scope;
            let sess = am.targets[0].session_id.clone();
            let item = MemorySummaryItem {
                amendment_seq: am.seq,
                scope,
                session_id: sess.clone(),
                target_seqs: am.targets.iter().map(|t| t.seq).collect(),
                text: am.text.clone().unwrap_or_default(),
                reason: am.reason.clone(),
                human_id: am.human_id.clone(),
                signature_status: sig_status,
                written_at_ms: am.written_at_ms,
            };
            match scope {
                MemoryScope::LongTerm => long_term_summaries.push(item),
                MemoryScope::ShortTerm => {
                    if norm_session.as_deref() == sess.as_deref() {
                        short_term_summaries.push(item);
                    }
                }
            }
        }
    }

    Ok(EffectiveMemoryView {
        agent_name: name.to_string(),
        agent_id: streams.agent_id,
        long_term,
        short_term,
        long_term_summaries,
        short_term_summaries,
    })
}
