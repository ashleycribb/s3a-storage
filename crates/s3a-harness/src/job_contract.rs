//! Signed start-of-job contract & signature records stored in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - A contract is a record of what was agreed; it grants NO permission, waives NO human gate,
//!   and never alters Tile 18, charter, limits, or enforcement.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `agent_name`, `agent_id`,
//!   `prev_sha256` chains, `contract_sha256` pinning, `job_id` matching, and Ed25519 signatures.
//! - Every write goes through `ensure_agent_file_writable` first.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use serde::{Deserialize, Serialize};

use crate::agent_charter::{load_agent_charter_with_manual, AGENT_CHARTER_KEY};
use crate::agent_limits::{load_agent_limits, validate_host_list, validate_path_list};
use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::client_identity::load_client_identity;
use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::proxy::HostAllowlist;
use crate::store::StoreError;
use crate::{
    load_signer_registry, normalize_signer_pubkey_hex, validate_signer_id, SignerRegistryView,
};

pub const JOB_CONTRACT_PREFIX: &str = "s3a-harness/agent/contract/";
pub const JOB_CONTRACT_SIGNATURE_PREFIX: &str = "s3a-harness/agent/contract-signature/";
pub const JOB_CONTRACT_SCHEMA: &str = "s3a.agent.contract";
pub const JOB_CONTRACT_SIGNATURE_SCHEMA: &str = "s3a.agent.contract.signature";
pub const JOB_CONTRACT_VERSION: u32 = 1;
pub const JOB_CONTRACT_SIGNATURE_VERSION: u32 = 1;
pub const MAX_CONTRACT_SEQ: usize = 999_999;
pub const MAX_SCOPE_CHARS: usize = 4_000;

pub fn job_contract_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", JOB_CONTRACT_PREFIX, seq)
}

pub fn contract_signature_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", JOB_CONTRACT_SIGNATURE_PREFIX, seq)
}

