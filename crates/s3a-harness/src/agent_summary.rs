//! Read-only per-agent summary for `agent list` (NA-09).
//!
//! Every value comes from the agent `.s3a` file (or files the human named)
//! at the paths the existing stream loaders read, with hashes computed from
//! stored bytes. Nothing here writes, grants permission, or renders a
//! verdict: counts and statuses only.

use std::collections::BTreeSet;
use std::path::Path;

use s3a_engine::document::{list_all_documents, read_document_record};
use s3a_engine::verify_sealed_archive;
use serde::{Deserialize, Serialize};

use crate::named_agent::{agent_file_path, validate_agent_name};
use crate::store::StoreError;
use crate::{
    list_memory_sessions, load_agent_assessments, load_agent_bounds,
    load_agent_charter_with_manual, load_effective_memory, load_file_manifest,
    load_pinned_contracts, load_recorded_certificates, AmendmentAction, MemoryAmendmentEntry,
    MEMORY_AMENDMENT_PREFIX,
};

/// Charter section of an agent summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CharterSummary {
    pub present: bool,
    pub tools_count: usize,
    pub has_job_manual: bool,
}

/// Amendment counts by action.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AmendmentCounts {
    pub forget: usize,
    pub correct: usize,
    pub summarize: usize,
}

/// Memory section of an agent summary. Long-term entries are effective
/// entries: forgotten entries are removed, never counted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemorySummary {
    pub long_term_entries: usize,
    pub short_term_sessions: usize,
    pub short_term_entries: usize,
    pub amendments: AmendmentCounts,
}

/// Assessment section of an agent summary. Counts only; no score values.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssessmentSummary {
    pub self_count: usize,
    pub human_count: usize,
    pub human_signed_verified: usize,
    pub human_signed_key_revoked: usize,
    pub human_signed_key_not_registered: usize,
    pub human_unsigned: usize,
}

/// Limits section of an agent summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LimitsSummary {
    pub present: bool,
    pub current_seq: Option<usize>,
}

/// Contract section of an agent summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContractSummary {
    pub count: usize,
    pub principal_verified: usize,
    pub principal_not_verified: usize,
    pub unsigned: usize,
}

/// Certificate section of an agent summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertificateSummary {
    pub count: usize,
    pub self_reported: usize,
    pub human_verified: usize,
    pub human_not_verified: usize,
}

/// Manifest section of an agent summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestSummary {
    pub present: bool,
    pub profile_id: Option<String>,
}

/// Read-only summary of one named agent file. Counts and statuses only;
/// no score values, no combined numbers, no verdict. `name` is the agent
/// file stem, carried so `agent list` can pair each summary with its first
/// line without re-reading Tile 18.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentFileSummary {
    pub name: String,
    pub sealed: bool,
    pub charter: CharterSummary,
    pub memory: MemorySummary,
    pub rubric_versions: usize,
    pub assessments: AssessmentSummary,
    pub limits: LimitsSummary,
    pub contracts: ContractSummary,
    pub certificates: CertificateSummary,
    pub manifest: ManifestSummary,
}

/// One row of `list_named_agent_summaries`: either a good summary, or the
/// agent name plus the reason it could not be verified. One bad file never
/// hides the others. The summary is boxed: `AgentFileSummary` is large and
/// the enum would otherwise trip `clippy::large_enum_variant`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSummaryRow {
    Ok(Box<AgentFileSummary>),
    Unverifiable { name: String, reason: String },
}

impl AgentSummaryRow {
    /// Agent file stem for this row.
    pub fn name(&self) -> &str {
        match self {
            AgentSummaryRow::Ok(s) => &s.name,
            AgentSummaryRow::Unverifiable { name, .. } => name,
        }
    }
}

