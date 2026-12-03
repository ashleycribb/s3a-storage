//! Signed (human) or self-reported end-of-job certificate records stored in Tile 23 (`s3a_engine::document`).
//!
//! Design rules:
//! - A certificate is a record of what was reported; it is NOT a verdict, grants NO permission,
//!   and never alters Tile 18, contracts, limits, or enforcement.
//! - Evidence and audit files are opened read-only and hashed by the harness.
//! - Every read verifies key shapes, contiguous `seq` (`0..n`), `agent_name`, `agent_id`,
//!   `prev_sha256` chains, `contract_sha256` pinning, and Ed25519 signatures.
//! - Every write goes through `ensure_agent_file_writable` first.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use s3a_core::document::DOC_KIND_JSON;
use s3a_engine::document::{list_all_documents, read_document_record, write_document_record_kind};
use serde::{Deserialize, Serialize};

use crate::agent_memory::{now_ms, parse_seq_filename, sha256_hex};
use crate::enforcement::{AuditEntry, AuditLog};
use crate::named_agent::{
    agent_file_path, ensure_agent_file_writable, format_agent_id, load_matching_tile18_record,
};
use crate::sandbox::Sandbox;
use crate::store::StoreError;
use crate::{
    load_pinned_contracts, load_signer_registry, normalize_signer_pubkey_hex,
    validate_relative_path, validate_signer_id, SignerRegistryView,
};

pub const JOB_CERTIFICATE_PREFIX: &str = "s3a-harness/agent/certificate/";
pub const JOB_CERTIFICATE_SIGNATURE_PREFIX: &str = "s3a-harness/agent/certificate-signature/";
pub const JOB_CERTIFICATE_SCHEMA: &str = "s3a.agent.certificate";
pub const JOB_CERTIFICATE_SIGNATURE_SCHEMA: &str = "s3a.agent.certificate.signature";
pub const JOB_CERTIFICATE_VERSION: u32 = 1;
pub const JOB_CERTIFICATE_SIGNATURE_VERSION: u32 = 1;
pub const MAX_CERTIFICATE_SEQ: usize = 999_999;
pub const MAX_CERT_TEXT_CHARS: usize = 4_000;

pub fn job_certificate_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", JOB_CERTIFICATE_PREFIX, seq)
}

pub fn certificate_signature_key(seq: usize) -> String {
    format!("{}{:06}.v1.json", JOB_CERTIFICATE_SIGNATURE_PREFIX, seq)
}

pub fn certificate_signature_message(
    agent_name: &str,
    agent_id: &str,
    certificate_seq: usize,
    certificate_sha256: &str,
    contract_seq: usize,
    human_id: &str,
    public_key_hex: &str,
) -> Vec<u8> {
    format!(
        "s3a.agent.certificate.signature.v1\n\
         agent_name={}\n\
         agent_id={}\n\
         certificate_seq={}\n\
         certificate_sha256={}\n\
         contract_seq={}\n\
         human_id={}\n\
         public_key_hex={}\n",
        agent_name,
        agent_id,
        certificate_seq,
        certificate_sha256,
        contract_seq,
        human_id,
        public_key_hex
    )
    .into_bytes()
}