pub fn contract_signature_message(
    agent_name: &str,
    agent_id: &str,
    contract_seq: usize,
    contract_sha256: &str,
    job_id: &str,
    human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    format!(
        "s3a.agent.contract.signature.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         contract_seq={}\n\
         contract_sha256={}\n\
         job_id={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        agent_name, agent_id, contract_seq, contract_sha256, job_id, human_id, public_key_hex
    )
    .into_bytes()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobContractDataBounds {
    pub read_paths: Vec<String>,
    pub write_paths: Vec<String>,
    pub egress_hosts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobContractInput {
    pub job_id: String,
    pub scope: String,
    pub tools: Vec<String>,
    pub data_bounds: JobContractDataBounds,
    pub involves_live_changes: bool,
    pub involves_customer_contact: bool,
    pub involves_personal_data: bool,
    pub starts_at_ms: u64,
    pub ends_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContractClientPin {
    pub client_name: String,
    pub project_number: Option<String>,
    pub project_name: Option<String>,
    pub identity_seq: usize,
    pub identity_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobContractEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub job_id: String,
    pub client: ContractClientPin,
    pub principal_human_id: String,
    pub scope: String,
    pub tools: Vec<String>,
    pub data_bounds: JobContractDataBounds,
    pub involves_live_changes: bool,
    pub involves_customer_contact: bool,
    pub involves_personal_data: bool,
    pub starts_at_ms: u64,
    pub ends_at_ms: u64,
    pub charter_sha256: String,
    pub limits_seq: usize,
    pub limits_sha256: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContractSignatureEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub contract_seq: usize,
    pub contract_sha256: String,
    pub job_id: String,
    pub human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContractSignatureView {
    pub entry: ContractSignatureEntry,
    pub signature_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobContractRecordView {
    pub entry: JobContractEntry,
    pub contract_sha256: String,
    pub signature: Option<ContractSignatureView>,
    pub signature_status: String,
    pub client_identity_current: bool,
    pub charter_current: bool,
    pub limits_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobContractsView {
    pub agent_name: String,
    pub agent_id: String,
    pub contracts: Vec<JobContractRecordView>,
}

fn validate_job_id(job_id: &str) -> Result<(), StoreError> {
    if job_id.is_empty() || job_id.len() > 64 {
        return Err(StoreError::Validation(
            "job_id must be 1-64 characters".to_string(),
        ));
    }
    if job_id.starts_with('.') {
        return Err(StoreError::Validation(
            "job_id must not start with '.'".to_string(),
        ));
    }
    if !job_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(StoreError::Validation(format!(
            "Invalid job_id '{}': only [A-Za-z0-9._-] are permitted",
            job_id
        )));
    }
    Ok(())
}

fn validate_scope(scope: &str) -> Result<(), StoreError> {
    let chars = scope.chars().count();
    if chars == 0 || chars > MAX_SCOPE_CHARS {
        return Err(StoreError::Validation(format!(
            "scope must be 1-{} characters",
            MAX_SCOPE_CHARS
        )));
    }
    if scope.trim() != scope {
        return Err(StoreError::Validation(
            "scope must not have leading or trailing whitespace".to_string(),
        ));
    }
    if scope.contains('\0') {
        return Err(StoreError::Validation(
            "scope must not contain NUL".to_string(),
        ));
    }
    Ok(())
}

fn path_covered_by_limits(requested: &str, limit_paths: &[String]) -> bool {
    let req_parts: Vec<&str> = requested.split('/').collect();
    limit_paths.iter().any(|lp| {
        let lim_parts: Vec<&str> = lp.split('/').collect();
        req_parts.starts_with(&lim_parts)
    })
}

fn host_covered_by_limits(requested: &str, limit_hosts: &[String]) -> bool {
    if let Some(req_dom) = requested.strip_prefix("*.") {
        limit_hosts.iter().any(|lh| {
            if let Some(lim_dom) = lh.strip_prefix("*.") {
                req_dom == lim_dom || req_dom.ends_with(&format!(".{}", lim_dom))
            } else {
                false
            }
        })
    } else {
        HostAllowlist::new(limit_hosts.iter().map(|s| s.as_str())).is_allowed(requested)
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

fn signature_status_for_entry(
    entry: &ContractSignatureEntry,
    registry: &SignerRegistryView,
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

type VerifiedContracts = (
    String,
    Vec<(JobContractEntry, Vec<u8>)>,
    Vec<(ContractSignatureEntry, Vec<u8>)>,
);

fn verify_and_load_contracts(path: &Path, name: &str) -> Result<VerifiedContracts, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let tile18 = load_matching_tile18_record(path, name)?;
    let expected_agent_id = format_agent_id(tile18.agent_id);

    let all_docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut contract_map: BTreeMap<usize, String> = BTreeMap::new();
    let mut sig_map: BTreeMap<usize, String> = BTreeMap::new();

    for meta in all_docs {
        if let Some(rest) = meta.key.strip_prefix(JOB_CONTRACT_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed contract key '{}'", meta.key))
            })?;
            if seq > MAX_CONTRACT_SEQ {
                return Err(StoreError::Validation(format!(
                    "Contract seq {} exceeds max {}",
                    seq, MAX_CONTRACT_SEQ
                )));
            }
            if contract_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate contract seq {}",
                    seq
                )));
            }
        } else if let Some(rest) = meta.key.strip_prefix(JOB_CONTRACT_SIGNATURE_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed contract signature key '{}'", meta.key))
            })?;
            if seq > MAX_CONTRACT_SEQ {
                return Err(StoreError::Validation(format!(
                    "Contract signature seq {} exceeds max {}",
                    seq, MAX_CONTRACT_SEQ
                )));
            }
            if sig_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate contract signature seq {}",
                    seq
                )));
            }
        }
    }

    let mut contracts = Vec::with_capacity(contract_map.len());
    let mut seen_job_ids = HashSet::new();
    for (expected_seq, (seq, key)) in contract_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Contract sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::NotFound(format!("Missing contract record '{}'", key)))?;
        let entry: JobContractEntry = serde_json::from_slice(&bytes).map_err(StoreError::Json)?;

        if entry.schema != JOB_CONTRACT_SCHEMA || entry.version != JOB_CONTRACT_VERSION {
            return Err(StoreError::Validation(format!(
                "Unexpected contract schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Contract '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Contract seq mismatch in '{}': expected {}, got {}",
                key, seq, entry.seq
            )));
        }
        let expected_prev = contracts.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Contract '{}' prev_sha256 mismatch",
                key
            )));
        }
        validate_job_id(&entry.job_id)?;
        if !seen_job_ids.insert(entry.job_id.clone()) {
            return Err(StoreError::Validation(format!(
                "Duplicate job_id '{}' in contracts",
                entry.job_id
            )));
        }
        validate_signer_id(&entry.principal_human_id)?;
        validate_scope(&entry.scope)?;
        if entry.starts_at_ms == 0
            || entry.ends_at_ms == 0
            || entry.starts_at_ms >= entry.ends_at_ms
        {
            return Err(StoreError::Validation(format!(
                "Invalid contract time window in '{}'",
                key
            )));
        }
        validate_path_list(&entry.data_bounds.read_paths, "read_paths")?;
        validate_path_list(&entry.data_bounds.write_paths, "write_paths")?;
        validate_host_list(&entry.data_bounds.egress_hosts)?;

        contracts.push((entry, bytes));
    }

    if sig_map.len() > contracts.len() {
        return Err(StoreError::Validation(
            "More contract signatures than contracts".to_string(),
        ));
    }

    let mut sigs = Vec::with_capacity(sig_map.len());
    for (expected_seq, (seq, key)) in sig_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Contract signature sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::NotFound(format!("Missing contract signature record '{}'", key))
            })?;
        let entry: ContractSignatureEntry =
            serde_json::from_slice(&bytes).map_err(StoreError::Json)?;

        if entry.schema != JOB_CONTRACT_SIGNATURE_SCHEMA
            || entry.version != JOB_CONTRACT_SIGNATURE_VERSION
        {
            return Err(StoreError::Validation(format!(
                "Unexpected contract signature schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Contract signature '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq || entry.contract_seq != seq {
            return Err(StoreError::Validation(format!(
                "Contract signature seq mismatch in '{}'",
                key
            )));
        }
        let expected_prev = sigs.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Contract signature '{}' prev_sha256 mismatch",
                key
            )));
        }
        let (contract_entry, contract_bytes) = &contracts[seq];
        let expected_contract_sha = sha256_hex(contract_bytes);
        if entry.contract_sha256 != expected_contract_sha {
            return Err(StoreError::Validation(format!(
                "Contract signature '{}' contract_sha256 mismatch",
                key
            )));
        }
        if entry.job_id != contract_entry.job_id {
            return Err(StoreError::Validation(format!(
                "Contract signature '{}' job_id mismatch",
                key
            )));
        }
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
        let msg = contract_signature_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.contract_seq,
            &entry.contract_sha256,
            &entry.job_id,
            &entry.human_id,
            &entry.public_key_hex,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!(
                "Contract signature '{}' verification failed: {}",
                key, e
            ))
        })?;

        sigs.push((entry, bytes));
    }

    Ok((expected_agent_id, contracts, sigs))
}

