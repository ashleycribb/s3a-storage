//! Signed, append-only agent manifest records stored in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - A manifest states the profile id, declared capabilities, and full OWL/xAPI IRIs,
//!   checked against Tile 18 hashes and the file header's add-on mask.
//! - A manifest grants NO permission; publishing/listing it never installs or activates anything.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `agent_name`, `agent_id`,
//!   `prev_sha256` chains, Tile 18 IRI hashes, and Ed25519 signatures.
//! - Every write goes through `ensure_agent_file_writable` first.

use std::collections::BTreeMap;
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use s3a_engine::MmapReader;
use s3a_pack_scholar::xapi::hash_iri;
use serde::{Deserialize, Serialize};

use crate::agent_charter::AGENT_CHARTER_KEY;
use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::profile::{parse_profile_id, profile_for};
use crate::store::StoreError;
use crate::{
    load_signer_registry, normalize_signer_pubkey_hex, validate_signer_id, SignerRegistryView,
};

pub const AGENT_MANIFEST_PREFIX: &str = "s3a-harness/agent/manifest/";
pub const AGENT_MANIFEST_SCHEMA: &str = "s3a.agent.manifest";
pub const AGENT_MANIFEST_VERSION: u32 = 1;
pub const MAX_MANIFEST_SEQ: usize = 999_999;
pub const MAX_IRI_CHARS: usize = 2_048;

pub fn agent_manifest_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", AGENT_MANIFEST_PREFIX, seq)
}

fn capabilities_sha256(caps: &[String]) -> String {
    let mut buf = String::new();
    for c in caps {
        buf.push_str(c);
        buf.push('\n');
    }
    sha256_hex(buf.as_bytes())
}

#[allow(clippy::too_many_arguments)]
pub fn agent_manifest_message(
    agent_name: &str,
    agent_id: &str,
    seq: usize,
    prev_sha256: Option<&str>,
    profile_id: &str,
    xapi_profile_iri: Option<&str>,
    owl_ontology_iri: Option<&str>,
    declared_capabilities: &[String],
    records_financial_data: bool,
    charter_sha256: Option<&str>,
    publisher_human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    format!(
        "s3a.agent.manifest.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         seq={}\n\
         prev_sha256={}\n\
         profile_id={}\n\
         xapi_profile_iri={}\n\
         owl_ontology_iri={}\n\
         declared_capabilities_sha256={}\n\
         records_financial_data={}\n\
         charter_sha256={}\n\
         publisher_human_id={}\n\
         public_key_hex={}\n",
        agent_name,
        agent_id,
        seq,
        prev_sha256.unwrap_or("null"),
        profile_id,
        xapi_profile_iri.unwrap_or("null"),
        owl_ontology_iri.unwrap_or("null"),
        capabilities_sha256(declared_capabilities),
        records_financial_data,
        charter_sha256.unwrap_or("null"),
        publisher_human_id,
        public_key_hex
    )
    .into_bytes()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentManifestEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub profile_id: String,
    pub xapi_profile_iri: Option<String>,
    pub owl_ontology_iri: Option<String>,
    pub declared_capabilities: Vec<String>,
    pub records_financial_data: bool,
    pub charter_sha256: Option<String>,
    pub publisher_human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentManifestHistoryEntry {
    pub entry: AgentManifestEntry,
    pub sha256: String,
    pub signature_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentManifestView {
    pub agent_name: String,
    pub agent_id: String,
    pub current: Option<AgentManifestEntry>,
    pub current_seq: Option<usize>,
    pub current_sha256: Option<String>,
    pub current_signature_status: Option<String>,
    pub matches_tile18: bool,
    pub charter_current: bool,
    pub history: Vec<AgentManifestHistoryEntry>,
}

fn validate_iri(label: &str, iri: &str) -> Result<(), StoreError> {
    let chars = iri.chars().count();
    if chars == 0 || chars > MAX_IRI_CHARS {
        return Err(StoreError::Validation(format!(
            "{} must be 1-{} characters",
            label, MAX_IRI_CHARS
        )));
    }
    if iri.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(StoreError::Validation(format!(
            "{} must not contain whitespace or control characters",
            label
        )));
    }
    let Some((scheme, rest)) = iri.split_once(':') else {
        return Err(StoreError::Validation(format!(
            "{} '{}' must be an absolute IRI with 'scheme:'",
            label, iri
        )));
    };
    if scheme.is_empty()
        || rest.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return Err(StoreError::Validation(format!(
            "{} '{}' has invalid IRI scheme",
            label, iri
        )));
    }
    Ok(())
}

