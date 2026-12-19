//! Prompt 043 acceptance tests: the store's domain rules (xAPI statement
//! validator, seeded agent registry, verb list) come from the profile the
//! caller selects. No default profile, no fallback to scholar.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_profile_rules_043_test.rs`.

use s3a_harness::{
    known_profile_ids, parse_profile_id, profile_for, LocalStore, LrsStore, Profile, Store,
    StoreError, PROFILE_ID_SCHOLAR,
};
use s3a_pack_scholar::xapi::SCHOLAR_VERBS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("s3a_043_{}_{}_{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scholar() -> &'static dyn Profile {
    profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).expect("scholar profile"))
}

/// Every known profile other than scholar, read from the catalog (no
/// hardcoded stub ids).
fn non_scholar_profiles() -> Vec<&'static dyn Profile> {
    let v: Vec<&'static dyn Profile> = known_profile_ids()
        .iter()
        .map(|id| profile_for(*id))
        .filter(|p| p.id().as_str() != PROFILE_ID_SCHOLAR)
        .collect();
    assert!(!v.is_empty(), "catalog has no non-scholar profile");
    v
}

fn human_statement(id: &str, session: &str) -> Value {
    json!({
        "id": id,
        "actor": { "mbox": "mailto:reviewer-043@example.org", "name": "Reviewer 043" },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/reviewed" },
        "object": { "id": "https://example.org/activity/043", "objectType": "Activity" },
        "context": { "registration": session }
    })
}

fn assert_scholar_verbs(verbs: &[Value]) {
    assert_eq!(verbs.len(), SCHOLAR_VERBS.len());
    for (got, want) in verbs.iter().zip(SCHOLAR_VERBS.iter()) {
        assert_eq!(got["iri"], want.iri);
        assert_eq!(got["verb_bit"], want.verb_bit);
    }
}

/// Compile-time check of the constructor shapes this prompt requires.
#[allow(dead_code)]
fn constructor_shapes(root: &Path, p: &'static dyn Profile) {
    let _a: LocalStore = LocalStore::new(root.join("x.s3a"), false, p);
    let _b: Result<LocalStore, StoreError> =
        LocalStore::for_named_agent(root, "Agent043", false, p);
    let _c: LrsStore = LrsStore::new("https://lrs.example.org/xapi", None, None, false, p);
    let _d: LrsStore =
        LrsStore::with_options("https://lrs.example.org/xapi", None, None, false, false, p);
}

#[test]
fn case1_scholar_store_keeps_scholar_rules() {
    let dir = TempDir::new("scholar");
    let db = dir.0.join("scholar.s3a");
    let store = LocalStore::new(&db, false, scholar());
    assert_eq!(store.profile_id().as_str(), PROFILE_ID_SCHOLAR);
    assert_scholar_verbs(&store.list_verbs().unwrap());
    let session = "04304304-1111-4111-8111-000000000001";
    store
        .record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000001",
            session,
        ))
        .expect("scholar records a valid statement");
    assert!(db.exists());
    let tl = store.get_actor_timeline(None, Some(session), None).unwrap();
    assert_eq!(tl.len(), 1);
}

#[test]
fn case2_non_scholar_store_refuses_statements_and_lists_no_verbs() {
    for p in non_scholar_profiles() {
        let dir = TempDir::new(p.id().as_str());
        let db = dir.0.join("stub.s3a");
        let store = LocalStore::new(&db, false, p);
        assert_eq!(store.profile_id().as_str(), p.id().as_str());
        assert!(
            store.list_verbs().unwrap().is_empty(),
            "{}: a profile with no verbs lists none",
            p.id().as_str()
        );
        let err = store
            .record_xapi_statement(&human_statement(
                "04300000-0000-4000-8000-000000000002",
                "04304304-2222-4222-8222-000000000002",
            ))
            .expect_err("non-scholar profile must refuse an xAPI statement");
        match err {
            StoreError::Validation(msg) => {
                assert!(msg.contains(p.id().as_str()), "names the profile: {msg}");
                assert!(msg.contains("statement validator"), "{msg}");
            }
            other => panic!("{}: expected Validation, got {other:?}", p.id().as_str()),
        }
        assert!(
            !db.exists(),
            "{}: refused write created a file",
            p.id().as_str()
        );
    }
}

#[test]
fn case3_same_statement_same_file_different_profile_different_result() {
    let dir = TempDir::new("same-input");
    let db = dir.0.join("shared.s3a");
    let session = "04304304-3333-4333-8333-000000000003";
    LocalStore::new(&db, false, scholar())
        .record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000003",
            session,
        ))
        .expect("scholar write");
    let before = std::fs::read(&db).unwrap();
    for p in non_scholar_profiles() {
        let r = LocalStore::new(&db, false, p).record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000004",
            session,
        ));
        assert!(r.is_err(), "{}: must refuse", p.id().as_str());
        assert_eq!(
            std::fs::read(&db).unwrap(),
            before,
            "{}: refused write changed the file",
            p.id().as_str()
        );
    }
}

#[test]
fn case4_lrs_store_selects_rules_before_any_network_call() {
    // Port 9 (discard) on loopback: any network attempt fails as a
    // Network error, so a Validation error proves the refusal came first.
    let endpoint = "http://127.0.0.1:9/xapi";
    let s = LrsStore::with_options(endpoint, None, None, false, false, scholar());
    assert_eq!(s.profile_id().as_str(), PROFILE_ID_SCHOLAR);
    assert_scholar_verbs(&s.list_verbs().unwrap());
    for p in non_scholar_profiles() {
        let s = LrsStore::with_options(endpoint, None, None, false, false, p);
        assert_eq!(s.profile_id().as_str(), p.id().as_str());
        assert!(s.list_verbs().unwrap().is_empty());
        match s.record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000005",
            "04304304-5555-4555-8555-000000000005",
        )) {
            Err(StoreError::Validation(msg)) => {
                assert!(msg.contains(p.id().as_str()), "{msg}");
                assert!(msg.contains("statement validator"), "{msg}");
            }
            other => panic!("{}: expected Validation, got {other:?}", p.id().as_str()),
        }
    }
}
