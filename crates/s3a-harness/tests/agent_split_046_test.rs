//! Prompt 046 acceptance tests: the scholar parts of the research loop
//! (paper registration, evidence links, and Teacher Assistant pedagogy) live
//! in the scholar module `agent_scholar` and are reached through the
//! `ScholarLoopExt` trait. Behaviour is unchanged.
//!
//! Reworked for #324 (`ResearchAction`, `TA_VERB_APPROVED_DRAFT`, and
//! `TA_VERB_ESCALATED` were removed on main in #324).
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/agent_split_046_test.rs`.

use s3a_engine::{MmapReader, QuerySieve, S3ACrudEngine};
use s3a_harness::agent_scholar::{
    ScholarLoopExt, TaGuidance, TA_VERB_PROVIDED_ANALOGY, TA_VERB_REDIRECTED,
};
use s3a_harness::{HallucinationRisk, ResearchLoopEngine};
use s3a_pack_scholar::xapi::{VERB_ID_TA_PROVIDED_ANALOGY, VERB_ID_TA_REDIRECTED};
use s3a_pack_scholar::ScholarQueryExt;
use tempfile::tempdir;

fn db(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("split_046.s3a")
}

fn engine_at(dir: &std::path::Path) -> S3ACrudEngine {
    let engine = S3ACrudEngine::open_or_create(db(dir)).expect("engine");
    engine.enable_addon(s3a_core::ADDON_EDU).expect("addon");
    engine
}

#[test]
fn case1_ta_verbs_keep_their_frozen_ids() {
    assert_eq!(TA_VERB_PROVIDED_ANALOGY, VERB_ID_TA_PROVIDED_ANALOGY);
    assert_eq!(TA_VERB_REDIRECTED, VERB_ID_TA_REDIRECTED);
}

#[test]
fn case2_raise_hand_to_ta_depends_on_the_risk() {
    let loop_engine = ResearchLoopEngine::new([1, 2], 46);
    let analogy = loop_engine.raise_hand_to_ta(
        HallucinationRisk::UnverifiedAnalogy {
            proposed_analogy: "x".into(),
        },
        "q",
        "d",
        None,
    );
    let other = loop_engine.raise_hand_to_ta(
        HallucinationRisk::UnboundEntity { entity_hash: 7 },
        "q",
        "d",
        None,
    );
    assert!(
        matches!(analogy, TaGuidance::ProvideAlternativeAnalogy { .. }),
        "{analogy:?}"
    );
    assert!(
        matches!(other, TaGuidance::EscalateToOfficeHours { .. }),
        "{other:?}"
    );
    let given = loop_engine.raise_hand_to_ta(
        HallucinationRisk::UnboundEntity { entity_hash: 7 },
        "q",
        "d",
        Some(TaGuidance::ApproveDraft),
    );
    assert_eq!(given, TaGuidance::ApproveDraft);
}

#[test]
fn case3_register_paper_writes_the_given_paper() {
    let dir = tempdir().unwrap();
    let engine = engine_at(dir.path());
    let loop_engine = ResearchLoopEngine::new([3, 4], 46);
    loop_engine
        .register_paper(
            &engine,
            0x0460_0000_0000_0001,
            [0.2, 0.3, 0.4],
            11,
            2019,
            5,
            true,
        )
        .unwrap();
    loop_engine
        .register_paper(
            &engine,
            0x0460_0000_0000_0002,
            [0.7, 0.8, 0.9],
            22,
            2023,
            6,
            false,
        )
        .unwrap();
    drop(engine);
    let reader = MmapReader::open(db(dir.path())).unwrap();
    let sieve = QuerySieve::new(&reader);
    let mut got: Vec<(u64, u16, u32, u16)> = sieve
        .query_academic_papers_3d([0.0; 3], [1.0; 3], 0, u16::MAX)
        .into_iter()
        .map(|(p, _)| (p.paper_id, p.year, p.citation_count, p.open_access_flag))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (0x0460_0000_0000_0001, 2019, 11, 1),
            (0x0460_0000_0000_0002, 2023, 22, 0)
        ]
    );
}

#[test]
fn case4_link_evidence_writes_the_given_edge() {
    let dir = tempdir().unwrap();
    let engine = engine_at(dir.path());
    let loop_engine = ResearchLoopEngine::new([5, 6], 46);
    loop_engine
        .link_evidence(&engine, 0x46A, 0x46B, 3, 0.5)
        .unwrap();
    loop_engine
        .link_evidence(&engine, 0x46C, 0x46D, 4, 0.25)
        .unwrap();
    drop(engine);
    let reader = MmapReader::open(db(dir.path())).unwrap();
    let sieve = QuerySieve::new(&reader);
    let a = sieve.query_research_graph(Some(0x46A), None);
    let c = sieve.query_research_graph(Some(0x46C), None);
    assert_eq!(a.len(), 1);
    assert_eq!(c.len(), 1);
    assert_eq!((a[0].0.object_hash, a[0].0.predicate_id), (0x46B, 3));
    assert_eq!((c[0].0.object_hash, c[0].0.predicate_id), (0x46D, 4));
}