pub fn add_job_contract(
    root: &Path,
    name: &str,
    input: &JobContractInput,
    principal_human_id: &str,
    signing_key: &SigningKey,
) -> Result<(JobContractEntry, ContractSignatureEntry), StoreError> {
    validate_signer_id(principal_human_id)?;
    validate_job_id(&input.job_id)?;
    validate_scope(&input.scope)?;
    if input.starts_at_ms == 0 || input.ends_at_ms == 0 || input.starts_at_ms >= input.ends_at_ms {
        return Err(StoreError::Validation(
            "starts_at_ms and ends_at_ms must be positive with starts_at_ms < ends_at_ms"
                .to_string(),
        ));
    }

    let mut seen_tools = HashSet::with_capacity(input.tools.len());
    for t in &input.tools {
        if !seen_tools.insert(t.as_str()) {
            return Err(StoreError::Validation(format!(
                "Duplicate tool '{}' in contract",
                t
            )));
        }
    }
    validate_path_list(&input.data_bounds.read_paths, "read_paths")?;
    validate_path_list(&input.data_bounds.write_paths, "write_paths")?;
    validate_host_list(&input.data_bounds.egress_hosts)?;

    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let (agent_id, existing_contracts, existing_sigs) = verify_and_load_contracts(&path, name)?;
    if existing_contracts
        .iter()
        .any(|(c, _)| c.job_id == input.job_id)
    {
        return Err(StoreError::Validation(format!(
            "Duplicate job_id '{}'",
            input.job_id
        )));
    }
    if existing_contracts.len() != existing_sigs.len() {
        return Err(StoreError::Validation(
            "Cannot add contract while an existing contract is unsigned".to_string(),
        ));
    }

    let client_view = load_client_identity(root)?;
    let (client_cur, client_seq, client_sha) = match (
        client_view.current,
        client_view.current_seq,
        client_view.current_sha256,
    ) {
        (Some(c), Some(s), Some(h)) => (c, s, h),
        _ => {
            return Err(StoreError::Validation(
                "No current client identity recorded; run `client set` first".to_string(),
            ))
        }
    };

    let (charter, _) = load_agent_charter_with_manual(root, name)?.ok_or_else(|| {
        StoreError::Validation(format!("No charter recorded for agent '{}'", name))
    })?;
    let charter_bytes = read_document_record(&path, AGENT_CHARTER_KEY)
        .map_err(StoreError::Validation)?
        .ok_or_else(|| {
            StoreError::Validation(format!("Missing charter document for agent '{}'", name))
        })?;
    let charter_sha256 = sha256_hex(&charter_bytes);

    for t in &input.tools {
        if !charter.tools.iter().any(|ct| ct == t) {
            return Err(StoreError::Validation(format!(
                "Tool '{}' is not in agent '{}' charter tools",
                t, name
            )));
        }
    }

    let limits_view = load_agent_limits(root, name)?;
    let (limits_cur, limits_seq, limits_sha256) = match (
        limits_view.current,
        limits_view.current_seq,
        limits_view.current_sha256,
    ) {
        (Some(l), Some(s), Some(h)) => (l, s, h),
        _ => {
            return Err(StoreError::Validation(format!(
                "No current limits recorded for agent '{}'",
                name
            )))
        }
    };

    for rp in &input.data_bounds.read_paths {
        if !path_covered_by_limits(rp, &limits_cur.read_paths) {
            return Err(StoreError::Validation(format!(
                "Contract read_path '{}' is outside current limits",
                rp
            )));
        }
    }
    for wp in &input.data_bounds.write_paths {
        if !path_covered_by_limits(wp, &limits_cur.write_paths) {
            return Err(StoreError::Validation(format!(
                "Contract write_path '{}' is outside current limits",
                wp
            )));
        }
    }
    for eh in &input.data_bounds.egress_hosts {
        if !host_covered_by_limits(eh, &limits_cur.egress_hosts) {
            return Err(StoreError::Validation(format!(
                "Contract egress_host '{}' is outside current limits",
                eh
            )));
        }
    }

    let registry = load_signer_registry(root)?;
    let signer_pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let reg_key = registry
        .keys
        .iter()
        .find(|k| k.human_id == principal_human_id && k.status == "active")
        .ok_or_else(|| {
            StoreError::Validation(format!(
                "No active registered key for human '{}'",
                principal_human_id
            ))
        })?;
    if reg_key.public_key_hex != signer_pk_hex {
        return Err(StoreError::Validation(format!(
            "Signing key does not match active registered key for human '{}'",
            principal_human_id
        )));
    }

    let seq = existing_contracts.len();
    if seq > MAX_CONTRACT_SEQ {
        return Err(StoreError::Validation(format!(
            "Contract sequence limit ({}) exceeded",
            MAX_CONTRACT_SEQ
        )));
    }
    let prev_sha256 = existing_contracts.last().map(|(_, b)| sha256_hex(b));
    let contract = JobContractEntry {
        schema: JOB_CONTRACT_SCHEMA.to_string(),
        version: JOB_CONTRACT_VERSION,
        agent_name: name.to_string(),
        agent_id: agent_id.clone(),
        seq,
        prev_sha256,
        job_id: input.job_id.clone(),
        client: ContractClientPin {
            client_name: client_cur.client_name,
            project_number: client_cur.project_number,
            project_name: client_cur.project_name,
            identity_seq: client_seq,
            identity_sha256: client_sha,
        },
        principal_human_id: principal_human_id.to_string(),
        scope: input.scope.clone(),
        tools: input.tools.clone(),
        data_bounds: input.data_bounds.clone(),
        involves_live_changes: input.involves_live_changes,
        involves_customer_contact: input.involves_customer_contact,
        involves_personal_data: input.involves_personal_data,
        starts_at_ms: input.starts_at_ms,
        ends_at_ms: input.ends_at_ms,
        charter_sha256,
        limits_seq,
        limits_sha256,
        written_at_ms: now_ms(),
    };
    let contract_bytes = serde_json::to_vec(&contract).map_err(StoreError::Json)?;
    let contract_sha256 = sha256_hex(&contract_bytes);
    write_document_record_kind(
        &path,
        DOC_KIND_JSON,
        &job_contract_key(seq),
        &contract_bytes,
    )
    .map_err(StoreError::Validation)?;

    let sig_prev = existing_sigs.last().map(|(_, b)| sha256_hex(b));
    let msg = contract_signature_message(
        name,
        &agent_id,
        seq,
        &contract_sha256,
        &input.job_id,
        principal_human_id,
        &signer_pk_hex,
    );
    let signature_hex = hex::encode(signing_key.sign(&msg).to_bytes());
    let sig_entry = ContractSignatureEntry {
        schema: JOB_CONTRACT_SIGNATURE_SCHEMA.to_string(),
        version: JOB_CONTRACT_SIGNATURE_VERSION,
        agent_name: name.to_string(),
        agent_id,
        seq,
        prev_sha256: sig_prev,
        contract_seq: seq,
        contract_sha256,
        job_id: input.job_id.clone(),
        human_id: principal_human_id.to_string(),
        public_key_hex: signer_pk_hex,
        registry_key_seq: reg_key.add_seq,
        signature_hex,
        written_at_ms: now_ms(),
    };
    let sig_bytes = serde_json::to_vec(&sig_entry).map_err(StoreError::Json)?;
    write_document_record_kind(
        &path,
        DOC_KIND_JSON,
        &contract_signature_key(seq),
        &sig_bytes,
    )
    .map_err(StoreError::Validation)?;

    Ok((contract, sig_entry))
}