fn check_iri_against_tile18(
    label: &str,
    iri: Option<&str>,
    tile18_hash: u64,
) -> Result<(), StoreError> {
    match (iri, tile18_hash) {
        (None, 0) => Ok(()),
        (None, expected) => Err(StoreError::Validation(format!(
            "{} is null (hash 0) but Tile 18 holds hash 0x{:016x}",
            label, expected
        ))),
        (Some(val), expected) => {
            validate_iri(label, val)?;
            let got = hash_iri(val);
            if got != expected {
                return Err(StoreError::Validation(format!(
                    "{} '{}' hashes to 0x{:016x}, which does not match Tile 18 hash 0x{:016x}",
                    label, val, got, expected
                )));
            }
            Ok(())
        }
    }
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

fn signature_status_for_entry(entry: &AgentManifestEntry, registry: &SignerRegistryView) -> String {
    match registry.keys.iter().find(|k| {
        k.human_id == entry.publisher_human_id && k.public_key_hex == entry.public_key_hex
    }) {
        Some(k) if k.status == "active" => "verified".to_string(),
        Some(_) => "key_revoked".to_string(),
        None => "key_not_registered".to_string(),
    }
}

type VerifiedManifests = (String, u64, u64, u32, Vec<(AgentManifestEntry, Vec<u8>)>);

fn verify_and_load_manifests(path: &Path, name: &str) -> Result<VerifiedManifests, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let tile18 = load_matching_tile18_record(path, name)?;
    let expected_agent_id = format_agent_id(tile18.agent_id);
    let reader = MmapReader::open(path).map_err(|e| StoreError::Validation(e.to_string()))?;
    let file_addon_mask = reader.addon_mask();

    let all_docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut seq_map: BTreeMap<usize, String> = BTreeMap::new();
    for meta in all_docs {
        if let Some(rest) = meta.key.strip_prefix(AGENT_MANIFEST_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed manifest key '{}'", meta.key))
            })?;
            if seq > MAX_MANIFEST_SEQ {
                return Err(StoreError::Validation(format!(
                    "Manifest seq {} exceeds max {}",
                    seq, MAX_MANIFEST_SEQ
                )));
            }
            if seq_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate manifest seq {}",
                    seq
                )));
            }
        }
    }

    let mut out = Vec::with_capacity(seq_map.len());
    for (expected_seq, (seq, key)) in seq_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Manifest sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::NotFound(format!("Missing manifest record '{}'", key)))?;
        let entry: AgentManifestEntry = serde_json::from_slice(&bytes).map_err(StoreError::Json)?;

        if entry.schema != AGENT_MANIFEST_SCHEMA || entry.version != AGENT_MANIFEST_VERSION {
            return Err(StoreError::Validation(format!(
                "Unexpected manifest schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Manifest '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Manifest seq mismatch in '{}': expected {}, got {}",
                key, seq, entry.seq
            )));
        }
        let expected_prev = out.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Manifest '{}' prev_sha256 mismatch",
                key
            )));
        }
        let pid = parse_profile_id(Some(entry.profile_id.as_str()))
            .map_err(|e| StoreError::Validation(e.to_string()))?;
        let prof = profile_for(pid);
        if prof.records_financial_data() || entry.records_financial_data {
            return Err(StoreError::Validation(format!(
                "Manifest '{}' has records_financial_data=true",
                key
            )));
        }
        if prof.addon_mask() != file_addon_mask {
            return Err(StoreError::Validation(format!(
                "Manifest '{}' profile addon_mask 0x{:08x} does not match file addon_mask 0x{:08x}",
                key,
                prof.addon_mask(),
                file_addon_mask
            )));
        }
        check_iri_against_tile18(
            "xapi_profile_iri",
            entry.xapi_profile_iri.as_deref(),
            tile18.xapi_profile_iri_hash,
        )?;
        check_iri_against_tile18(
            "owl_ontology_iri",
            entry.owl_ontology_iri.as_deref(),
            tile18.owl_ontology_iri_hash,
        )?;

        validate_signer_id(&entry.publisher_human_id)?;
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
        let msg = agent_manifest_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.seq,
            entry.prev_sha256.as_deref(),
            &entry.profile_id,
            entry.xapi_profile_iri.as_deref(),
            entry.owl_ontology_iri.as_deref(),
            &entry.declared_capabilities,
            entry.records_financial_data,
            entry.charter_sha256.as_deref(),
            &entry.publisher_human_id,
            &entry.public_key_hex,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!(
                "Manifest '{}' signature verification failed: {}",
                key, e
            ))
        })?;

        out.push((entry, bytes));
    }

    Ok((
        expected_agent_id,
        tile18.xapi_profile_iri_hash,
        tile18.owl_ontology_iri_hash,
        file_addon_mask,
        out,
    ))
}

