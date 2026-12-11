//! Independent verifier for named agent (`.s3a`) files.
//!
//! Written from `docs/named-agent-file-v1.md`, not by copying harness
//! code. It shares no code with `s3a-harness` or `s3a-pack-scholar`: it
//! implements FNV-1a itself, reads Tile 18 with `s3a-agent-registry`
//! record types over `s3a-engine` tiles, and reads Tile 23 documents
//! with `s3a-engine` directly. A second implementation must not share
//! the first one's code, so a bug in one cannot hide in the other.
//!
//! `verify_agent_root` checks a harness root in the spec's check order
//! (§22) and reports the first failure as an `ErrorClass`. A report
//! carries derived facts only — entry counts and signature statuses.
//! It never renders a verdict: there are no `pass`, `approved`, or
//! `overall` keys anywhere in the report.
//!
//! The root is expected to hold one agent file (`agents/<Name>.s3a`);
//! if it holds several, the first in sorted order is verified.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, VerifyingKey};
use s3a_agent_registry::{AgentRegistryRecord, AGENT_FLAG_ACTIVE, TILE_TYPE_AGENT_REGISTRY};
use s3a_engine::document::{list_all_documents, read_document_record};
use s3a_engine::{verify_sealed_archive, MmapReader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

// ---------------------------------------------------------------------
// Error classes (spec §3.9)
// ---------------------------------------------------------------------

/// Error classes from the spec (§3.9). One class per failed load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    ChainBroken,
    SeqGap,
    BadSchema,
    WrongAgent,
    BadSignature,
    PinMismatch,
    Tile18Mismatch,
    BadKeyShape,
    BadSeal,
}

impl ErrorClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorClass::ChainBroken => "chain_broken",
            ErrorClass::SeqGap => "seq_gap",
            ErrorClass::BadSchema => "bad_schema",
            ErrorClass::WrongAgent => "wrong_agent",
            ErrorClass::BadSignature => "bad_signature",
            ErrorClass::PinMismatch => "pin_mismatch",
            ErrorClass::Tile18Mismatch => "tile18_mismatch",
            ErrorClass::BadKeyShape => "bad_key_shape",
            ErrorClass::BadSeal => "bad_seal",
        }
    }
}

impl std::fmt::Display for ErrorClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------
// Report types (counts and statuses only; no verdict keys)
// ---------------------------------------------------------------------

/// Charter facts: presence, tool count, job-manual presence.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CharterFacts {
    pub present: bool,
    pub tools: usize,
    pub has_job_manual: bool,
}

/// Amendment signature status counts. Amendments always carry a
/// signature, so there is no `unsigned_human` here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmendmentSignatureCounts {
    pub verified: usize,
    pub key_revoked: usize,
    pub key_not_registered: usize,
}

impl AmendmentSignatureCounts {
    pub fn empty() -> Self {
        Self {
            verified: 0,
            key_revoked: 0,
            key_not_registered: 0,
        }
    }
}

/// Amendment counts by action, plus signature statuses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmendmentFacts {
    pub forget: usize,
    pub correct: usize,
    pub summarize: usize,
    pub signatures: AmendmentSignatureCounts,
}

/// Assessment counts by assessor kind. The self count serializes as
/// `self` (the expects' key); the field is `self_count` because
/// `self` is a Rust keyword.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssessmentFacts {
    #[serde(rename = "self")]
    pub self_count: usize,
    pub human: usize,
}

/// Signature status counts. `unsigned_human` counts human assessments
/// with no signature (informational, not an error).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignatureStatusCounts {
    pub verified: usize,
    pub key_revoked: usize,
    pub key_not_registered: usize,
    pub unsigned_human: usize,
}

impl SignatureStatusCounts {
    pub fn empty() -> Self {
        Self {
            verified: 0,
            key_revoked: 0,
            key_not_registered: 0,
            unsigned_human: 0,
        }
    }
}

/// Limits facts: presence, current seq, current signature status.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LimitsFacts {
    pub present: bool,
    pub current_seq: Option<usize>,
    pub signature_status: Option<String>,
}

/// One contract's facts: job id, signature status, pin currency.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContractFacts {
    pub job_id: String,
    pub signature_status: String,
    pub client_pin_current: bool,
    pub charter_current: bool,
    pub limits_current: bool,
}

/// One certificate's facts: job id, signature status.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateFacts {
    pub job_id: String,
    pub signature_status: String,
}

/// Manifest facts: presence, profile id, current signature status.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestFacts {
    pub present: bool,
    pub profile_id: Option<String>,
    pub signature_status: Option<String>,
}

/// Registry facts: entry count.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryFacts {
    pub entries: usize,
}

/// Client identity facts: presence, current seq.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientFacts {
    pub present: bool,
    pub current_seq: Option<usize>,
}

/// One install receipt's facts: installer signature status and whether
/// the installed file still matches its recorded source hash.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReceiptFacts {
    pub signature_status: String,
    pub installed_file_matches_source: bool,
}

/// Verification report for one harness root. Counts and statuses only;
/// no verdict keys (`pass`, `approved`, `overall`) exist here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Report {
    pub outcome: String,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub sealed: Option<bool>,
    pub charter: CharterFacts,
    pub memory_long: usize,
    pub memory_short: BTreeMap<String, usize>,
    pub amendments: AmendmentFacts,
    pub rubrics: usize,
    pub assessments: AssessmentFacts,
    pub assessment_signatures: SignatureStatusCounts,
    pub limits: LimitsFacts,
    pub contracts: Vec<ContractFacts>,
    pub certificates: Vec<CertificateFacts>,
    pub manifest: ManifestFacts,
    pub registry: RegistryFacts,
    pub client_identity: ClientFacts,
    pub install_receipts: Vec<ReceiptFacts>,
}

// ---------------------------------------------------------------------
// Spec constants (spec appendix)
// ---------------------------------------------------------------------

const CHARTER_SCHEMA: &str = "s3a.agent.charter";
const MEMORY_SCHEMA: &str = "s3a.agent.memory";
const AMENDMENT_SCHEMA: &str = "s3a.agent.memory.amendment";
const RUBRIC_SCHEMA: &str = "s3a.agent.rubric";
const ASSESSMENT_SCHEMA: &str = "s3a.agent.assessment";
const ASSESSMENT_SIGNATURE_SCHEMA: &str = "s3a.agent.assessment.signature";
const HUMAN_KEY_SCHEMA: &str = "s3a.human.key";
const CLIENT_SCHEMA: &str = "s3a.harness.client";
const LIMITS_SCHEMA: &str = "s3a.agent.limits";
const CONTRACT_SCHEMA: &str = "s3a.agent.contract";
const CONTRACT_SIGNATURE_SCHEMA: &str = "s3a.agent.contract.signature";
const CERTIFICATE_SCHEMA: &str = "s3a.agent.certificate";
const CERTIFICATE_SIGNATURE_SCHEMA: &str = "s3a.agent.certificate.signature";
const MANIFEST_SCHEMA: &str = "s3a.agent.manifest";
const RECEIPT_SCHEMA: &str = "s3a.agent.install.receipt";

const CHARTER_KEY: &str = "s3a-harness/agent/charter.v1.json";
const MEMORY_LONG_PREFIX: &str = "s3a-harness/agent/memory/long/";
const MEMORY_SHORT_PREFIX: &str = "s3a-harness/agent/memory/short/";
const AMENDMENT_PREFIX: &str = "s3a-harness/agent/memory-amendment/";
const RUBRIC_PREFIX: &str = "s3a-harness/agent/rubric/";
const ASSESSMENT_PREFIX: &str = "s3a-harness/agent/assessment/";
const ASSESSMENT_SIGNATURE_PREFIX: &str = "s3a-harness/agent/assessment-signature/";
const HUMAN_KEY_PREFIX: &str = "s3a-harness/human/key/";
const CLIENT_PREFIX: &str = "s3a-harness/client/identity/";
const LIMITS_PREFIX: &str = "s3a-harness/agent/limits/";
const CONTRACT_PREFIX: &str = "s3a-harness/agent/contract/";
const CONTRACT_SIGNATURE_PREFIX: &str = "s3a-harness/agent/contract-signature/";
const CERTIFICATE_PREFIX: &str = "s3a-harness/agent/certificate/";
const CERTIFICATE_SIGNATURE_PREFIX: &str = "s3a-harness/agent/certificate-signature/";
const MANIFEST_PREFIX: &str = "s3a-harness/agent/manifest/";
const RECEIPT_PREFIX: &str = "s3a-harness/install/receipt/";

