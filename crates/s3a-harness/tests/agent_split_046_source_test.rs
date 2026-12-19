//! Prompt 046 acceptance test: the core research loop module `agent.rs`
//! keeps gates, confidence tiers and existence preflight, and no longer
//! contains paper registration, evidence links, or Teacher Assistant pedagogy.
//! Those live in `agent_scholar.rs`.
//!
//! Reworked for #324 (`ResearchAction`, `TA_VERB_APPROVED_DRAFT`,
//! `TA_VERB_ESCALATED`, and `GateRejectionLog` were removed on main in #324).
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/agent_split_046_source_test.rs`.

use std::fs;
use std::path::PathBuf;

fn prod_src(file: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(file);
    let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    let cut = text.find("#[cfg(test)]").unwrap_or(text.len());
    text[..cut].to_string()
}

/// The core gate still treats the Teacher Assistant "approved draft" verb
/// as an approval (`VERB_ID_TA_APPROVED_DRAFT` in
/// `record_human_decision_with_gate`); that coupling is out of scope here
/// and is not checked.
const SCHOLAR_ITEMS: [&str; 8] = [
    "fn register_paper",
    "fn link_evidence",
    "fn raise_hand_to_ta",
    "fn record_ta_decision",
    "enum TaGuidance",
    "TA_VERB_",
    "AcademicPaperRecord",
    "ResearchGraphEdgeRecord",
];

#[test]
fn core_agent_module_has_no_scholar_items() {
    let core = prod_src("agent.rs");
    for keep in [
        "pub struct ResearchLoopEngine",
        "pub enum EpistemicConfidenceTier",
        "fn preflight_check",
        "fn request_human_gate",
    ] {
        assert!(core.contains(keep), "agent.rs lost core item {keep}");
    }
    let hits: Vec<&str> = SCHOLAR_ITEMS
        .iter()
        .copied()
        .filter(|n| core.contains(n))
        .collect();
    assert!(
        hits.is_empty(),
        "agent.rs still has scholar items: {hits:?}"
    );
}

#[test]
fn scholar_agent_module_has_the_scholar_items() {
    let scholar = prod_src("agent_scholar.rs");
    for n in SCHOLAR_ITEMS {
        assert!(scholar.contains(n), "agent_scholar.rs is missing {n}");
    }
    assert!(scholar.contains("pub trait ScholarLoopExt"));
}