pub fn set_agent_manifest(
    root: &Path,
    name: &str,
    profile_id: &str,
    xapi_iri: Option<&str>,
    owl_iri: Option<&str>,
    publisher_human_id: &str,
    signing_key: &SigningKey,
) -> Result<AgentManifestEntry, StoreError> {
    let pid =
        parse_profile_id(Some(profile_id)).map_err(|e| StoreError::Validation(e.to_string()))?;
    let prof = profile_for(pid);
    if prof.records_financial_data() {
        return Err(StoreError::Validation(format!(
            "Profile '{}' records financial data and cannot be manifested",
            pid.as_str()
        )));
    }
    validate_signer_id(publisher_human_id)?;

    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let (agent_id, xapi_hash, owl_hash, file_addon_mask, existing) =
        verify_and_load_manifests(&path, name)?;
    if prof.addon_mask() != file_addon_mask {
        return Err(StoreError::Validation(format!(
            "Profile '{}' addon_mask 0x{:08x} does not match file addon_mask 0x{:08x}",
            pid.as_str(),
            prof.addon_mask(),
            file_addon_mask
        )));
    }

    let resolved_xapi = xapi_iri
        .or_else(|| prof.default_xapi_profile_iri())
        .map(|s| s.to_string());
    let resolved_owl = owl_iri
        .or_else(|| prof.default_owl_ontology_iri())
        .map(|s| s.to_string());

    check_iri_against_tile18("xapi_profile_iri", resolved_xapi.as_deref(), xapi_hash)?;
    check_iri_against_tile18("owl_ontology_iri", resolved_owl.as_deref(), owl_hash)?;

    let declared_capabilities: Vec<String> = prof
        .declared_capabilities()
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let records_financial_data = prof.records_financial_data();
    let charter_sha256 = read_document_record(&path, AGENT_CHARTER_KEY)
        .map_err(StoreError::Validation)?
        .map(|b| sha256_hex(&b));

    if let Some((last, _)) = existing.last() {
        if last.profile_id == pid.as_str()
            && last.xapi_profile_iri == resolved_xapi
            && last.owl_ontology_iri == resolved_owl
            && last.declared_capabilities == declared_capabilities
            && last.records_financial_data == records_financial_data
            && last.charter_sha256 == charter_sha256
            && last.publisher_human_id == publisher_human_id
        {
            return Err(StoreError::Validation(
                "Agent manifest unchanged from current version (no change)".to_string(),
            ));
        }
    }

    let registry = load_signer_registry(root)?;
    let signer_pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let reg_key = registry
        .keys
        .iter()
        .find(|k| k.human_id == publisher_human_id && k.status == "active")
        .ok_or_else(|| {
            StoreError::Validation(format!(
                "No active registered key for human '{}'",
                publisher_human_id
            ))
        })?;
    if reg_key.public_key_hex != signer_pk_hex {
        return Err(StoreError::Validation(format!(
            "Signing key does not match active registered key for human '{}'",
            publisher_human_id
        )));
    }

    let seq = existing.len();
    if seq > MAX_MANIFEST_SEQ {
        return Err(StoreError::Validation(format!(
            "Manifest sequence limit ({}) exceeded",
            MAX_MANIFEST_SEQ
        )));
    }
    let prev_sha256 = existing.last().map(|(_, b)| sha256_hex(b));
    let msg = agent_manifest_message(
        name,
        &agent_id,
        seq,
        prev_sha256.as_deref(),
        pid.as_str(),
        resolved_xapi.as_deref(),
        resolved_owl.as_deref(),
        &declared_capabilities,
        records_financial_data,
        charter_sha256.as_deref(),
        publisher_human_id,
        &signer_pk_hex,
    );
    let signature_hex = hex::encode(signing_key.sign(&msg).to_bytes());

    let entry = AgentManifestEntry {
        schema: AGENT_MANIFEST_SCHEMA.to_string(),
        version: AGENT_MANIFEST_VERSION,
        agent_name: name.to_string(),
        agent_id,
        seq,
        prev_sha256,
        profile_id: pid.as_str().to_string(),
        xapi_profile_iri: resolved_xapi,
        owl_ontology_iri: resolved_owl,
        declared_capabilities,
        records_financial_data,
        charter_sha256,
        publisher_human_id: publisher_human_id.to_string(),
        public_key_hex: signer_pk_hex,
        registry_key_seq: reg_key.add_seq,
        signature_hex,
        written_at_ms: now_ms(),
    };
    let bytes = serde_json::to_vec(&entry).map_err(StoreError::Json)?;
    write_document_record_kind(&path, DOC_KIND_JSON, &agent_manifest_key(seq), &bytes)
        .map_err(StoreError::Validation)?;
    Ok(entry)
}