const MAX_AMENDMENT_TEXT_BYTES: usize = 65_536;
const MAX_AMENDMENT_REASON_CHARS: usize = 2_000;
const MAX_SCOPE_CHARS: usize = 4_000;
const MAX_CERT_TEXT_CHARS: usize = 4_000;
const MAX_LIMIT_ENTRIES: usize = 256;
const MAX_IRI_CHARS: usize = 2_048;

/// Tool name to Tile 18 bit (spec §4). The two high bits are denied
/// by every profile; the low eight are the working tools.
const TOOL_BITS: [(&str, u32); 10] = [
    ("read_file", 1 << 0),
    ("openalex_query", 1 << 1),
    ("extract_claims", 1 << 2),
    ("synthesize_evidence", 1 << 3),
    ("crossref_query", 1 << 4),
    ("export_snapshot", 1 << 5),
    ("ta_supervisor_call", 1 << 6),
    ("mutate_graph", 1 << 7),
    ("publish", 1 << 16),
    ("credential_export", 1 << 17),
];

/// Known profile: addon mask and declared capabilities. The default
/// IRIs are a write-time concern (they set the Tile 18 hashes at
/// init); the verifier checks IRIs against Tile 18, not defaults.
struct Profile {
    addon_mask: u32,
    capabilities: &'static [&'static str],
}

fn profile(id: &str) -> Option<Profile> {
    match id {
        "scholar" => Some(Profile {
            addon_mask: 1,
            capabilities: &[
                "literature_corpus",
                "scholar_xapi_profile",
                "srs_snapshot",
                "citation_fingerprint",
            ],
        }),
        "admin_office" | "bookkeeping" | "maintenance" | "reseller" => Some(Profile {
            addon_mask: 0,
            capabilities: &[],
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

/// 64-bit FNV-1a over the input bytes (spec §2). Implemented here so
/// the verifier does not share the harness's hash code.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn format_agent_id(id: u64) -> String {
    format!("0x{id:016X}")
}

/// A seq filename is a six-digit stem plus `.v1.json` (spec §3.2).
fn parse_seq_filename(filename: &str) -> Option<usize> {
    let stem = filename.strip_suffix(".v1.json")?;
    if stem.len() != 6 || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    stem.parse().ok()
}

/// Normalizes a session UUID to hyphenated lowercase (spec §3.2).
fn normalize_session_uuid(value: &str) -> Result<String, ErrorClass> {
    let trimmed = value.trim();
    let parsed = uuid::Uuid::parse_str(trimmed).map_err(|_| ErrorClass::BadSchema)?;
    Ok(parsed.to_string())
}

fn validate_human_id(human_id: &str) -> Result<(), ErrorClass> {
    if human_id.is_empty()
        || human_id.len() > 128
        || human_id.starts_with('.')
        || !human_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-'))
    {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

/// Canonical lowercase hex of a valid Ed25519 verifying key (spec
/// §3.4). Any failure is a key-shape error.
fn normalize_pubkey_hex(value: &str) -> Result<String, ErrorClass> {
    if value.len() != 64
        || !value
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(ErrorClass::BadKeyShape);
    }
    let bytes = hex::decode(value).map_err(|_| ErrorClass::BadKeyShape)?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| ErrorClass::BadKeyShape)?;
    VerifyingKey::from_bytes(&arr).map_err(|_| ErrorClass::BadKeyShape)?;
    Ok(value.to_string())
}

/// A signature is 128 lowercase hex chars encoding 64 bytes.
fn validate_signature_hex(value: &str) -> Result<[u8; 64], ErrorClass> {
    if value.len() != 128
        || !value
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(ErrorClass::BadKeyShape);
    }
    let bytes = hex::decode(value).map_err(|_| ErrorClass::BadKeyShape)?;
    bytes.try_into().map_err(|_| ErrorClass::BadKeyShape)
}

/// Verifies an Ed25519 signature against the entry's own public key.
/// A well-formed signature that does not verify is `bad_signature`.
fn verify_signature(
    public_key_hex: &str,
    signature_hex: &str,
    message: &str,
) -> Result<(), ErrorClass> {
    let pubkey = normalize_pubkey_hex(public_key_hex)?;
    let sig_bytes = validate_signature_hex(signature_hex)?;
    let pubkey_arr: [u8; 32] = hex::decode(&pubkey)
        .map_err(|_| ErrorClass::BadKeyShape)?
        .try_into()
        .map_err(|_| ErrorClass::BadKeyShape)?;
    let key = VerifyingKey::from_bytes(&pubkey_arr).map_err(|_| ErrorClass::BadKeyShape)?;
    let sig = Signature::from_bytes(&sig_bytes);
    key.verify_strict(message.as_bytes(), &sig)
        .map_err(|_| ErrorClass::BadSignature)
}

/// SHA-256 over list items in stored order, each followed by `\n`
/// (spec §3.6).
fn list_sha256(items: &[String]) -> String {
    let mut h = Sha256::new();
    for item in items {
        h.update(item.as_bytes());
        h.update(b"\n");
    }
    hex::encode(h.finalize())
}

/// An optional hash renders as its hex or the literal `"null"`.
fn opt_hash(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| "null".to_string())
}

/// Registry status for one (human_id, public_key_hex, add_seq): the
/// registry lookup the spec §3.5 defines.
fn signature_status(
    keys: &[RegistryKey],
    human_id: &str,
    public_key_hex: &str,
    registry_key_seq: usize,
) -> &'static str {
    match keys.iter().find(|k| {
        k.human_id == human_id
            && k.public_key_hex == public_key_hex
            && k.add_seq == registry_key_seq
    }) {
        Some(k) if k.status == "active" => "verified",
        Some(_) => "key_revoked",
        None => "key_not_registered",
    }
}

// ---------------------------------------------------------------------
// Stored record shapes (serde names are the stored JSON keys)
// ---------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct JobManualMeta {
    key: String,
    bytes: usize,
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct AgentCharter {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    tools: Vec<String>,
    job_manual: Option<JobManualMeta>,
}

#[derive(Debug, Deserialize)]
struct AgentMemoryEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    scope: String,
    session_id: Option<String>,
    seq: usize,
    prev_sha256: Option<String>,
    text: String,
    tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AmendmentTargetRef {
    scope: String,
    session_id: Option<String>,
    seq: usize,
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct MemoryAmendmentEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    action: String,
    targets: Vec<AmendmentTargetRef>,
    text: Option<String>,
    reason: String,
    human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

#[derive(Debug, Deserialize)]
struct RubricCriterion {
    id: String,
    min: i64,
    max: i64,
}

#[derive(Debug, Deserialize)]
struct AgentRubricEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    criteria: Vec<RubricCriterion>,
}

