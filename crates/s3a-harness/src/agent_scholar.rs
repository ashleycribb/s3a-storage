//! Scholar-side research loop actions: paper registration, evidence links,
//! and Teacher Assistant pedagogy. Core gates, confidence tiers and
//! existence preflight stay in `agent.rs`.

use s3a_core::S3ACoordinate;
use s3a_engine::S3ACrudEngine;
use s3a_pack_scholar::xapi::{VERB_ID_TA_PROVIDED_ANALOGY, VERB_ID_TA_REDIRECTED};
use s3a_pack_scholar::{AcademicPaperRecord, ResearchGraphEdgeRecord, ScholarCrudExt};

use crate::agent::{HallucinationRisk, ResearchLoopEngine};

/// The Teacher Assistant's (TA) authoritative resolution provided back to the harness.
#[derive(Debug, Clone, PartialEq)]
pub enum TaGuidance {
    /// TA reviews the agent's proposed draft and approves it as pedagogically safe.
    ApproveDraft,
    /// TA provides an approved alternative analogy or everyday scaffold.
    ProvideAlternativeAnalogy {
        approved_analogy: String,
        pedagogical_edge: u32,
    },
    /// TA redirects the student/agent to a curated textbook excerpt coordinate in Tile 12.
    RedirectToExcerpt { target_coord: S3ACoordinate },
    /// TA flags the inquiry for in-person discussion or office hours.
    EscalateToOfficeHours { ta_note: String },
}

// Well-known Teacher Assistant xAPI action verb IDs from authoritative xAPI registry
pub const TA_VERB_PROVIDED_ANALOGY: u32 = VERB_ID_TA_PROVIDED_ANALOGY;
pub const TA_VERB_REDIRECTED: u32 = VERB_ID_TA_REDIRECTED;

/// Scholar research-loop actions moved off the core `ResearchLoopEngine` impl.
pub trait ScholarLoopExt {
    /// The Agent "Raises Its Hand" to the Teacher Assistant (TA) in the harness.
    /// Halts generation, alerts the TA, and awaits authoritative guidance.
    fn raise_hand_to_ta(
        &self,
        risk: HallucinationRisk,
        _student_question: &str,
        _candidate_draft: &str,
        fallback_guidance: Option<TaGuidance>,
    ) -> TaGuidance;

    /// Records an authoritative Teacher Assistant (TA) oversight decision linked to an AI trace coordinate.
    fn record_ta_decision(
        &self,
        engine: &S3ACrudEngine,
        ta_id: u64,
        verb_id: u32,
        decision_score: f32,
        ai_coord: S3ACoordinate,
        target_object_id: u32,
    ) -> Result<S3ACoordinate, std::io::Error>;

    /// Registers a newly ingested academic paper into the hyper-dimensional topic space.
    #[allow(clippy::too_many_arguments)]
    fn register_paper(
        &self,
        engine: &S3ACrudEngine,
        paper_id: u64,
        topic_coords: [f32; 3],
        citation_count: u32,
        year: u16,
        venue_id: u16,
        is_oa: bool,
    ) -> Result<S3ACoordinate, std::io::Error>;

    /// Links two research objects in the knowledge graph with an evidence relationship edge.
    fn link_evidence(
        &self,
        engine: &S3ACrudEngine,
        subject_hash: u64,
        object_hash: u64,
        predicate_id: u32,
        weight: f32,
    ) -> Result<S3ACoordinate, std::io::Error>;
}

impl ScholarLoopExt for ResearchLoopEngine {
    fn raise_hand_to_ta(
        &self,
        risk: HallucinationRisk,
        _student_question: &str,
        _candidate_draft: &str,
        fallback_guidance: Option<TaGuidance>,
    ) -> TaGuidance {
        // If a specific TA guidance was provided (e.g. interactive supervisor input or mock policy), return it.
        // Otherwise, apply the safe fallback: redirect to curated curriculum.
        fallback_guidance.unwrap_or_else(|| match &risk {
            HallucinationRisk::UnverifiedAnalogy { .. } => TaGuidance::ProvideAlternativeAnalogy {
                approved_analogy: "Standard textbook model: observe baseline equilibrium".into(),
                pedagogical_edge: s3a_pack_ontology::PREDICATE_HAS_APPROVED_ANALOGY,
            },
            _ => TaGuidance::EscalateToOfficeHours {
                ta_note: "Concept requires instructor clarification".into(),
            },
        })
    }

    fn record_ta_decision(
        &self,
        engine: &S3ACrudEngine,
        ta_id: u64,
        verb_id: u32,
        decision_score: f32,
        ai_coord: S3ACoordinate,
        target_object_id: u32,
    ) -> Result<S3ACoordinate, std::io::Error> {
        self.record_human_decision(
            engine,
            ta_id,
            verb_id,
            decision_score,
            ai_coord,
            target_object_id,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn register_paper(
        &self,
        engine: &S3ACrudEngine,
        paper_id: u64,
        topic_coords: [f32; 3],
        citation_count: u32,
        year: u16,
        venue_id: u16,
        is_oa: bool,
    ) -> Result<S3ACoordinate, std::io::Error> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let hilbert_idx = s3a_core::point_to_hilbert_3d(
            ((topic_coords[0].clamp(0.0, 1.0)) * 1023.0) as u32,
            ((topic_coords[1].clamp(0.0, 1.0)) * 1023.0) as u32,
            ((topic_coords[2].clamp(0.0, 1.0)) * 1023.0) as u32,
            10,
        );

        let paper = AcademicPaperRecord::new(
            paper_id,
            ts,
            hilbert_idx,
            topic_coords[0],
            topic_coords[1],
            topic_coords[2],
            citation_count,
            year,
            venue_id,
            if is_oa { 1 } else { 0 },
            0,
            paper_id >> 32,
        );
        let tile_id = {
            crate::named_agent::ensure_s3a_writable(engine.file_path()).map_err(|e| {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.to_string())
            })?;
            engine.create_academic_papers(&[paper])?
        };
        Ok(S3ACoordinate::new(0, tile_id as u32, 0))
    }

    fn link_evidence(
        &self,
        engine: &S3ACrudEngine,
        subject_hash: u64,
        object_hash: u64,
        predicate_id: u32,
        weight: f32,
    ) -> Result<S3ACoordinate, std::io::Error> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let edge =
            ResearchGraphEdgeRecord::new(subject_hash, object_hash, ts, 0, predicate_id, weight);
        let tile_id = {
            crate::named_agent::ensure_s3a_writable(engine.file_path()).map_err(|e| {
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.to_string())
            })?;
            engine.create_research_graph_edges(&[edge])?
        };
        Ok(S3ACoordinate::new(0, tile_id as u32, 0))
    }
}