pub enum CertificateAuthor<'a> {
    SelfReport,
    Human {
        human_id: &'a str,
        signing_key: &'a SigningKey,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CertificateWorkItemInput {
    pub description: String,
    pub tools_used: Vec<String>,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct JobCertificateInput {
    pub work_items: Vec<CertificateWorkItemInput>,
    pub open_items: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateEvidenceEntry {
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateWorkItemEntry {
    pub description: String,
    pub tools_used: Vec<String>,
    pub evidence: Vec<CertificateEvidenceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateAuditSummary {
    pub path: String,
    pub file_sha256: String,
    pub entries: usize,
    pub first_seq: u64,
    pub last_seq: u64,
    pub last_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobCertificateEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub contract_seq: usize,
    pub contract_sha256: String,
    pub job_id: String,
    pub author_kind: String,
    pub author_id: String,
    pub work_items: Vec<CertificateWorkItemEntry>,
    pub open_items: Vec<String>,
    pub audit: Option<CertificateAuditSummary>,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateSignatureEntry {
    pub schema: String,
    pub version: u32,
    pub agent_name: String,
    pub agent_id: String,
    pub seq: usize,
    pub prev_sha256: Option<String>,
    pub certificate_seq: usize,
    pub certificate_sha256: String,
    pub contract_seq: usize,
    pub human_id: String,
    pub public_key_hex: String,
    pub registry_key_seq: usize,
    pub signature_hex: String,
    pub written_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateSignatureView {
    pub entry: CertificateSignatureEntry,
    pub signature_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobCertificateRecordView {
    pub entry: JobCertificateEntry,
    pub certificate_sha256: String,
    pub signature: Option<CertificateSignatureView>,
    pub signature_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobCertificatesView {
    pub agent_name: String,
    pub agent_id: String,
    pub certificates: Vec<JobCertificateRecordView>,
}

fn validate_cert_text(label: &str, value: &str) -> Result<(), StoreError> {
    let chars = value.chars().count();
    if chars == 0 || chars > MAX_CERT_TEXT_CHARS {
        return Err(StoreError::Validation(format!(
            "{} must be 1-{} characters",
            label, MAX_CERT_TEXT_CHARS
        )));
    }
    if value.trim() != value {
        return Err(StoreError::Validation(format!(
            "{} must not have leading or trailing whitespace",
            label
        )));
    }
    if value.contains('\0') {
        return Err(StoreError::Validation(format!(
            "{} must not contain NUL",
            label
        )));
    }
    Ok(())
}

fn validate_evidence_path(p: &str) -> Result<(), StoreError> {
    validate_relative_path(p)?;
    let first = p.split('/').next().unwrap_or("");
    if matches!(first, "agents" | "humans" | "client") {
        return Err(StoreError::Validation(format!(
            "Evidence path '{}' must not lie under agents/, humans/, or client/",
            p
        )));
    }
    Ok(())
}

fn read_file_readonly_and_hash(
    sandbox: &Sandbox,
    rel_path: &str,
) -> Result<(Vec<u8>, String), StoreError> {
    let resolved = sandbox
        .resolve_read_path(rel_path)
        .map_err(|e| StoreError::Validation(e.to_string()))?;
    let meta = std::fs::metadata(&resolved)?;
    if !meta.is_file() {
        return Err(StoreError::Validation(format!(
            "Path '{}' is not a regular file",
            rel_path
        )));
    }
    let mut file = File::open(&resolved)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let sha = sha256_hex(&bytes);
    Ok((bytes, sha))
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
    entry: &CertificateSignatureEntry,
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

type VerifiedCertificates = (
    String,
    Vec<(JobCertificateEntry, Vec<u8>)>,
    HashMap<usize, CertificateSignatureEntry>,
);

fn verify_and_load_certificates(
    root: &Path,
    path: &Path,
    name: &str,
) -> Result<VerifiedCertificates, StoreError> {
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let tile18 = load_matching_tile18_record(path, name)?;
    let expected_agent_id = format_agent_id(tile18.agent_id);
    let contracts_view = load_pinned_contracts(root, name)?;
    let contract_by_seq: HashMap<usize, &str> = contracts_view
        .contracts
        .iter()
        .map(|c| (c.entry.seq, c.contract_sha256.as_str()))
        .collect();

    let all_docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut cert_map: BTreeMap<usize, String> = BTreeMap::new();
    let mut sig_map: BTreeMap<usize, String> = BTreeMap::new();

    for meta in all_docs {
        if let Some(rest) = meta.key.strip_prefix(JOB_CERTIFICATE_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!("Malformed certificate key '{}'", meta.key))
            })?;
            if seq > MAX_CERTIFICATE_SEQ {
                return Err(StoreError::Validation(format!(
                    "Certificate seq {} exceeds max {}",
                    seq, MAX_CERTIFICATE_SEQ
                )));
            }
            if cert_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate certificate seq {}",
                    seq
                )));
            }
        } else if let Some(rest) = meta.key.strip_prefix(JOB_CERTIFICATE_SIGNATURE_PREFIX) {
            let seq = parse_seq_filename(rest).ok_or_else(|| {
                StoreError::Validation(format!(
                    "Malformed certificate signature key '{}'",
                    meta.key
                ))
            })?;
            if seq > MAX_CERTIFICATE_SEQ {
                return Err(StoreError::Validation(format!(
                    "Certificate signature seq {} exceeds max {}",
                    seq, MAX_CERTIFICATE_SEQ
                )));
            }
            if sig_map.insert(seq, meta.key.clone()).is_some() {
                return Err(StoreError::Validation(format!(
                    "Duplicate certificate signature seq {}",
                    seq
                )));
            }
        }
    }

    let mut certs = Vec::with_capacity(cert_map.len());
    for (expected_seq, (seq, key)) in cert_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Certificate sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| StoreError::NotFound(format!("Missing certificate record '{}'", key)))?;
        let entry: JobCertificateEntry =
            serde_json::from_slice(&bytes).map_err(StoreError::Json)?;

        if entry.schema != JOB_CERTIFICATE_SCHEMA || entry.version != JOB_CERTIFICATE_VERSION {
            return Err(StoreError::Validation(format!(
                "Unexpected certificate schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Certificate '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Certificate seq mismatch in '{}': expected {}, got {}",
                key, seq, entry.seq
            )));
        }
        let expected_prev = certs.last().map(|(_, b): &(_, Vec<u8>)| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Certificate '{}' prev_sha256 mismatch",
                key
            )));
        }
        let expected_contract_sha = contract_by_seq.get(&entry.contract_seq).ok_or_else(|| {
            StoreError::Validation(format!(
                "Certificate '{}' references missing contract_seq {}",
                key, entry.contract_seq
            ))
        })?;
        if entry.contract_sha256 != *expected_contract_sha {
            return Err(StoreError::Validation(format!(
                "Certificate '{}' contract_sha256 mismatch",
                key
            )));
        }
        if entry.author_kind != "self" && entry.author_kind != "human" {
            return Err(StoreError::Validation(format!(
                "Invalid author_kind '{}' in '{}'",
                entry.author_kind, key
            )));
        }
        if entry.work_items.is_empty() {
            return Err(StoreError::Validation(format!(
                "Certificate '{}' has empty work_items",
                key
            )));
        }
        for wi in &entry.work_items {
            validate_cert_text("description", &wi.description)?;
            for ev in &wi.evidence {
                validate_evidence_path(&ev.path)?;
            }
        }
        for oi in &entry.open_items {
            validate_cert_text("open_item", oi)?;
        }

        certs.push((entry, bytes));
    }

    let mut sig_by_cert_seq: HashMap<usize, CertificateSignatureEntry> = HashMap::new();
    let mut sigs_bytes: Vec<Vec<u8>> = Vec::with_capacity(sig_map.len());
    for (expected_seq, (seq, key)) in sig_map.into_iter().enumerate() {
        if seq != expected_seq {
            return Err(StoreError::Validation(format!(
                "Certificate signature sequence gap: expected {}, found {}",
                expected_seq, seq
            )));
        }
        let bytes = read_document_record(path, &key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::NotFound(format!("Missing certificate signature '{}'", key))
            })?;
        let entry: CertificateSignatureEntry =
            serde_json::from_slice(&bytes).map_err(StoreError::Json)?;

        if entry.schema != JOB_CERTIFICATE_SIGNATURE_SCHEMA
            || entry.version != JOB_CERTIFICATE_SIGNATURE_VERSION
        {
            return Err(StoreError::Validation(format!(
                "Unexpected certificate signature schema/version in '{}'",
                key
            )));
        }
        if entry.agent_name != name || entry.agent_id != expected_agent_id {
            return Err(StoreError::Validation(format!(
                "Certificate signature '{}' does not belong to agent '{}'",
                key, name
            )));
        }
        if entry.seq != seq {
            return Err(StoreError::Validation(format!(
                "Certificate signature seq mismatch in '{}'",
                key
            )));
        }
        let expected_prev = sigs_bytes.last().map(|b| sha256_hex(b));
        if entry.prev_sha256 != expected_prev {
            return Err(StoreError::Validation(format!(
                "Certificate signature '{}' prev_sha256 mismatch",
                key
            )));
        }
        let (cert_entry, cert_bytes) = certs.get(entry.certificate_seq).ok_or_else(|| {
            StoreError::Validation(format!(
                "Certificate signature '{}' references missing certificate_seq {}",
                key, entry.certificate_seq
            ))
        })?;
        if cert_entry.author_kind != "human" || cert_entry.author_id != entry.human_id {
            return Err(StoreError::Validation(format!(
                "Certificate signature '{}' author mismatch",
                key
            )));
        }
        if entry.contract_seq != cert_entry.contract_seq {
            return Err(StoreError::Validation(format!(
                "Certificate signature '{}' contract_seq mismatch",
                key
            )));
        }
        if entry.certificate_sha256 != sha256_hex(cert_bytes) {
            return Err(StoreError::Validation(format!(
                "Certificate signature '{}' certificate_sha256 mismatch",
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
        let msg = certificate_signature_message(
            &entry.agent_name,
            &entry.agent_id,
            entry.certificate_seq,
            &entry.certificate_sha256,
            entry.contract_seq,
            &entry.human_id,
            &entry.public_key_hex,
        );
        vk.verify(&msg, &sig).map_err(|e| {
            StoreError::Validation(format!(
                "Certificate signature '{}' verification failed: {}",
                key, e
            ))
        })?;

        if sig_by_cert_seq
            .insert(entry.certificate_seq, entry)
            .is_some()
        {
            return Err(StoreError::Validation(format!(
                "Duplicate signature for certificate_seq {}",
                seq
            )));
        }
        sigs_bytes.push(bytes);
    }

    for (cert_entry, _) in &certs {
        if cert_entry.author_kind == "human" && !sig_by_cert_seq.contains_key(&cert_entry.seq) {
            return Err(StoreError::Validation(format!(
                "Human certificate seq {} is missing its signature",
                cert_entry.seq
            )));
        }
    }

    Ok((expected_agent_id, certs, sig_by_cert_seq))
}

pub fn add_job_certificate(
    root: &Path,
    name: &str,
    contract_seq: usize,
    input: &JobCertificateInput,
    author: CertificateAuthor<'_>,
    audit_path: Option<&str>,
) -> Result<JobCertificateEntry, StoreError> {
    if input.work_items.is_empty() {
        return Err(StoreError::Validation(
            "Certificate requires at least one work item".to_string(),
        ));
    }
    for wi in &input.work_items {
        validate_cert_text("description", &wi.description)?;
        let mut seen_ev = HashSet::with_capacity(wi.evidence.len());
        for ev in &wi.evidence {
            validate_evidence_path(ev)?;
            if !seen_ev.insert(ev.as_str()) {
                return Err(StoreError::Validation(format!(
                    "Duplicate evidence path '{}' in work item",
                    ev
                )));
            }
        }
    }
    for oi in &input.open_items {
        validate_cert_text("open_item", oi)?;
    }

    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    ensure_agent_file_writable(&path)?;

    let contracts_view = load_pinned_contracts(root, name)?;
    let contract_rec = contracts_view
        .contracts
        .iter()
        .find(|c| c.entry.seq == contract_seq)
        .ok_or_else(|| {
            StoreError::NotFound(format!(
                "Contract seq {} not found for agent '{}'",
                contract_seq, name
            ))
        })?;
    if contract_rec.signature_status != "verified" {
        return Err(StoreError::Validation(format!(
            "Cannot certify against contract seq {}: signature status is '{}'",
            contract_seq, contract_rec.signature_status
        )));
    }

    for wi in &input.work_items {
        for tool in &wi.tools_used {
            if !contract_rec.entry.tools.iter().any(|ct| ct == tool) {
                return Err(StoreError::Validation(format!(
                    "Tool '{}' is not in contract seq {} tools",
                    tool, contract_seq
                )));
            }
        }
    }

    let (author_kind, author_id, human_signer) = match author {
        CertificateAuthor::SelfReport => ("self".to_string(), name.to_string(), None),
        CertificateAuthor::Human {
            human_id,
            signing_key,
        } => {
            validate_signer_id(human_id)?;
            let registry = load_signer_registry(root)?;
            let pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
            let reg_key = registry
                .keys
                .iter()
                .find(|k| k.human_id == human_id && k.status == "active")
                .ok_or_else(|| {
                    StoreError::Validation(format!(
                        "No active registered key for human '{}'",
                        human_id
                    ))
                })?;
            if reg_key.public_key_hex != pk_hex {
                return Err(StoreError::Validation(format!(
                    "Signing key does not match active registered key for human '{}'",
                    human_id
                )));
            }
            (
                "human".to_string(),
                human_id.to_string(),
                Some((human_id, signing_key, pk_hex, reg_key.add_seq)),
            )
        }
    };

    let (agent_id, existing_certs, existing_sigs) =
        verify_and_load_certificates(root, &path, name)?;
    if existing_certs.iter().any(|(c, _)| {
        c.contract_seq == contract_seq && c.author_kind == author_kind && c.author_id == author_id
    }) {
        return Err(StoreError::Validation(format!(
            "Certificate already exists for contract_seq={} author_kind='{}' author_id='{}'",
            contract_seq, author_kind, author_id
        )));
    }

    let sandbox = Sandbox::new(root, true).map_err(|e| StoreError::Validation(e.to_string()))?;
    let mut work_items = Vec::with_capacity(input.work_items.len());
    for wi in &input.work_items {
        let mut evidence = Vec::with_capacity(wi.evidence.len());
        for ev_path in &wi.evidence {
            let (bytes, sha) = read_file_readonly_and_hash(&sandbox, ev_path)?;
            evidence.push(CertificateEvidenceEntry {
                path: ev_path.clone(),
                sha256: sha,
                size_bytes: bytes.len() as u64,
            });
        }
        work_items.push(CertificateWorkItemEntry {
            description: wi.description.clone(),
            tools_used: wi.tools_used.clone(),
            evidence,
        });
    }

    let audit = match audit_path {
        Some(ap) => {
            validate_relative_path(ap)?;
            let (bytes, file_sha256) = read_file_readonly_and_hash(&sandbox, ap)?;
            let text = String::from_utf8(bytes).map_err(|e| {
                StoreError::Validation(format!("Audit log '{}' is not valid UTF-8: {}", ap, e))
            })?;
            let mut entries: Vec<AuditEntry> = Vec::new();
            for (idx, line) in text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                let entry: AuditEntry = serde_json::from_str(line).map_err(|e| {
                    StoreError::Validation(format!(
                        "Invalid AuditEntry JSON in '{}' line {}: {}",
                        ap,
                        idx + 1,
                        e
                    ))
                })?;
                entries.push(entry);
            }
            AuditLog::verify_chain(&entries).map_err(|bad_seq| {
                StoreError::Validation(format!(
                    "Audit log '{}' hash chain verification failed at seq {}",
                    ap, bad_seq
                ))
            })?;
            let first_seq = entries.first().map(|e| e.seq).unwrap_or(0);
            let last_seq = entries.last().map(|e| e.seq).unwrap_or(0);
            let last_hash = entries.last().map(|e| e.hash.clone()).unwrap_or_default();
            Some(CertificateAuditSummary {
                path: ap.to_string(),
                file_sha256,
                entries: entries.len(),
                first_seq,
                last_seq,
                last_hash,
            })
        }
        None => None,
    };

    let cert_seq = existing_certs.len();
    if cert_seq > MAX_CERTIFICATE_SEQ {
        return Err(StoreError::Validation(format!(
            "Certificate sequence limit ({}) exceeded",
            MAX_CERTIFICATE_SEQ
        )));
    }
    let prev_sha256 = existing_certs.last().map(|(_, b)| sha256_hex(b));
    let entry = JobCertificateEntry {
        schema: JOB_CERTIFICATE_SCHEMA.to_string(),
        version: JOB_CERTIFICATE_VERSION,
        agent_name: name.to_string(),
        agent_id: agent_id.clone(),
        seq: cert_seq,
        prev_sha256,
        contract_seq,
        contract_sha256: contract_rec.contract_sha256.clone(),
        job_id: contract_rec.entry.job_id.clone(),
        author_kind,
        author_id,
        work_items,
        open_items: input.open_items.clone(),
        audit,
        written_at_ms: now_ms(),
    };
    let cert_bytes = serde_json::to_vec(&entry).map_err(StoreError::Json)?;
    let cert_sha256 = sha256_hex(&cert_bytes);
    write_document_record_kind(
        &path,
        DOC_KIND_JSON,
        &job_certificate_key(cert_seq),
        &cert_bytes,
    )
    .map_err(StoreError::Validation)?;

    if let Some((human_id, signing_key, pk_hex, registry_key_seq)) = human_signer {
        let sig_seq = existing_sigs.len();
        if sig_seq > MAX_CERTIFICATE_SEQ {
            return Err(StoreError::Validation(format!(
                "Certificate signature sequence limit ({}) exceeded",
                MAX_CERTIFICATE_SEQ
            )));
        }
        let prev_sig_sha = if sig_seq == 0 {
            None
        } else {
            let prev_key = certificate_signature_key(sig_seq - 1);
            let prev_bytes = read_document_record(&path, &prev_key)
                .map_err(StoreError::Validation)?
                .ok_or_else(|| StoreError::NotFound(format!("Missing '{}'", prev_key)))?;
            Some(sha256_hex(&prev_bytes))
        };
        let msg = certificate_signature_message(
            name,
            &agent_id,
            cert_seq,
            &cert_sha256,
            contract_seq,
            human_id,
            &pk_hex,
        );
        let signature_hex = hex::encode(signing_key.sign(&msg).to_bytes());
        let sig_entry = CertificateSignatureEntry {
            schema: JOB_CERTIFICATE_SIGNATURE_SCHEMA.to_string(),
            version: JOB_CERTIFICATE_SIGNATURE_VERSION,
            agent_name: name.to_string(),
            agent_id,
            seq: sig_seq,
            prev_sha256: prev_sig_sha,
            certificate_seq: cert_seq,
            certificate_sha256: cert_sha256,
            contract_seq,
            human_id: human_id.to_string(),
            public_key_hex: pk_hex,
            registry_key_seq,
            signature_hex,
            written_at_ms: now_ms(),
        };
        let sig_bytes = serde_json::to_vec(&sig_entry).map_err(StoreError::Json)?;
        write_document_record_kind(
            &path,
            DOC_KIND_JSON,
            &certificate_signature_key(sig_seq),
            &sig_bytes,
        )
        .map_err(StoreError::Validation)?;
    }

    Ok(entry)
}

pub fn load_job_certificates(root: &Path, name: &str) -> Result<JobCertificatesView, StoreError> {
    let path = agent_file_path(root, name)?;
    let (agent_id, certs, sig_by_cert) = verify_and_load_certificates(root, &path, name)?;
    let registry = load_signer_registry(root)?;

    let certificates = certs
        .into_iter()
        .map(|(entry, bytes)| {
            let certificate_sha256 = sha256_hex(&bytes);
            if entry.author_kind == "self" {
                JobCertificateRecordView {
                    entry,
                    certificate_sha256,
                    signature: None,
                    signature_status: "self_reported".to_string(),
                }
            } else {
                let sig = sig_by_cert.get(&entry.seq).cloned();
                let (signature, signature_status) = match sig {
                    Some(s) => {
                        let st = signature_status_for_entry(&s, &registry);
                        (
                            Some(CertificateSignatureView {
                                entry: s,
                                signature_status: st.clone(),
                            }),
                            st,
                        )
                    }
                    None => (None, "unsigned".to_string()),
                };
                JobCertificateRecordView {
                    entry,
                    certificate_sha256,
                    signature,
                    signature_status,
                }
            }
        })
        .collect();

    Ok(JobCertificatesView {
        agent_name: name.to_string(),
        agent_id,
        certificates,
    })
}
