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

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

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
        }
    }
}

impl std::fmt::Display for ErrorClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Charter facts: presence, tool count, job-manual presence.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CharterFacts {
    pub present: bool,
    pub tools: usize,
    pub has_job_manual: bool,
}

/// Amendment counts by action, plus signature statuses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmendmentFacts {
    pub forget: usize,
    pub correct: usize,
    pub summarize: usize,
    pub signatures: SignatureStatusCounts,
}

/// Assessment counts by assessor kind.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssessmentFacts {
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

/// Verifies a harness root (a directory holding `agents/`, `humans/`,
/// `client/`, and/or `installs/`) against the named agent file spec.
/// Returns the derived-facts report, or the first error class in the
/// spec's check order.
pub fn verify_agent_root(_path: &Path) -> Result<Report, ErrorClass> {
    // Fail-first skeleton: no verification logic yet.
    Err(ErrorClass::BadSchema)
}
