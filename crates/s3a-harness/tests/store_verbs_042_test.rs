//! Prompt 042 acceptance tests: the `Store` API uses the domain-neutral
//! names `list_verbs` and `get_actor_timeline`. Breaking rename: no
//! aliases, no wrappers that keep the old names.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_verbs_042_test.rs`.

use s3a_harness::{LocalStore, LrsStore, Store};
use s3a_pack_scholar::xapi::SCHOLAR_VERBS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("s3a_042_{}_{}_{}", tag, std::process::id(), n));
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

/// The only place this file builds a `LocalStore`. If a later prompt
/// changes the constructor, this one line is the forced edit.
fn local_store(path: &Path) -> LocalStore {
    LocalStore::new(
        path,
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
}

fn human_statement(id: &str, session: &str, object: &str) -> Value {
    json!({
        "id": id,
        "actor": { "mbox": "mailto:reviewer-042@example.org", "name": "Reviewer 042" },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/reviewed" },
        "object": { "id": object, "objectType": "Activity" },
        "context": { "registration": session }
    })
}

/// Compile-time check: both stores expose the new names through the trait.
#[allow(dead_code)]
fn trait_has_new_names(store: &dyn Store) {
    let _ = store.list_verbs();
    let _ = store.get_actor_timeline(None, None, None);
}

#[allow(dead_code)]
fn lrs_store_has_new_names(store: &LrsStore) {
    let _ = store.list_verbs();
    let _ = store.get_actor_timeline(None, None, None);
}

#[test]
fn case1_list_verbs_returns_every_registered_verb_in_order() {
    let dir = TempDir::new("verbs");
    let store = local_store(&dir.0.join("verbs.s3a"));
    let verbs = store.list_verbs().expect("list_verbs");
    assert_eq!(verbs.len(), SCHOLAR_VERBS.len(), "one entry per verb");
    for (got, want) in verbs.iter().zip(SCHOLAR_VERBS.iter()) {
        assert_eq!(got["iri"], want.iri);
        assert_eq!(got["label"], want.label);
        assert_eq!(got["verb_id"], want.verb_id);
        assert_eq!(got["verb_bit"], want.verb_bit);
    }
    // Listing verbs reads nothing from disk and must not create the file.
    assert!(!dir.0.join("verbs.s3a").exists());
}

#[test]
fn case2_get_actor_timeline_filters_by_session_from_the_file() {
    let dir = TempDir::new("timeline");
    let db = dir.0.join("timeline.s3a");
    let store = local_store(&db);
    let session_a = "0a0a0a0a-1111-4111-8111-000000000001";
    let session_b = "0b0b0b0b-2222-4222-8222-000000000002";
    store
        .record_xapi_statement(&human_statement(
            "00000000-0000-4000-8000-0000000000a1",
            session_a,
            "https://example.org/activity/a1",
        ))
        .expect("record a1");
    store
        .record_xapi_statement(&human_statement(
            "00000000-0000-4000-8000-0000000000b1",
            session_b,
            "https://example.org/activity/b1",
        ))
        .expect("record b1");
    store
        .record_xapi_statement(&human_statement(
            "00000000-0000-4000-8000-0000000000b2",
            session_b,
            "https://example.org/activity/b2",
        ))
        .expect("record b2");

    let a = store
        .get_actor_timeline(None, Some(session_a), None)
        .expect("timeline a");
    let b = store
        .get_actor_timeline(None, Some(session_b), None)
        .expect("timeline b");
    assert_eq!(a.len(), 1, "session A has one event");
    assert_eq!(b.len(), 2, "session B has two events");
    // Different input, different output: the session filter is applied
    // to the stored records, not ignored.
    assert_ne!(a, b);
    let a_session = a[0]["session_uuid"].as_str().unwrap().to_ascii_lowercase();
    assert_eq!(a_session, session_a.replace('-', ""));
    for e in &b {
        let s = e["session_uuid"].as_str().unwrap().to_ascii_lowercase();
        assert_eq!(s, session_b.replace('-', ""));
        assert_eq!(e["actor_type"], "human");
    }

    let all = store
        .get_actor_timeline(None, None, None)
        .expect("timeline all");
    assert_eq!(all.len(), 3, "no session filter returns every event");
}

#[test]
fn case3_get_actor_timeline_honours_limit() {
    let dir = TempDir::new("limit");
    let db = dir.0.join("limit.s3a");
    let store = local_store(&db);
    let session = "0c0c0c0c-3333-4333-8333-000000000003";
    for (i, obj) in ["c1", "c2", "c3"].iter().enumerate() {
        store
            .record_xapi_statement(&human_statement(
                &format!("00000000-0000-4000-8000-0000000000c{}", i + 1),
                session,
                &format!("https://example.org/activity/{obj}"),
            ))
            .expect("record");
    }
    let one = store
        .get_actor_timeline(None, Some(session), Some(1))
        .expect("limit 1");
    let two = store
        .get_actor_timeline(None, Some(session), Some(2))
        .expect("limit 2");
    assert_eq!(one.len(), 1);
    assert_eq!(two.len(), 2);
}

#[test]
fn case4_get_actor_timeline_on_missing_file_is_empty_and_creates_nothing() {
    let dir = TempDir::new("missing");
    let db = dir.0.join("never-written.s3a");
    let store = local_store(&db);
    let events = store
        .get_actor_timeline(None, None, None)
        .expect("timeline on missing file");
    assert!(events.is_empty());
    assert!(!db.exists());
}