/// Summarize one named agent file. Read-only: every stream is read through
/// its existing verifying loader, so a tampered stream fails here instead
/// of producing counts.
pub fn summarize_named_agent(root: &Path, name: &str) -> Result<AgentFileSummary, StoreError> {
    let path = agent_file_path(root, name)?;
    if !path.exists() {
        return Err(StoreError::NotFound(format!(
            "Agent file not found: {}",
            path.display()
        )));
    }
    let sealed = verify_sealed_archive(&path, None)
        .map(|report| report.is_sealed)
        .map_err(|e| StoreError::Validation(format!("sealed verification failed: {}", e)))?;

    let charter = match load_agent_charter_with_manual(root, name)? {
        Some((charter, manual)) => CharterSummary {
            present: true,
            tools_count: charter.tools.len(),
            has_job_manual: manual.is_some(),
        },
        None => CharterSummary {
            present: false,
            tools_count: 0,
            has_job_manual: false,
        },
    };

    let effective = load_effective_memory(root, name, None)?;
    let sessions = list_memory_sessions(root, name)?;
    let mut short_term_entries = 0usize;
    for (session, _) in &sessions {
        let view = load_effective_memory(root, name, Some(session))?;
        short_term_entries += view
            .short_term
            .iter()
            .filter(|e| e.status != "forgotten")
            .count();
    }
    let amendments = count_amendments(&path)?;
    let memory = MemorySummary {
        long_term_entries: effective
            .long_term
            .iter()
            .filter(|e| e.status != "forgotten")
            .count(),
        short_term_sessions: sessions.len(),
        short_term_entries,
        amendments,
    };

    let assessed = load_agent_assessments(root, name, None)?;
    let rubric_versions = assessed.rubrics.len();
    let self_count = assessed
        .assessments
        .iter()
        .filter(|a| a.assessor_kind == "self")
        .count();
    let human_count = assessed
        .assessments
        .iter()
        .filter(|a| a.assessor_kind == "human")
        .count();
    let signed_seqs: BTreeSet<usize> = assessed
        .signatures
        .iter()
        .map(|s| s.assessment_seq)
        .collect();
    let human_unsigned = assessed
        .assessments
        .iter()
        .filter(|a| a.assessor_kind == "human" && !signed_seqs.contains(&a.seq))
        .count();
    let assessments = AssessmentSummary {
        self_count,
        human_count,
        human_signed_verified: assessed
            .signatures
            .iter()
            .filter(|s| s.status == "verified")
            .count(),
        human_signed_key_revoked: assessed
            .signatures
            .iter()
            .filter(|s| s.status == "key_revoked")
            .count(),
        human_signed_key_not_registered: assessed
            .signatures
            .iter()
            .filter(|s| s.status == "key_not_registered")
            .count(),
        human_unsigned,
    };

    let bounds = load_agent_bounds(root, name)?;
    let limits = LimitsSummary {
        present: bounds.current.is_some(),
        current_seq: bounds.current_seq,
    };

    let contracts_view = load_pinned_contracts(root, name)?;
    let mut principal_verified = 0usize;
    let mut principal_not_verified = 0usize;
    let mut contracts_unsigned = 0usize;
    for contract in &contracts_view.contracts {
        match contract.signature_status.as_str() {
            "verified" => principal_verified += 1,
            "unsigned" => contracts_unsigned += 1,
            _ => principal_not_verified += 1,
        }
    }
    let contracts = ContractSummary {
        count: contracts_view.contracts.len(),
        principal_verified,
        principal_not_verified,
        unsigned: contracts_unsigned,
    };

    let certificates_view = load_recorded_certificates(root, name)?;
    let mut self_reported = 0usize;
    let mut human_verified = 0usize;
    let mut human_not_verified = 0usize;
    for certificate in &certificates_view.certificates {
        match certificate.signature_status.as_str() {
            "self_reported" => self_reported += 1,
            "verified" => human_verified += 1,
            _ => human_not_verified += 1,
        }
    }
    let certificates = CertificateSummary {
        count: certificates_view.certificates.len(),
        self_reported,
        human_verified,
        human_not_verified,
    };

    let manifest_view = load_file_manifest(root, name)?;
    let manifest = ManifestSummary {
        present: manifest_view.current.is_some(),
        profile_id: manifest_view
            .current
            .as_ref()
            .map(|entry| entry.profile_id.clone()),
    };

    Ok(AgentFileSummary {
        name: name.to_string(),
        sealed,
        charter,
        memory,
        rubric_versions,
        assessments,
        limits,
        contracts,
        certificates,
        manifest,
    })
}

/// Count amendment entries by action, reading the amendment documents
/// directly. Only called after the effective-memory loader has verified
/// the stream, so a tampered stream never reaches this count.
fn count_amendments(path: &Path) -> Result<AmendmentCounts, StoreError> {
    let docs = list_all_documents(path).map_err(StoreError::Validation)?;
    let mut counts = AmendmentCounts {
        forget: 0,
        correct: 0,
        summarize: 0,
    };
    for meta in docs {
        if !meta.key.starts_with(MEMORY_AMENDMENT_PREFIX) {
            continue;
        }
        let raw = read_document_record(path, &meta.key)
            .map_err(StoreError::Validation)?
            .ok_or_else(|| {
                StoreError::Validation(format!("Missing memory amendment '{}'", meta.key))
            })?;
        let entry: MemoryAmendmentEntry = serde_json::from_slice(&raw)?;
        match entry.action {
            AmendmentAction::Forget => counts.forget += 1,
            AmendmentAction::Correct => counts.correct += 1,
            AmendmentAction::Summarize => counts.summarize += 1,
        }
    }
    Ok(counts)
}

