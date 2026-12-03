//! Read-only clearing report comparing contract, certificate, and audit log.
//!
//! Design rules:
//! - Strictly read-only: never writes to any `.s3a` file, evidence file, or audit log; no network.
//! - Not a verdict: never decides, never moves money, never grants permission.
//! - Fails closed if any underlying record or audit chain fails verification.
//! - Deterministic output: contains no clock time; findings are sorted deterministically.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::agent_memory::sha256_hex;
use crate::enforcement::{ActionClass, AuditEntry, AuditLog, GateDecision};
use crate::sandbox::Sandbox;
use crate::store::StoreError;
pub use crate::ClearingInputs;
use crate::{
    build_clearing_inputs, contract_client_pin_current, load_pinned_client, load_pinned_contracts,
    load_recorded_certificates, validate_relative_path, CLIENT_PIN_CHANGED_KIND,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Finding {
    pub kind: String,
    pub detail: String,
    pub refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClearingCertificateInput {
    pub seq: usize,
    pub author_kind: String,
    pub author_id: String,
    pub signature_status: String,
    pub certificate_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClearingAuditLogInput {
    pub path: String,
    pub file_sha256: String,
    pub entries: usize,
    pub chain_status: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClearingMatchedCounts {
    pub tools_matched: usize,
    pub evidence_unchanged: usize,
    pub audit_entries_considered: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClearingReport {
    pub agent_name: String,
    pub agent_id: String,
    pub job_id: String,
    pub inputs: ClearingInputs,
    pub findings: Vec<Finding>,
    pub matched: ClearingMatchedCounts,
}

fn read_readonly_bytes(sandbox: &Sandbox, rel_path: &str) -> Result<Vec<u8>, StoreError> {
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
    Ok(bytes)
}

fn read_and_verify_audit_log(
    sandbox: &Sandbox,
    rel_path: &str,
) -> Result<(String, Vec<AuditEntry>), StoreError> {
    validate_relative_path(rel_path)?;
    let bytes = read_readonly_bytes(sandbox, rel_path)?;
    let file_sha256 = sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|e| {
        StoreError::Validation(format!(
            "Audit log '{}' is not valid UTF-8: {}",
            rel_path, e
        ))
    })?;
    let mut entries = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let entry: AuditEntry = serde_json::from_str(line).map_err(|e| {
            StoreError::Validation(format!(
                "Invalid AuditEntry JSON in '{}' line {}: {}",
                rel_path,
                idx + 1,
                e
            ))
        })?;
        entries.push(entry);
    }
    AuditLog::verify_chain(&entries).map_err(|bad_seq| {
        StoreError::Validation(format!(
            "Audit log '{}' hash chain verification failed at seq {}",
            rel_path, bad_seq
        ))
    })?;
    Ok((file_sha256, entries))
}

pub fn clear_job(
    root: &Path,
    name: &str,
    job_id: &str,
    audit_override: Option<&str>,
    audit_agent_ids: &[String],
) -> Result<ClearingReport, StoreError> {
    let contracts_view = load_pinned_contracts(root, name)?;
    let contract_rec = contracts_view
        .contracts
        .iter()
        .find(|c| c.entry.job_id == job_id)
        .ok_or_else(|| {
            StoreError::NotFound(format!(
                "Contract with job_id '{}' not found for agent '{}'",
                job_id, name
            ))
        })?;
    let contract = &contract_rec.entry;

    let certs_view = load_recorded_certificates(root, name)?;
    let matching_certs: Vec<_> = certs_view
        .certificates
        .iter()
        .filter(|c| c.entry.contract_seq == contract.seq)
        .collect();

    let client_view = load_pinned_client(root)?;
    let sandbox = Sandbox::new(root, true).map_err(|e| StoreError::Validation(e.to_string()))?;

    let mut findings: Vec<Finding> = Vec::new();

    if contract_rec.signature_status != "verified" {
        findings.push(Finding {
            kind: "contract_signature_not_verified".to_string(),
            detail: format!(
                "Contract seq {} signature status is '{}'",
                contract.seq, contract_rec.signature_status
            ),
            refs: vec![format!("contract:seq={}", contract.seq)],
        });
    }
    if !contract_client_pin_current(contract_rec) {
        findings.push(Finding {
            kind: CLIENT_PIN_CHANGED_KIND.to_string(),
            detail: "Pinned client identity has changed since contract signing".to_string(),
            refs: vec![format!("contract:seq={}", contract.seq)],
        });
    }
    if !contract_rec.charter_current {
        findings.push(Finding {
            kind: "charter_changed".to_string(),
            detail: "Pinned charter has changed since contract signing".to_string(),
            refs: vec![format!("contract:seq={}", contract.seq)],
        });
    }
    if !contract_rec.limits_current {
        findings.push(Finding {
            kind: "limits_changed".to_string(),
            detail: "Pinned limits have changed since contract signing".to_string(),
            refs: vec![format!("contract:seq={}", contract.seq)],
        });
    }

    if matching_certs.is_empty() {
        findings.push(Finding {
            kind: "no_certificate".to_string(),
            detail: format!("No certificate recorded for contract seq {}", contract.seq),
            refs: vec![format!("contract:seq={}", contract.seq)],
        });
    }

    let mut cert_inputs = Vec::with_capacity(matching_certs.len());
    let mut cert_tools: BTreeSet<String> = BTreeSet::new();
    let mut evidence_unchanged: usize = 0;

    // Map audit path -> source labels ("certificate:<seq>" / "override")
    let mut audit_sources: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut cert_audit_pins: Vec<(usize, String, String)> = Vec::new();

    for cert_rec in &matching_certs {
        let cert = &cert_rec.entry;
        cert_inputs.push(ClearingCertificateInput {
            seq: cert.seq,
            author_kind: cert.author_kind.clone(),
            author_id: cert.author_id.clone(),
            signature_status: cert_rec.signature_status.clone(),
            certificate_sha256: cert_rec.certificate_sha256.clone(),
        });

        if cert.author_kind == "self" {
            findings.push(Finding {
                kind: "certificate_self_reported".to_string(),
                detail: format!(
                    "Certificate seq {} is self-reported by '{}' (not verified by human signature)",
                    cert.seq, cert.author_id
                ),
                refs: vec![format!("certificate:seq={}", cert.seq)],
            });
        }
        if !cert.open_items.is_empty() {
            findings.push(Finding {
                kind: "open_items_reported".to_string(),
                detail: format!(
                    "Certificate seq {} lists {} open item(s)",
                    cert.seq,
                    cert.open_items.len()
                ),
                refs: vec![format!("certificate:seq={}", cert.seq)],
            });
        }

        for wi in &cert.work_items {
            for t in &wi.tools_used {
                cert_tools.insert(t.clone());
            }
            for ev in &wi.evidence {
                match read_readonly_bytes(&sandbox, &ev.path) {
                    Ok(bytes) => {
                        let now_sha = sha256_hex(&bytes);
                        if now_sha == ev.sha256 {
                            evidence_unchanged += 1;
                        } else {
                            findings.push(Finding {
                                kind: "evidence_changed".to_string(),
                                detail: format!(
                                    "Evidence '{}' SHA-256 differs from certificate seq {}",
                                    ev.path, cert.seq
                                ),
                                refs: vec![
                                    format!("certificate:seq={}", cert.seq),
                                    ev.path.clone(),
                                ],
                            });
                        }
                    }
                    Err(_) => {
                        findings.push(Finding {
                            kind: "evidence_missing".to_string(),
                            detail: format!(
                                "Evidence '{}' from certificate seq {} is missing or unreadable",
                                ev.path, cert.seq
                            ),
                            refs: vec![format!("certificate:seq={}", cert.seq), ev.path.clone()],
                        });
                    }
                }
            }
        }

        if let Some(a) = &cert.audit {
            audit_sources
                .entry(a.path.clone())
                .or_default()
                .push(format!("certificate:seq={}", cert.seq));
            cert_audit_pins.push((cert.seq, a.path.clone(), a.file_sha256.clone()));
        }
    }

    if let Some(ov) = audit_override {
        audit_sources
            .entry(ov.to_string())
            .or_default()
            .push("override".to_string());
    }

    if !audit_sources.is_empty()
        && (audit_agent_ids.is_empty() || audit_agent_ids.iter().any(|s| s.trim().is_empty()))
    {
        return Err(StoreError::Validation(
            "Audit log requires at least one non-empty --audit-agent-id <id>".to_string(),
        ));
    }

    let mut audit_log_inputs = Vec::new();
    let mut loaded_audits: BTreeMap<String, (String, Vec<AuditEntry>)> = BTreeMap::new();
    for (path_str, sources) in &audit_sources {
        let (file_sha256, entries) = read_and_verify_audit_log(&sandbox, path_str)?;
        audit_log_inputs.push(ClearingAuditLogInput {
            path: path_str.clone(),
            file_sha256: file_sha256.clone(),
            entries: entries.len(),
            chain_status: "verified".to_string(),
            source: sources.join(", "),
        });
        loaded_audits.insert(path_str.clone(), (file_sha256, entries));
    }

    for (cert_seq, path_str, pinned_sha) in &cert_audit_pins {
        if let Some((now_sha, _)) = loaded_audits.get(path_str) {
            if now_sha != pinned_sha {
                findings.push(Finding {
                    kind: "audit_log_changed_since_certificate".to_string(),
                    detail: format!(
                        "Audit log '{}' SHA-256 differs from certificate seq {}",
                        path_str, cert_seq
                    ),
                    refs: vec![format!("certificate:seq={}", cert_seq), path_str.clone()],
                });
            }
        }
    }

    if audit_sources.is_empty() {
        findings.push(Finding {
            kind: "no_audit_log".to_string(),
            detail: "No audit log was provided by certificate or --audit".to_string(),
            refs: vec![format!("contract:seq={}", contract.seq)],
        });
    }

    let id_set: BTreeSet<&str> = audit_agent_ids.iter().map(|s| s.as_str()).collect();
    let contract_tool_set: BTreeSet<&str> = contract.tools.iter().map(|s| s.as_str()).collect();
    let mut allowed_audit_actions: BTreeSet<String> = BTreeSet::new();
    let mut audit_entries_considered: usize = 0;

    if !loaded_audits.is_empty() {
        let mut denied_count: usize = 0;
        let mut denied_refs: Vec<String> = Vec::new();

        for (log_path, (_, entries)) in &loaded_audits {
            for e in entries {
                if !id_set.contains(e.agent_id.as_str()) {
                    continue;
                }
                audit_entries_considered += 1;

                // mcp.rs records AuditEntry.timestamp in Unix seconds; contracts use ms.
                let ts_ms = e.timestamp.saturating_mul(1_000);
                if ts_ms < contract.starts_at_ms || ts_ms > contract.ends_at_ms {
                    findings.push(Finding {
                        kind: "audit_outside_time_window".to_string(),
                        detail: format!(
                            "Audit seq {} ({} at {} ms) is outside contract window {}..{}",
                            e.seq, e.action, ts_ms, contract.starts_at_ms, contract.ends_at_ms
                        ),
                        refs: vec![log_path.clone(), format!("audit:seq={}", e.seq)],
                    });
                }

                if e.class == ActionClass::HumanOnly {
                    findings.push(Finding {
                        kind: "audit_human_only_actions".to_string(),
                        detail: format!(
                            "Audit seq {} action '{}' is human_only (signed_off_by={})",
                            e.seq,
                            e.action,
                            e.signed_off_by.as_deref().unwrap_or("none")
                        ),
                        refs: vec![log_path.clone(), format!("audit:seq={}", e.seq)],
                    });
                }

                match e.decision {
                    GateDecision::Allow => {
                        allowed_audit_actions.insert(e.action.clone());
                        if !contract_tool_set.contains(e.action.as_str()) {
                            findings.push(Finding {
                                kind: "audit_action_outside_contract_tools".to_string(),
                                detail: format!(
                                    "Audit seq {} Allow action '{}' is not in contract tools",
                                    e.seq, e.action
                                ),
                                refs: vec![
                                    log_path.clone(),
                                    format!("audit:seq={}", e.seq),
                                    e.action.clone(),
                                ],
                            });
                        }
                        if !matching_certs.is_empty() && !cert_tools.contains(&e.action) {
                            findings.push(Finding {
                                kind: "audit_action_not_in_certificate".to_string(),
                                detail: format!(
                                    "Audit seq {} action '{}' is not listed in any certificate work item",
                                    e.seq, e.action
                                ),
                                refs: vec![
                                    log_path.clone(),
                                    format!("audit:seq={}", e.seq),
                                    e.action.clone(),
                                ],
                            });
                        }
                    }
                    GateDecision::Deny => {
                        denied_count += 1;
                        denied_refs.push(format!("audit:seq={}", e.seq));
                    }
                }
            }
        }

        if denied_count > 0 {
            findings.push(Finding {
                kind: "audit_denied_entries".to_string(),
                detail: format!(
                    "{} denied audit entry(ies) recorded for agent",
                    denied_count
                ),
                refs: denied_refs,
            });
        }

        for tool in &cert_tools {
            if !allowed_audit_actions.contains(tool) {
                findings.push(Finding {
                    kind: "certificate_tool_without_audit_entry".to_string(),
                    detail: format!(
                        "Certificate tool '{}' has no matching Allow entry in audit log",
                        tool
                    ),
                    refs: vec![tool.clone()],
                });
            }
        }
    }

    let tools_matched = cert_tools
        .iter()
        .filter(|t| contract_tool_set.contains(t.as_str()) && allowed_audit_actions.contains(*t))
        .count();

    findings.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.refs.cmp(&b.refs))
            .then_with(|| a.detail.cmp(&b.detail))
    });

    Ok(ClearingReport {
        agent_name: name.to_string(),
        agent_id: contracts_view.agent_id,
        job_id: job_id.to_string(),
        inputs: build_clearing_inputs(
            contract.seq,
            contract_rec.contract_sha256.clone(),
            contract_rec.signature_status.clone(),
            cert_inputs,
            audit_log_inputs,
            audit_agent_ids.to_vec(),
            client_view.current_seq,
            client_view.current_sha256,
        ),
        findings,
        matched: ClearingMatchedCounts {
            tools_matched,
            evidence_unchanged,
            audit_entries_considered,
        },
    })
}