pub fn load_agent_manifest(root: &Path, name: &str) -> Result<AgentManifestView, StoreError> {
    let path = agent_file_path(root, name)?;
    let (agent_id, _, _, _, entries) = verify_and_load_manifests(&path, name)?;
    let registry = load_signer_registry(root)?;

    let current_charter_sha = read_document_record(&path, AGENT_CHARTER_KEY)
        .map_err(StoreError::Validation)?
        .map(|b| sha256_hex(&b));

    let history: Vec<AgentManifestHistoryEntry> = entries
        .into_iter()
        .map(|(entry, bytes)| {
            let signature_status = signature_status_for_entry(&entry, &registry);
            AgentManifestHistoryEntry {
                entry,
                sha256: sha256_hex(&bytes),
                signature_status,
            }
        })
        .collect();

    let current_item = history.last().cloned();
    let matches_tile18 = current_item.is_some();
    let charter_current = match &current_item {
        Some(cur) => cur.entry.charter_sha256 == current_charter_sha,
        None => true,
    };

    Ok(AgentManifestView {
        agent_name: name.to_string(),
        agent_id,
        current: current_item.as_ref().map(|h| h.entry.clone()),
        current_seq: current_item.as_ref().map(|h| h.entry.seq),
        current_sha256: current_item.as_ref().map(|h| h.sha256.clone()),
        current_signature_status: current_item.map(|h| h.signature_status),
        matches_tile18,
        charter_current,
        history,
    })
}