/// One summary row per agent `.s3a` file under `<root>/agents`, in name
/// order. A file that cannot be verified becomes `Unverifiable` instead of
/// aborting the list.
pub fn list_named_agent_summaries(root: &Path) -> Vec<AgentSummaryRow> {
    let mut names: Vec<String> = Vec::new();
    let agents_dir = root.join("agents");
    if let Ok(entries) = std::fs::read_dir(&agents_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("s3a") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                if validate_agent_name(stem).is_ok() {
                    names.push(stem.to_string());
                }
            }
        }
    }
    names.sort();
    names
        .into_iter()
        .map(|name| match summarize_named_agent(root, &name) {
            Ok(summary) => AgentSummaryRow::Ok(Box::new(summary)),
            Err(e) => AgentSummaryRow::Unverifiable {
                name,
                reason: e.to_string(),
            },
        })
        .collect()
}

/// The indented summary line printed after an agent's first line. The field
/// order and spelling are pinned by `agent_list_summary_test` and documented
/// in the harness README. Parenthesized sub-counts list only nonzero values;
/// an absent sub-count means zero. A parenthetical is omitted entirely when
/// its parent count is zero.
pub fn format_agent_summary_line(summary: &AgentFileSummary) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!(
        "sealed={}",
        if summary.sealed { "yes" } else { "no" }
    ));
    if summary.charter.present {
        parts.push(format!(
            "charter=yes({} tools)",
            summary.charter.tools_count
        ));
    } else {
        parts.push("charter=no".to_string());
    }
    parts.push(format!(
        "manual={}",
        if summary.charter.has_job_manual {
            "yes"
        } else {
            "no"
        }
    ));
    parts.push(format!(
        "memory=long:{} short:{}/{}",
        summary.memory.long_term_entries,
        summary.memory.short_term_sessions,
        summary.memory.short_term_entries
    ));
    parts.push(format!(
        "amend:{}/{}/{}",
        summary.memory.amendments.forget,
        summary.memory.amendments.correct,
        summary.memory.amendments.summarize
    ));
    parts.push(format!("rubrics={}", summary.rubric_versions));

    let assessments = &summary.assessments;
    let mut assess = format!(
        "assess=self:{} human:{}",
        assessments.self_count, assessments.human_count
    );
    if assessments.human_count > 0 {
        let mut sub: Vec<String> = Vec::new();
        if assessments.human_signed_verified > 0 {
            sub.push(format!(
                "signed-verified:{}",
                assessments.human_signed_verified
            ));
        }
        if assessments.human_signed_key_revoked > 0 {
            sub.push(format!(
                "key-revoked:{}",
                assessments.human_signed_key_revoked
            ));
        }
        if assessments.human_signed_key_not_registered > 0 {
            sub.push(format!(
                "key-not-registered:{}",
                assessments.human_signed_key_not_registered
            ));
        }
        if assessments.human_unsigned > 0 {
            sub.push(format!("unsigned:{}", assessments.human_unsigned));
        }
        assess.push_str(&format!("({})", sub.join(" ")));
    }
    parts.push(assess);

    match summary.limits.current_seq {
        Some(seq) => parts.push(format!("limits=v{}", seq)),
        None => parts.push("limits=none".to_string()),
    }

    let contracts = &summary.contracts;
    let mut contracts_part = format!("contracts={}", contracts.count);
    if contracts.count > 0 {
        let mut sub: Vec<String> = Vec::new();
        if contracts.principal_verified > 0 {
            sub.push(format!("verified:{}", contracts.principal_verified));
        }
        if contracts.principal_not_verified > 0 {
            sub.push(format!("not-verified:{}", contracts.principal_not_verified));
        }
        if contracts.unsigned > 0 {
            sub.push(format!("unsigned:{}", contracts.unsigned));
        }
        contracts_part.push_str(&format!("({})", sub.join(" ")));
    }
    parts.push(contracts_part);

    let certificates = &summary.certificates;
    let mut certs_part = format!("certs={}", certificates.count);
    if certificates.count > 0 {
        let mut sub: Vec<String> = Vec::new();
        if certificates.self_reported > 0 {
            sub.push(format!("self-reported:{}", certificates.self_reported));
        }
        if certificates.human_verified > 0 {
            sub.push(format!("human-verified:{}", certificates.human_verified));
        }
        if certificates.human_not_verified > 0 {
            sub.push(format!(
                "human-not-verified:{}",
                certificates.human_not_verified
            ));
        }
        certs_part.push_str(&format!("({})", sub.join(" ")));
    }
    parts.push(certs_part);

    match &summary.manifest.profile_id {
        Some(profile_id) => parts.push(format!("manifest={}", profile_id)),
        None => parts.push("manifest=none".to_string()),
    }
    format!("  {}", parts.join(" "))
}