#[derive(Debug, Deserialize)]
struct AssessmentScore {
    criterion: String,
    score: i64,
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AgentAssessmentEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    session_id: String,
    rubric_seq: usize,
    rubric_sha256: String,
    assessor_kind: String,
    assessor_id: String,
    scores: Vec<AssessmentScore>,
    summary: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AssessmentSignatureEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    assessment_seq: usize,
    assessment_sha256: String,
    human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

#[derive(Debug, Deserialize)]
struct HumanKeyEntry {
    schema: String,
    version: u32,
    seq: usize,
    prev_sha256: Option<String>,
    action: String,
    human_id: String,
    public_key_hex: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ClientIdentityEntry {
    schema: String,
    version: u32,
    seq: usize,
    prev_sha256: Option<String>,
    client_name: String,
    project_number: Option<String>,
    project_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AgentLimitsEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    read_paths: Vec<String>,
    write_paths: Vec<String>,
    egress_hosts: Vec<String>,
    human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

#[derive(Debug, Deserialize)]
struct ContractClientPin {
    identity_seq: usize,
    identity_sha256: String,
}

#[derive(Debug, Deserialize)]
struct JobContractDataBounds {
    read_paths: Vec<String>,
    write_paths: Vec<String>,
    egress_hosts: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct JobContractEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    job_id: String,
    client: ContractClientPin,
    principal_human_id: String,
    scope: String,
    tools: Vec<String>,
    data_bounds: JobContractDataBounds,
    starts_at_ms: u64,
    ends_at_ms: u64,
    charter_sha256: String,
    limits_seq: usize,
    limits_sha256: String,
}

#[derive(Debug, Deserialize)]
struct ContractSignatureEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    contract_seq: usize,
    contract_sha256: String,
    job_id: String,
    human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

#[derive(Debug, Deserialize)]
struct CertificateEvidenceEntry {
    path: String,
}

#[derive(Debug, Deserialize)]
struct CertificateWorkItemEntry {
    description: String,
    tools_used: Vec<String>,
    evidence: Vec<CertificateEvidenceEntry>,
}

#[derive(Debug, Deserialize)]
struct JobCertificateEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    contract_seq: usize,
    contract_sha256: String,
    job_id: String,
    author_kind: String,
    author_id: String,
    work_items: Vec<CertificateWorkItemEntry>,
    open_items: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CertificateSignatureEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    certificate_seq: usize,
    certificate_sha256: String,
    contract_seq: usize,
    human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

#[derive(Debug, Deserialize)]
struct AgentManifestEntry {
    schema: String,
    version: u32,
    agent_name: String,
    agent_id: String,
    seq: usize,
    prev_sha256: Option<String>,
    profile_id: String,
    xapi_profile_iri: Option<String>,
    owl_ontology_iri: Option<String>,
    declared_capabilities: Vec<String>,
    records_financial_data: bool,
    charter_sha256: Option<String>,
    publisher_human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

#[derive(Debug, Deserialize)]
struct InstallReceiptEntry {
    schema: String,
    version: u32,
    seq: usize,
    prev_sha256: Option<String>,
    agent_name: String,
    agent_id: String,
    source_file_sha256: String,
    installed_path: String,
    manifest_seq: usize,
    manifest_sha256: String,
    profile_id: String,
    publisher_human_id: String,
    publisher_public_key_hex: String,
    publisher_key_status_in_this_root: String,
    client_identity_seq: Option<usize>,
    client_identity_sha256: Option<String>,
    installed_by_human_id: String,
    public_key_hex: String,
    registry_key_seq: usize,
    signature_hex: String,
}

/// One registry key's status (spec §11).
#[derive(Debug, Clone)]
struct RegistryKey {
    human_id: String,
    public_key_hex: String,
    add_seq: usize,
    status: String,
}

/// The client identity view: current entry, its seq, and its SHA-256.
type ClientView = (Option<ClientIdentityEntry>, Option<usize>, Option<String>);

/// The contract pin inputs: charter, limits, and client pins a
/// contract is checked against (flags, not errors).
struct ContractPins<'a> {
    charter_sha256: &'a Option<String>,
    limits_seq: Option<usize>,
    limits_sha256: &'a Option<String>,
    client_seq: Option<usize>,
    client_sha256: &'a Option<String>,
}

/// A verified contract map: seq -> (entry, SHA-256 of its raw bytes).
type ContractMap = BTreeMap<usize, (JobContractEntry, String)>;

// ---------------------------------------------------------------------
// Document store and Tile 18 reads (via s3a-engine only)
// ---------------------------------------------------------------------

/// Reads every Tile 23 document in a file into a key -> raw-bytes map.
/// A missing file reads as empty (the registry, client identity, and
/// install receipts are optional); an unreadable present file fails
/// closed.
fn load_documents(path: &Path) -> Result<BTreeMap<String, Vec<u8>>, ErrorClass> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let metas = list_all_documents(path).map_err(|_| ErrorClass::BadSchema)?;
    let mut docs = BTreeMap::new();
    for meta in metas {
        let bytes = read_document_record(path, &meta.key)
            .map_err(|_| ErrorClass::BadSchema)?
            .ok_or(ErrorClass::BadSchema)?;
        docs.insert(meta.key, bytes);
    }
    Ok(docs)
}

/// Tile 18 record for one agent file, plus the file's addon mask.
/// Only active records count (the harness's registry query filters
/// the same way, including the inverted-field check in `is_active`).
struct Tile18 {
    record: AgentRegistryRecord,
    addon_mask: u32,
}

fn load_tile18(path: &Path) -> Result<Tile18, ErrorClass> {
    let reader = MmapReader::open(path).map_err(|_| ErrorClass::BadSchema)?;
    let addon_mask = reader.addon_mask();
    let count = reader.tile_count() as usize;
    let mut found: Option<AgentRegistryRecord> = None;
    for idx in 0..count {
        let Some((header, payload)) = reader.get_tile(idx) else {
            continue;
        };
        if header.tile_type != TILE_TYPE_AGENT_REGISTRY {
            continue;
        }
        if payload.len() % std::mem::size_of::<AgentRegistryRecord>() != 0 {
            return Err(ErrorClass::Tile18Mismatch);
        }
        let records: &[AgentRegistryRecord] = bytemuck::cast_slice(payload);
        for rec in records {
            if rec.is_active() {
                found = Some(*rec);
                break;
            }
        }
        if found.is_some() {
            break;
        }
    }
    let record = found.ok_or(ErrorClass::Tile18Mismatch)?;
    Ok(Tile18 { record, addon_mask })
}

// ---------------------------------------------------------------------
// Stream collection helpers
// ---------------------------------------------------------------------

/// Collects the keys under one prefix as (seq, key) pairs in seq
/// order. A malformed seq filename or a gap is `seq_gap`.
fn collect_stream_keys(
    docs: &BTreeMap<String, Vec<u8>>,
    prefix: &str,
) -> Result<Vec<(usize, String)>, ErrorClass> {
    let mut pairs: Vec<(usize, String)> = Vec::new();
    for key in docs.keys() {
        let Some(rest) = key.strip_prefix(prefix) else {
            continue;
        };
        let seq = parse_seq_filename(rest).ok_or(ErrorClass::SeqGap)?;
        pairs.push((seq, key.clone()));
    }
    pairs.sort_by_key(|(seq, _)| *seq);
    for (expected, (seq, _)) in pairs.iter().enumerate() {
        if *seq != expected {
            return Err(ErrorClass::SeqGap);
        }
    }
    Ok(pairs)
}

/// Checks one entry's `prev_sha256` against the previous record's raw
/// stored bytes. `None` is required at seq 0.
fn check_prev(prev: &Option<String>, prev_bytes: &Option<Vec<u8>>) -> Result<(), ErrorClass> {
    match (prev, prev_bytes) {
        (None, None) => Ok(()),
        (Some(hex), Some(bytes)) => {
            if sha256_hex(bytes) == *hex {
                Ok(())
            } else {
                Err(ErrorClass::ChainBroken)
            }
        }
        _ => Err(ErrorClass::ChainBroken),
    }
}

/// Checks the common record head: schema, version, agent binding.
/// The caller passes the entry's schema/version/agent fields.
fn check_head(
    schema: &str,
    want_schema: &str,
    version: u32,
    agent_name: &str,
    want_name: &str,
    agent_id: &str,
    want_id: &str,
) -> Result<(), ErrorClass> {
    if schema != want_schema || version != 1 {
        return Err(ErrorClass::BadSchema);
    }
    if agent_name != want_name || agent_id != want_id {
        return Err(ErrorClass::WrongAgent);
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Path and host validation (spec §13)
// ---------------------------------------------------------------------

/// A declared path is root-relative, 1–512 chars, with no leading
/// `/`, no `\`, `:`, NUL, or control chars, and no empty, `.`, or
/// `..` components.
fn validate_declared_path(path: &str) -> Result<(), ErrorClass> {
    if path.is_empty() || path.len() > 512 || path.starts_with('/') {
        return Err(ErrorClass::BadSchema);
    }
    if path
        .chars()
        .any(|c| c == '\\' || c == ':' || c == '\0' || c.is_control())
    {
        return Err(ErrorClass::BadSchema);
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(ErrorClass::BadSchema);
        }
    }
    Ok(())
}

fn validate_path_list(paths: &[String]) -> Result<(), ErrorClass> {
    if paths.len() > MAX_LIMIT_ENTRIES {
        return Err(ErrorClass::BadSchema);
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for path in paths {
        validate_declared_path(path)?;
        if !seen.insert(path.as_str()) {
            return Err(ErrorClass::BadSchema);
        }
    }
    Ok(())
}

fn is_valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return false;
        }
    }
    true
}

/// An egress host is a lowercase hostname, or `*.` plus a hostname.
/// No scheme, port, path, `@`, `?`, `#`, whitespace, control, or
/// bare `*`; IP-literal wildcards are refused.
fn validate_host(host: &str) -> Result<(), ErrorClass> {
    if host.is_empty()
        || host != host.to_lowercase()
        || host.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '/' | ':' | '@' | '?' | '#' | '*')
                    && !(host.starts_with("*.") && c == '*')
        })
    {
        return Err(ErrorClass::BadSchema);
    }
    if let Some(body) = host.strip_prefix("*.") {
        if !is_valid_hostname(body) || body.parse::<std::net::IpAddr>().is_ok() {
            return Err(ErrorClass::BadSchema);
        }
        return Ok(());
    }
    if host.contains('*') || !is_valid_hostname(host) {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

fn validate_host_list(hosts: &[String]) -> Result<(), ErrorClass> {
    if hosts.len() > MAX_LIMIT_ENTRIES {
        return Err(ErrorClass::BadSchema);
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for host in hosts {
        validate_host(host)?;
        if !seen.insert(host.as_str()) {
            return Err(ErrorClass::BadSchema);
        }
    }
    Ok(())
}

/// A certificate evidence path is relative and never under `agents/`,
/// `humans/`, or `client/`.
fn validate_evidence_path(path: &str) -> Result<(), ErrorClass> {
    validate_declared_path(path)?;
    if path.starts_with("agents/")
        || path.starts_with("humans/")
        || path.starts_with("client/")
        || path == "agents"
        || path == "humans"
        || path == "client"
    {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

/// Certificate text fields: ≤4000 chars, trimmed, no NUL.
fn validate_cert_text(value: &str) -> Result<(), ErrorClass> {
    if value.chars().count() > MAX_CERT_TEXT_CHARS || value.trim() != value || value.contains('\0')
    {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

/// An absolute IRI: 1–2048 chars, no whitespace or control chars,
/// with a scheme.
fn validate_iri(iri: &str) -> Result<(), ErrorClass> {
    if iri.is_empty()
        || iri.len() > MAX_IRI_CHARS
        || iri.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(ErrorClass::BadSchema);
    }
    let Some((scheme, _)) = iri.split_once(':') else {
        return Err(ErrorClass::BadSchema);
    };
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        || !scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
    {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Registry and client identity (loaded early for statuses and pins;
// their own errors are reported at their §22 step)
// ---------------------------------------------------------------------

/// Verifies the human key registry stream and derives the key
/// statuses. A missing file is an empty view.
fn verify_registry(
    docs: &BTreeMap<String, Vec<u8>>,
) -> Result<(usize, Vec<RegistryKey>), ErrorClass> {
    let pairs = collect_stream_keys(docs, HUMAN_KEY_PREFIX)?;
    let mut entries: Vec<HumanKeyEntry> = Vec::with_capacity(pairs.len());
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: HumanKeyEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        if entry.schema != HUMAN_KEY_SCHEMA || entry.version != 1 {
            return Err(ErrorClass::BadSchema);
        }
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        validate_human_id(&entry.human_id)?;
        normalize_pubkey_hex(&entry.public_key_hex)?;
        entries.push(entry);
        prev_bytes = Some(bytes.clone());
    }
    // State machine: add fails if the key was revoked before, if the
    // pubkey is already owned, or if the human already has an active
    // key; revoke fails unless that exact key is currently active.
    let mut keys: Vec<RegistryKey> = Vec::new();
    for entry in &entries {
        match entry.action.as_str() {
            "add" => {
                if keys.iter().any(|k: &RegistryKey| {
                    k.public_key_hex == entry.public_key_hex && k.status == "revoked"
                }) || keys
                    .iter()
                    .any(|k: &RegistryKey| k.public_key_hex == entry.public_key_hex)
                    || keys
                        .iter()
                        .any(|k: &RegistryKey| k.human_id == entry.human_id && k.status == "active")
                {
                    return Err(ErrorClass::BadSchema);
                }
                keys.push(RegistryKey {
                    human_id: entry.human_id.clone(),
                    public_key_hex: entry.public_key_hex.clone(),
                    add_seq: entry.seq,
                    status: "active".to_string(),
                });
            }
            "revoke" => {
                let Some(k) = keys.iter_mut().find(|k: &&mut RegistryKey| {
                    k.human_id == entry.human_id
                        && k.public_key_hex == entry.public_key_hex
                        && k.status == "active"
                }) else {
                    return Err(ErrorClass::BadSchema);
                };
                k.status = "revoked".to_string();
            }
            _ => return Err(ErrorClass::BadSchema),
        }
    }
    Ok((entries.len(), keys))
}

/// Verifies the client identity stream. A missing file is an empty
/// view (current None).
fn verify_client_identity(docs: &BTreeMap<String, Vec<u8>>) -> Result<ClientView, ErrorClass> {
    let pairs = collect_stream_keys(docs, CLIENT_PREFIX)?;
    let mut current: Option<ClientIdentityEntry> = None;
    let mut current_seq: Option<usize> = None;
    let mut current_sha256: Option<String> = None;
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: ClientIdentityEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        if entry.schema != CLIENT_SCHEMA || entry.version != 1 {
            return Err(ErrorClass::BadSchema);
        }
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        validate_client_text(&entry)?;
        current_sha256 = Some(sha256_hex(bytes));
        current_seq = Some(entry.seq);
        current = Some(entry);
        prev_bytes = Some(bytes.clone());
    }
    Ok((current, current_seq, current_sha256))
}

fn validate_client_text(entry: &ClientIdentityEntry) -> Result<(), ErrorClass> {
    if entry.client_name.is_empty()
        || entry.client_name.chars().count() > 200
        || entry.client_name.trim() != entry.client_name
        || entry.client_name.chars().any(|c| c.is_control())
    {
        return Err(ErrorClass::BadSchema);
    }
    if let Some(number) = &entry.project_number {
        if number.is_empty()
            || number.len() > 64
            || number.starts_with('.')
            || number.starts_with('/')
            || !number
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        {
            return Err(ErrorClass::BadSchema);
        }
    }
    if let Some(name) = &entry.project_name {
        if name.is_empty()
            || name.chars().count() > 200
            || name.trim() != name
            || name.chars().any(|c| c.is_control())
        {
            return Err(ErrorClass::BadSchema);
        }
    }
    if entry.project_number.is_none() && entry.project_name.is_none() {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Charter (spec §5, fixed loader: schema, agent binding, Tile 18
// tool masks, and manual integrity are all load-checked)
// ---------------------------------------------------------------------

fn verify_charter(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    tile18: &AgentRegistryRecord,
) -> Result<(CharterFacts, Option<String>), ErrorClass> {
    let Some(bytes) = docs.get(CHARTER_KEY) else {
        return Ok((
            CharterFacts {
                present: false,
                tools: 0,
                has_job_manual: false,
            },
            None,
        ));
    };
    let charter: AgentCharter = serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
    check_head(
        &charter.schema,
        CHARTER_SCHEMA,
        charter.version,
        &charter.agent_name,
        name,
        &charter.agent_id,
        agent_id,
    )?;
    for tool in &charter.tools {
        let Some((_, bit)) = TOOL_BITS.iter().find(|(n, _)| n == tool) else {
            return Err(ErrorClass::BadSchema);
        };
        if tile18.allowed_tool_mask & bit == 0 || tile18.denied_tool_mask & bit != 0 {
            return Err(ErrorClass::Tile18Mismatch);
        }
    }
    let has_job_manual = match &charter.job_manual {
        Some(meta) => {
            let manual = docs.get(&meta.key).ok_or(ErrorClass::PinMismatch)?;
            if manual.len() != meta.bytes
                || sha256_hex(manual) != meta.sha256
                || std::str::from_utf8(manual).is_err()
            {
                return Err(ErrorClass::PinMismatch);
            }
            true
        }
        None => false,
    };
    Ok((
        CharterFacts {
            present: true,
            tools: charter.tools.len(),
            has_job_manual,
        },
        Some(sha256_hex(bytes)),
    ))
}

// ---------------------------------------------------------------------
// Memory, short-term sessions, amendments (spec §6, §7, §21)
// ---------------------------------------------------------------------

/// (scope wire, session_id, seq) -> SHA-256 of the entry's raw bytes.
/// Amendments pin their targets through this map.
type MemoryTargets = BTreeMap<(String, Option<String>, usize), String>;

fn verify_memory(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    registry_keys: &[RegistryKey],
) -> Result<
    (
        usize,
        BTreeMap<String, usize>,
        AmendmentFacts,
        MemoryTargets,
    ),
    ErrorClass,
> {
    let mut targets: MemoryTargets = BTreeMap::new();
    // Long-term stream.
    let long_pairs = collect_stream_keys(docs, MEMORY_LONG_PREFIX)?;
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in long_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: AgentMemoryEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            MEMORY_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.scope != "long_term" || entry.session_id.is_some() {
            return Err(ErrorClass::BadSchema);
        }
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        validate_memory_text(&entry)?;
        targets.insert(
            ("long_term".to_string(), None, entry.seq),
            sha256_hex(bytes),
        );
        prev_bytes = Some(bytes.clone());
    }
    let long_count = long_pairs.len();
    // Short-term sessions, in sorted session order.
    let mut sessions: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for key in docs.keys() {
        let Some(rest) = key.strip_prefix(MEMORY_SHORT_PREFIX) else {
            continue;
        };
        let Some((session, filename)) = rest.split_once('/') else {
            return Err(ErrorClass::SeqGap);
        };
        if normalize_session_uuid(session).map_err(|_| ErrorClass::SeqGap)? != session {
            return Err(ErrorClass::SeqGap);
        }
        let seq = parse_seq_filename(filename).ok_or(ErrorClass::SeqGap)?;
        sessions
            .entry(session.to_string())
            .or_default()
            .push((seq, key.clone()));
    }
    let mut short_map: BTreeMap<String, usize> = BTreeMap::new();
    for (session, mut pairs) in sessions {
        pairs.sort_by_key(|(seq, _)| *seq);
        for (expected, (seq, _)) in pairs.iter().enumerate() {
            if *seq != expected {
                return Err(ErrorClass::SeqGap);
            }
        }
        let mut prev_bytes: Option<Vec<u8>> = None;
        for (expected_seq, (_, key)) in pairs.iter().enumerate() {
            let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
            let entry: AgentMemoryEntry =
                serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
            check_head(
                &entry.schema,
                MEMORY_SCHEMA,
                entry.version,
                &entry.agent_name,
                name,
                &entry.agent_id,
                agent_id,
            )?;
            if entry.scope != "short_term" {
                return Err(ErrorClass::BadSchema);
            }
            if entry.seq != expected_seq {
                return Err(ErrorClass::SeqGap);
            }
            let Some(session_id) = &entry.session_id else {
                return Err(ErrorClass::BadSchema);
            };
            if normalize_session_uuid(session_id)? != session {
                return Err(ErrorClass::WrongAgent);
            }
            check_prev(&entry.prev_sha256, &prev_bytes)?;
            validate_memory_text(&entry)?;
            targets.insert(
                ("short_term".to_string(), Some(session.clone()), entry.seq),
                sha256_hex(bytes),
            );
            prev_bytes = Some(bytes.clone());
        }
        short_map.insert(session, pairs.len());
    }
    // Amendments.
    let amendment_pairs = collect_stream_keys(docs, AMENDMENT_PREFIX)?;
    let mut facts = AmendmentFacts {
        forget: 0,
        correct: 0,
        summarize: 0,
        signatures: AmendmentSignatureCounts::empty(),
    };
    let mut closed: BTreeSet<(String, Option<String>, usize)> = BTreeSet::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in amendment_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: MemoryAmendmentEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            AMENDMENT_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        if !matches!(entry.action.as_str(), "forget" | "correct" | "summarize") {
            return Err(ErrorClass::BadSchema);
        }
        if entry.targets.is_empty() {
            return Err(ErrorClass::BadSchema);
        }
        let mut seen: BTreeSet<(String, Option<String>, usize)> = BTreeSet::new();
        for target in &entry.targets {
            let id = (target.scope.clone(), target.session_id.clone(), target.seq);
            if !seen.insert(id.clone()) {
                return Err(ErrorClass::BadSchema);
            }
            if closed.contains(&id) {
                return Err(ErrorClass::BadSchema);
            }
            let Some(actual) = targets.get(&id) else {
                return Err(ErrorClass::PinMismatch);
            };
            if *actual != target.sha256 {
                return Err(ErrorClass::PinMismatch);
            }
        }
        match entry.action.as_str() {
            "forget" => {
                if entry.text.is_some() {
                    return Err(ErrorClass::BadSchema);
                }
            }
            "correct" => {
                if entry.targets.len() != 1 || entry.text.is_none() {
                    return Err(ErrorClass::BadSchema);
                }
            }
            "summarize" => {
                if entry.targets.len() < 2 || entry.text.is_none() {
                    return Err(ErrorClass::BadSchema);
                }
                let first = &entry.targets[0];
                if entry
                    .targets
                    .iter()
                    .any(|t| t.scope != first.scope || t.session_id != first.session_id)
                {
                    return Err(ErrorClass::BadSchema);
                }
            }
            _ => unreachable!(),
        }
        if let Some(text) = &entry.text {
            if text.len() > MAX_AMENDMENT_TEXT_BYTES {
                return Err(ErrorClass::BadSchema);
            }
        }
        if entry.reason.is_empty()
            || entry.reason.chars().count() > MAX_AMENDMENT_REASON_CHARS
            || entry.reason.trim() != entry.reason
        {
            return Err(ErrorClass::BadSchema);
        }
        validate_human_id(&entry.human_id)?;
        // Signature over the amendment message.
        let targets_hash = {
            let mut h = Sha256::new();
            for target in &entry.targets {
                let line = format!(
                    "{}|{}|{}|{}\n",
                    target.scope,
                    target.session_id.clone().unwrap_or_default(),
                    target.seq,
                    target.sha256
                );
                h.update(line.as_bytes());
            }
            hex::encode(h.finalize())
        };
        let text_hash = entry.text.as_ref().map(|t| sha256_hex(t.as_bytes()));
        let message = format!(
            "s3a.agent.memory.amendment.v1\nagent_name={}\nagent_id={}\nseq={}\nprev_sha256={}\naction={}\ntargets_sha256={}\ntext_sha256={}\nreason_sha256={}\nhuman_id={}\npublic_key_hex={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.seq,
            opt_hash(&entry.prev_sha256),
            entry.action,
            targets_hash,
            text_hash.as_deref().unwrap_or("null"),
            sha256_hex(entry.reason.as_bytes()),
            entry.human_id,
            entry.public_key_hex,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        match signature_status(
            registry_keys,
            &entry.human_id,
            &entry.public_key_hex,
            entry.registry_key_seq,
        ) {
            "verified" => facts.signatures.verified += 1,
            "key_revoked" => facts.signatures.key_revoked += 1,
            _ => facts.signatures.key_not_registered += 1,
        }
        match entry.action.as_str() {
            "forget" => {
                facts.forget += 1;
                for target in &entry.targets {
                    closed.insert((target.scope.clone(), target.session_id.clone(), target.seq));
                }
            }
            "correct" => facts.correct += 1,
            "summarize" => {
                facts.summarize += 1;
                for target in &entry.targets {
                    closed.insert((target.scope.clone(), target.session_id.clone(), target.seq));
                }
            }
            _ => unreachable!(),
        }
        prev_bytes = Some(bytes.clone());
    }
    Ok((long_count, short_map, facts, targets))
}

fn validate_memory_text(entry: &AgentMemoryEntry) -> Result<(), ErrorClass> {
    if entry.text.is_empty() || entry.tags.is_empty() {
        return Err(ErrorClass::BadSchema);
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for tag in &entry.tags {
        if tag.is_empty() || !seen.insert(tag.as_str()) {
            return Err(ErrorClass::BadSchema);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Rubrics, assessments, assessment signatures (spec §8, §9, §10)
// ---------------------------------------------------------------------

fn verify_assessments(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    registry_keys: &[RegistryKey],
) -> Result<(usize, AssessmentFacts, SignatureStatusCounts), ErrorClass> {
    // Rubrics.
    let rubric_pairs = collect_stream_keys(docs, RUBRIC_PREFIX)?;
    let mut rubrics: BTreeMap<usize, (AgentRubricEntry, String)> = BTreeMap::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in rubric_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: AgentRubricEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            RUBRIC_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        let sha = sha256_hex(bytes);
        rubrics.insert(entry.seq, (entry, sha));
        prev_bytes = Some(bytes.clone());
    }
    let rubric_count = rubric_pairs.len();
    // Assessments.
    let assessment_pairs = collect_stream_keys(docs, ASSESSMENT_PREFIX)?;
    let mut assessments: BTreeMap<usize, (AgentAssessmentEntry, String)> = BTreeMap::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in assessment_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: AgentAssessmentEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            ASSESSMENT_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        normalize_session_uuid(&entry.session_id)?;
        let Some((rubric, rubric_sha)) = rubrics.get(&entry.rubric_seq) else {
            return Err(ErrorClass::BadSchema);
        };
        if entry.rubric_sha256 != *rubric_sha {
            return Err(ErrorClass::PinMismatch);
        }
        match entry.assessor_kind.as_str() {
            "self" => {
                if entry.assessor_id != name {
                    return Err(ErrorClass::BadSchema);
                }
            }
            "human" => {
                if entry.assessor_id.is_empty()
                    || entry.assessor_id.len() > 128
                    || entry.assessor_id.eq_ignore_ascii_case(name)
                    || entry.assessor_id.eq_ignore_ascii_case(agent_id)
                {
                    return Err(ErrorClass::BadSchema);
                }
            }
            _ => return Err(ErrorClass::BadSchema),
        }
        if entry.scores.len() != rubric.criteria.len() {
            return Err(ErrorClass::BadSchema);
        }
        for (score, criterion) in entry.scores.iter().zip(rubric.criteria.iter()) {
            if score.criterion != criterion.id
                || score.score < criterion.min
                || score.score > criterion.max
            {
                return Err(ErrorClass::BadSchema);
            }
            if let Some(note) = &score.note {
                if note.is_empty() {
                    return Err(ErrorClass::BadSchema);
                }
            }
        }
        if let Some(summary) = &entry.summary {
            if summary.is_empty() {
                return Err(ErrorClass::BadSchema);
            }
        }
        let sha = sha256_hex(bytes);
        assessments.insert(entry.seq, (entry, sha));
        prev_bytes = Some(bytes.clone());
    }
    let mut facts = AssessmentFacts {
        self_count: 0,
        human: 0,
    };
    for (entry, _) in assessments.values() {
        match entry.assessor_kind.as_str() {
            "self" => facts.self_count += 1,
            _ => facts.human += 1,
        }
    }
    // Assessment signatures.
    let signature_pairs = collect_stream_keys(docs, ASSESSMENT_SIGNATURE_PREFIX)?;
    let mut sig_counts = SignatureStatusCounts::empty();
    let mut signed: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in signature_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: AssessmentSignatureEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            ASSESSMENT_SIGNATURE_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        let Some((assessment, assessment_sha)) = assessments.get(&entry.assessment_seq) else {
            return Err(ErrorClass::BadSchema);
        };
        if assessment.assessor_kind != "human" || assessment.assessor_id != entry.human_id {
            return Err(ErrorClass::BadSchema);
        }
        if entry.assessment_sha256 != *assessment_sha {
            return Err(ErrorClass::PinMismatch);
        }
        if !signed.insert((entry.assessment_seq, entry.human_id.clone())) {
            return Err(ErrorClass::BadSchema);
        }
        validate_human_id(&entry.human_id)?;
        let message = format!(
            "s3a.agent.assessment.signature.v1\nagent_name={}\nagent_id={}\nassessment_seq={}\nassessment_sha256={}\nhuman_id={}\npublic_key_hex={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.assessment_seq,
            entry.assessment_sha256,
            entry.human_id,
            entry.public_key_hex,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        match signature_status(
            registry_keys,
            &entry.human_id,
            &entry.public_key_hex,
            entry.registry_key_seq,
        ) {
            "verified" => sig_counts.verified += 1,
            "key_revoked" => sig_counts.key_revoked += 1,
            _ => sig_counts.key_not_registered += 1,
        }
        prev_bytes = Some(bytes.clone());
    }
    for (entry, _) in assessments.values() {
        if entry.assessor_kind == "human" && !signed.iter().any(|(seq, _)| *seq == entry.seq) {
            sig_counts.unsigned_human += 1;
        }
    }
    Ok((rubric_count, facts, sig_counts))
}

// ---------------------------------------------------------------------
// Limits (spec §13)
// ---------------------------------------------------------------------

fn verify_limits(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    registry_keys: &[RegistryKey],
) -> Result<(LimitsFacts, Option<usize>, Option<String>), ErrorClass> {
    let pairs = collect_stream_keys(docs, LIMITS_PREFIX)?;
    let mut current_seq: Option<usize> = None;
    let mut current_sha256: Option<String> = None;
    let mut current_status: Option<String> = None;
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: AgentLimitsEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            LIMITS_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        validate_path_list(&entry.read_paths)?;
        validate_path_list(&entry.write_paths)?;
        validate_host_list(&entry.egress_hosts)?;
        validate_human_id(&entry.human_id)?;
        let message = format!(
            "s3a.agent.limits.v1\nagent_name={}\nagent_id={}\nseq={}\nprev_sha256={}\nread_paths_sha256={}\nwrite_paths_sha256={}\negress_hosts_sha256={}\nhuman_id={}\npublic_key_hex={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.seq,
            opt_hash(&entry.prev_sha256),
            list_sha256(&entry.read_paths),
            list_sha256(&entry.write_paths),
            list_sha256(&entry.egress_hosts),
            entry.human_id,
            entry.public_key_hex,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        current_seq = Some(entry.seq);
        current_sha256 = Some(sha256_hex(bytes));
        current_status = Some(
            signature_status(
                registry_keys,
                &entry.human_id,
                &entry.public_key_hex,
                entry.registry_key_seq,
            )
            .to_string(),
        );
        prev_bytes = Some(bytes.clone());
    }
    Ok((
        LimitsFacts {
            present: !pairs.is_empty(),
            current_seq,
            signature_status: current_status,
        },
        current_seq,
        current_sha256,
    ))
}

// ---------------------------------------------------------------------
// Contracts and contract signatures (spec §14, §15)
// ---------------------------------------------------------------------

fn validate_job_id(job_id: &str) -> Result<(), ErrorClass> {
    if job_id.is_empty()
        || job_id.len() > 64
        || job_id.starts_with('.')
        || !job_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(ErrorClass::BadSchema);
    }
    Ok(())
}

fn verify_contracts(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    registry_keys: &[RegistryKey],
    pins: &ContractPins<'_>,
) -> Result<(Vec<ContractFacts>, ContractMap), ErrorClass> {
    let pairs = collect_stream_keys(docs, CONTRACT_PREFIX)?;
    let mut contracts: BTreeMap<usize, (JobContractEntry, String)> = BTreeMap::new();
    let mut job_ids: BTreeSet<String> = BTreeSet::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: JobContractEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            CONTRACT_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        validate_job_id(&entry.job_id)?;
        if !job_ids.insert(entry.job_id.clone()) {
            return Err(ErrorClass::BadSchema);
        }
        validate_human_id(&entry.principal_human_id)?;
        if entry.scope.is_empty() || entry.scope.chars().count() > MAX_SCOPE_CHARS {
            return Err(ErrorClass::BadSchema);
        }
        validate_path_list(&entry.data_bounds.read_paths)?;
        validate_path_list(&entry.data_bounds.write_paths)?;
        validate_host_list(&entry.data_bounds.egress_hosts)?;
        if entry.starts_at_ms == 0
            || entry.ends_at_ms == 0
            || entry.starts_at_ms >= entry.ends_at_ms
        {
            return Err(ErrorClass::BadSchema);
        }
        let mut seen_tools: BTreeSet<&str> = BTreeSet::new();
        for tool in &entry.tools {
            if !seen_tools.insert(tool.as_str()) {
                return Err(ErrorClass::BadSchema);
            }
        }
        let sha = sha256_hex(bytes);
        contracts.insert(entry.seq, (entry, sha));
        prev_bytes = Some(bytes.clone());
    }
    // Contract signatures (their own chain).
    let sig_pairs = collect_stream_keys(docs, CONTRACT_SIGNATURE_PREFIX)?;
    let mut signatures: BTreeMap<usize, (ContractSignatureEntry, String)> = BTreeMap::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in sig_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: ContractSignatureEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            CONTRACT_SIGNATURE_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        if entry.contract_seq != entry.seq {
            return Err(ErrorClass::PinMismatch);
        }
        let Some((contract, contract_sha)) = contracts.get(&entry.contract_seq) else {
            return Err(ErrorClass::PinMismatch);
        };
        if entry.contract_sha256 != *contract_sha || entry.job_id != contract.job_id {
            return Err(ErrorClass::PinMismatch);
        }
        if signatures.contains_key(&entry.contract_seq) {
            return Err(ErrorClass::BadSchema);
        }
        validate_human_id(&entry.human_id)?;
        let message = format!(
            "s3a.agent.contract.signature.v1\nagent_name={}\nagent_id={}\ncontract_seq={}\ncontract_sha256={}\njob_id={}\nhuman_id={}\npublic_key_hex={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.contract_seq,
            entry.contract_sha256,
            entry.job_id,
            entry.human_id,
            entry.public_key_hex,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        signatures.insert(entry.contract_seq, (entry, sha256_hex(bytes)));
        prev_bytes = Some(bytes.clone());
    }
    let mut facts: Vec<ContractFacts> = Vec::new();
    for (seq, (entry, _)) in &contracts {
        let status = match signatures.get(seq) {
            Some((sig, _)) => signature_status(
                registry_keys,
                &sig.human_id,
                &sig.public_key_hex,
                sig.registry_key_seq,
            )
            .to_string(),
            None => "unsigned".to_string(),
        };
        let client_pin_current = match (pins.client_seq, pins.client_sha256) {
            (Some(seq), Some(sha)) => {
                entry.client.identity_seq == seq && entry.client.identity_sha256 == *sha
            }
            _ => false,
        };
        let charter_current = match pins.charter_sha256 {
            Some(sha) => entry.charter_sha256 == *sha,
            None => false,
        };
        let limits_current = match (pins.limits_seq, pins.limits_sha256) {
            (Some(seq), Some(sha)) => entry.limits_seq == seq && entry.limits_sha256 == *sha,
            _ => false,
        };
        facts.push(ContractFacts {
            job_id: entry.job_id.clone(),
            signature_status: status,
            client_pin_current,
            charter_current,
            limits_current,
        });
    }
    Ok((facts, contracts))
}

// ---------------------------------------------------------------------
// Certificates and certificate signatures (spec §16, §17)
// ---------------------------------------------------------------------

fn verify_certificates(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    registry_keys: &[RegistryKey],
    contracts: &BTreeMap<usize, (JobContractEntry, String)>,
) -> Result<Vec<CertificateFacts>, ErrorClass> {
    let pairs = collect_stream_keys(docs, CERTIFICATE_PREFIX)?;
    let mut certificates: BTreeMap<usize, (JobCertificateEntry, String)> = BTreeMap::new();
    let mut seen_authors: BTreeSet<(usize, String, String)> = BTreeSet::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: JobCertificateEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            CERTIFICATE_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        let Some((contract, contract_sha)) = contracts.get(&entry.contract_seq) else {
            return Err(ErrorClass::PinMismatch);
        };
        if entry.contract_sha256 != *contract_sha || entry.job_id != contract.job_id {
            return Err(ErrorClass::PinMismatch);
        }
        match entry.author_kind.as_str() {
            "self" => {
                if entry.author_id != name {
                    return Err(ErrorClass::BadSchema);
                }
            }
            "human" => validate_human_id(&entry.author_id)?,
            _ => return Err(ErrorClass::BadSchema),
        }
        if !seen_authors.insert((
            entry.contract_seq,
            entry.author_kind.clone(),
            entry.author_id.clone(),
        )) {
            return Err(ErrorClass::BadSchema);
        }
        if entry.work_items.is_empty() {
            return Err(ErrorClass::BadSchema);
        }
        for item in &entry.work_items {
            validate_cert_text(&item.description)?;
            for tool in &item.tools_used {
                if !contract.tools.iter().any(|t| t == tool) {
                    return Err(ErrorClass::BadSchema);
                }
            }
            let mut seen_paths: BTreeSet<&str> = BTreeSet::new();
            for evidence in &item.evidence {
                validate_evidence_path(&evidence.path)?;
                if !seen_paths.insert(evidence.path.as_str()) {
                    return Err(ErrorClass::BadSchema);
                }
            }
        }
        for open in &entry.open_items {
            validate_cert_text(open)?;
        }
        let sha = sha256_hex(bytes);
        certificates.insert(entry.seq, (entry, sha));
        prev_bytes = Some(bytes.clone());
    }
    // Certificate signatures (their own chain).
    let sig_pairs = collect_stream_keys(docs, CERTIFICATE_SIGNATURE_PREFIX)?;
    let mut signatures: BTreeMap<usize, CertificateSignatureEntry> = BTreeMap::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in sig_pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: CertificateSignatureEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            CERTIFICATE_SIGNATURE_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        let Some((certificate, certificate_sha)) = certificates.get(&entry.certificate_seq) else {
            return Err(ErrorClass::PinMismatch);
        };
        if entry.certificate_sha256 != *certificate_sha
            || entry.contract_seq != certificate.contract_seq
        {
            return Err(ErrorClass::PinMismatch);
        }
        if certificate.author_kind != "human" || certificate.author_id != entry.human_id {
            return Err(ErrorClass::PinMismatch);
        }
        if signatures.contains_key(&entry.certificate_seq) {
            return Err(ErrorClass::BadSchema);
        }
        validate_human_id(&entry.human_id)?;
        let message = format!(
            "s3a.agent.certificate.signature.v1\nagent_name={}\nagent_id={}\ncertificate_seq={}\ncertificate_sha256={}\ncontract_seq={}\nhuman_id={}\npublic_key_hex={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.certificate_seq,
            entry.certificate_sha256,
            entry.contract_seq,
            entry.human_id,
            entry.public_key_hex,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        signatures.insert(entry.certificate_seq, entry);
        prev_bytes = Some(bytes.clone());
    }
    let mut facts: Vec<CertificateFacts> = Vec::new();
    for (entry, _) in certificates.values() {
        let status = if entry.author_kind == "self" {
            "self_reported".to_string()
        } else {
            let Some(sig) = signatures.get(&entry.seq) else {
                return Err(ErrorClass::BadSchema);
            };
            signature_status(
                registry_keys,
                &sig.human_id,
                &sig.public_key_hex,
                sig.registry_key_seq,
            )
            .to_string()
        };
        facts.push(CertificateFacts {
            job_id: entry.job_id.clone(),
            signature_status: status,
        });
    }
    Ok(facts)
}

// ---------------------------------------------------------------------
// Manifest (spec §18). IRI and profile checks run before the
// signature is verified, so an IRI tamper reports tile18_mismatch,
// not bad_signature.
// ---------------------------------------------------------------------

fn verify_manifest(
    docs: &BTreeMap<String, Vec<u8>>,
    name: &str,
    agent_id: &str,
    tile18: &AgentRegistryRecord,
    addon_mask: u32,
    registry_keys: &[RegistryKey],
    charter_sha256: &Option<String>,
) -> Result<ManifestFacts, ErrorClass> {
    let pairs = collect_stream_keys(docs, MANIFEST_PREFIX)?;
    let mut current_profile: Option<String> = None;
    let mut current_status: Option<String> = None;
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: AgentManifestEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        check_head(
            &entry.schema,
            MANIFEST_SCHEMA,
            entry.version,
            &entry.agent_name,
            name,
            &entry.agent_id,
            agent_id,
        )?;
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        let Some(prof) = profile(&entry.profile_id) else {
            return Err(ErrorClass::BadSchema);
        };
        // IRI checks first: the IRI must hash to the Tile 18 value,
        // and null exactly when the Tile 18 hash is zero.
        match (&entry.xapi_profile_iri, tile18.xapi_profile_iri_hash) {
            (Some(iri), hash) => {
                validate_iri(iri)?;
                if fnv1a64(iri.as_bytes()) != hash {
                    return Err(ErrorClass::Tile18Mismatch);
                }
            }
            (None, 0) => {}
            (None, _) => return Err(ErrorClass::Tile18Mismatch),
        }
        match (&entry.owl_ontology_iri, tile18.owl_ontology_iri_hash) {
            (Some(iri), hash) => {
                validate_iri(iri)?;
                if fnv1a64(iri.as_bytes()) != hash {
                    return Err(ErrorClass::Tile18Mismatch);
                }
            }
            (None, 0) => {}
            (None, _) => return Err(ErrorClass::Tile18Mismatch),
        }
        if prof.addon_mask != addon_mask {
            return Err(ErrorClass::Tile18Mismatch);
        }
        let want_capabilities: Vec<String> =
            prof.capabilities.iter().map(|c| c.to_string()).collect();
        if entry.declared_capabilities != want_capabilities {
            return Err(ErrorClass::BadSchema);
        }
        if entry.records_financial_data {
            return Err(ErrorClass::BadSchema);
        }
        match (charter_sha256, &entry.charter_sha256) {
            (Some(sha), Some(pinned)) => {
                if pinned != sha {
                    return Err(ErrorClass::PinMismatch);
                }
            }
            (Some(_), None) | (None, Some(_)) => return Err(ErrorClass::PinMismatch),
            (None, None) => {}
        }
        validate_human_id(&entry.publisher_human_id)?;
        let message = format!(
            "s3a.agent.manifest.v1\nagent_name={}\nagent_id={}\nseq={}\nprev_sha256={}\nprofile_id={}\nxapi_profile_iri={}\nowl_ontology_iri={}\ndeclared_capabilities_sha256={}\nrecords_financial_data={}\ncharter_sha256={}\npublisher_human_id={}\npublic_key_hex={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.seq,
            opt_hash(&entry.prev_sha256),
            entry.profile_id,
            entry.xapi_profile_iri.clone().unwrap_or_else(|| "null".to_string()),
            entry.owl_ontology_iri.clone().unwrap_or_else(|| "null".to_string()),
            list_sha256(&entry.declared_capabilities),
            entry.records_financial_data,
            opt_hash(&entry.charter_sha256),
            entry.publisher_human_id,
            entry.public_key_hex,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        current_profile = Some(entry.profile_id.clone());
        current_status = Some(
            signature_status(
                registry_keys,
                &entry.publisher_human_id,
                &entry.public_key_hex,
                entry.registry_key_seq,
            )
            .to_string(),
        );
        prev_bytes = Some(bytes.clone());
    }
    Ok(ManifestFacts {
        present: !pairs.is_empty(),
        profile_id: current_profile,
        signature_status: current_status,
    })
}

// ---------------------------------------------------------------------
// Install receipts (spec §19)
// ---------------------------------------------------------------------

fn verify_receipts(
    root: &Path,
    docs: &BTreeMap<String, Vec<u8>>,
    registry_keys: &[RegistryKey],
) -> Result<Vec<ReceiptFacts>, ErrorClass> {
    let pairs = collect_stream_keys(docs, RECEIPT_PREFIX)?;
    let mut facts: Vec<ReceiptFacts> = Vec::new();
    let mut prev_bytes: Option<Vec<u8>> = None;
    for (expected_seq, (_, key)) in pairs.iter().enumerate() {
        let bytes = docs.get(key).ok_or(ErrorClass::BadSchema)?;
        let entry: InstallReceiptEntry =
            serde_json::from_slice(bytes).map_err(|_| ErrorClass::BadSchema)?;
        if entry.schema != RECEIPT_SCHEMA || entry.version != 1 {
            return Err(ErrorClass::BadSchema);
        }
        if entry.seq != expected_seq {
            return Err(ErrorClass::SeqGap);
        }
        check_prev(&entry.prev_sha256, &prev_bytes)?;
        if entry.agent_id != format_agent_id(fnv1a64(entry.agent_name.as_bytes())) {
            return Err(ErrorClass::WrongAgent);
        }
        if entry.installed_path != format!("agents/{}.s3a", entry.agent_name) {
            return Err(ErrorClass::BadSchema);
        }
        if !matches!(
            entry.publisher_key_status_in_this_root.as_str(),
            "verified" | "key_revoked" | "key_not_registered"
        ) {
            return Err(ErrorClass::BadSchema);
        }
        normalize_pubkey_hex(&entry.publisher_public_key_hex)?;
        validate_human_id(&entry.installed_by_human_id)?;
        let message = format!(
            "s3a.agent.install.receipt.v1\nagent_name={}\nagent_id={}\nseq={}\nprev_sha256={}\nsource_file_sha256={}\ninstalled_path={}\nmanifest_seq={}\nmanifest_sha256={}\nprofile_id={}\npublisher_human_id={}\npublisher_public_key_hex={}\npublisher_key_status_in_this_root={}\nclient_identity_seq={}\nclient_identity_sha256={}\ninstalled_by_human_id={}\npublic_key_hex={}\nregistry_key_seq={}\n",
            entry.agent_name,
            entry.agent_id,
            entry.seq,
            opt_hash(&entry.prev_sha256),
            entry.source_file_sha256,
            entry.installed_path,
            entry.manifest_seq,
            entry.manifest_sha256,
            entry.profile_id,
            entry.publisher_human_id,
            entry.publisher_public_key_hex,
            entry.publisher_key_status_in_this_root,
            entry
                .client_identity_seq
                .map(|s| s.to_string())
                .unwrap_or_else(|| "null".to_string()),
            entry
                .client_identity_sha256
                .clone()
                .unwrap_or_else(|| "null".to_string()),
            entry.installed_by_human_id,
            entry.public_key_hex,
            entry.registry_key_seq,
        );
        verify_signature(&entry.public_key_hex, &entry.signature_hex, &message)?;
        let status = signature_status(
            registry_keys,
            &entry.installed_by_human_id,
            &entry.public_key_hex,
            entry.registry_key_seq,
        )
        .to_string();
        let installed_path = root
            .join("agents")
            .join(format!("{}.s3a", entry.agent_name));
        let matches_source = match fs::read(&installed_path) {
            Ok(content) => sha256_hex(&content) == entry.source_file_sha256,
            Err(_) => false,
        };
        facts.push(ReceiptFacts {
            signature_status: status,
            installed_file_matches_source: matches_source,
        });
        prev_bytes = Some(bytes.clone());
    }
    Ok(facts)
}

// ---------------------------------------------------------------------
// Entry point (spec §22 check order)
// ---------------------------------------------------------------------

/// Verifies a harness root (a directory holding `agents/`, `humans/`,
/// `client/`, and/or `installs/`) against the named agent file spec.
/// Returns the derived-facts report, or the first error class in the
/// spec's check order.
pub fn verify_agent_root(path: &Path) -> Result<Report, ErrorClass> {
    use std::fs;
    // (1) Agent file and Tile 18.
    let agents_dir = path.join("agents");
    let mut agent_files: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(&agents_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|e| e == "s3a") {
                agent_files.push(p);
            }
        }
    }
    agent_files.sort();
    let agent_path = agent_files
        .into_iter()
        .next()
        .ok_or(ErrorClass::BadSchema)?;
    let agent_name = agent_path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or(ErrorClass::BadSchema)?
        .to_string();
    if agent_name.is_empty()
        || !agent_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ErrorClass::BadSchema);
    }
    let agent_id_num = fnv1a64(agent_name.as_bytes());
    let agent_id = format_agent_id(agent_id_num);
    let agent_docs = load_documents(&agent_path)?;
    let tile18 = load_tile18(&agent_path)?;
    if tile18.record.agent_id != agent_id_num {
        return Err(ErrorClass::Tile18Mismatch);
    }
    if tile18.record.flags & AGENT_FLAG_ACTIVE == 0 {
        return Err(ErrorClass::Tile18Mismatch);
    }
    // Fail closed on seals (spec §3.7, NA-15): a seal that cannot be
    // verified is bad_seal, never sealed=false. "Never sealed" and
    // "seal corrupt" are different facts; the second is the tamper
    // signal, and the harness already errors on it.
    let sealed = verify_sealed_archive(&agent_path, None)
        .map(|r| r.is_sealed)
        .map_err(|_| ErrorClass::BadSeal)?;
    // Registry and client identity are loaded now for the signature
    // statuses and contract pins, but their own errors are reported
    // at their §22 steps (9 and 10).
    let registry_docs = load_documents(&path.join("humans").join("registry.s3a"));
    let registry_result = registry_docs.and_then(|docs| verify_registry(&docs));
    let registry_keys: Vec<RegistryKey> = registry_result
        .as_ref()
        .map(|(_, keys)| keys.clone())
        .unwrap_or_default();
    let registry_entries: usize = registry_result
        .as_ref()
        .map(|(count, _)| *count)
        .unwrap_or(0);
    let client_docs = load_documents(&path.join("client").join("identity.s3a"));
    let client_result = client_docs.and_then(|docs| verify_client_identity(&docs));
    let (client_current, client_seq, client_sha256) = match &client_result {
        Ok((current, seq, sha)) => ((*current).clone(), *seq, sha.clone()),
        Err(_) => (None, None, None),
    };
    // (2) Charter and job manual.
    let (charter, charter_sha256) =
        verify_charter(&agent_docs, &agent_name, &agent_id, &tile18.record)?;
    // (3) Long memory, short sessions, amendments.
    let (memory_long, memory_short, amendments, _) =
        verify_memory(&agent_docs, &agent_name, &agent_id, &registry_keys)?;
    // (4) Rubrics, assessments, assessment signatures.
    let (rubrics, assessments, assessment_signatures) =
        verify_assessments(&agent_docs, &agent_name, &agent_id, &registry_keys)?;
    // (5) Limits.
    let (limits, limits_seq, limits_sha256) =
        verify_limits(&agent_docs, &agent_name, &agent_id, &registry_keys)?;
    // (6) Contracts and contract signatures.
    let (contracts, contract_map) = verify_contracts(
        &agent_docs,
        &agent_name,
        &agent_id,
        &registry_keys,
        &ContractPins {
            charter_sha256: &charter_sha256,
            limits_seq,
            limits_sha256: &limits_sha256,
            client_seq,
            client_sha256: &client_sha256,
        },
    )?;
    // (7) Certificates and certificate signatures.
    let certificates = verify_certificates(
        &agent_docs,
        &agent_name,
        &agent_id,
        &registry_keys,
        &contract_map,
    )?;
    // (8) Manifest.
    let manifest = verify_manifest(
        &agent_docs,
        &agent_name,
        &agent_id,
        &tile18.record,
        tile18.addon_mask,
        &registry_keys,
        &charter_sha256,
    )?;
    // (9) Registry (its own error, deferred from the early load).
    registry_result?;
    // (10) Client identity (its own error, deferred from the early load).
    client_result?;
    let client_identity = ClientFacts {
        present: client_current.is_some(),
        current_seq: client_seq,
    };
    // (11) Install receipts.
    let receipt_docs = load_documents(&path.join("installs").join("receipts.s3a"))?;
    let install_receipts = verify_receipts(path, &receipt_docs, &registry_keys)?;
    Ok(Report {
        outcome: "ok".to_string(),
        agent_id: Some(agent_id),
        agent_name: Some(agent_name),
        sealed: Some(sealed),
        charter,
        memory_long,
        memory_short,
        amendments,
        rubrics,
        assessments,
        assessment_signatures,
        limits,
        contracts,
        certificates,
        manifest,
        registry: RegistryFacts {
            entries: registry_entries,
        },
        client_identity,
        install_receipts,
    })
}