pub fn load_job_contracts(root: &Path, name: &str) -> Result<JobContractsView, StoreError> {
    let path = agent_file_path(root, name)?;
    let (agent_id, contracts, sigs) = verify_and_load_contracts(&path, name)?;
    let registry = load_signer_registry(root)?;

    let current_client_sha = load_client_identity(root)
        .ok()
        .and_then(|v| v.current_sha256);
    let current_charter_sha = read_document_record(&path, AGENT_CHARTER_KEY)
        .ok()
        .flatten()
        .map(|b| sha256_hex(&b));
    let current_limits_sha = load_agent_limits(root, name)
        .ok()
        .and_then(|v| v.current_sha256);

    let views = contracts
        .into_iter()
        .enumerate()
        .map(|(idx, (entry, bytes))| {
            let contract_sha256 = sha256_hex(&bytes);
            let (signature, signature_status) = match sigs.get(idx) {
                Some((s, _)) => {
                    let st = signature_status_for_entry(s, &registry);
                    (
                        Some(ContractSignatureView {
                            entry: s.clone(),
                            signature_status: st.clone(),
                        }),
                        st,
                    )
                }
                None => (None, "unsigned".to_string()),
            };
            let client_identity_current =
                current_client_sha.as_deref() == Some(entry.client.identity_sha256.as_str());
            let charter_current =
                current_charter_sha.as_deref() == Some(entry.charter_sha256.as_str());
            let limits_current =
                current_limits_sha.as_deref() == Some(entry.limits_sha256.as_str());
            JobContractRecordView {
                entry,
                contract_sha256,
                signature,
                signature_status,
                client_identity_current,
                charter_current,
                limits_current,
            }
        })
        .collect();

    Ok(JobContractsView {
        agent_name: name.to_string(),
        agent_id,
        contracts: views,
    })
}

pub fn find_job_contract<'a>(
    view: &'a JobContractsView,
    job_id: &str,
) -> Option<&'a JobContractRecordView> {
    view.contracts.iter().find(|c| c.entry.job_id == job_id)
}
