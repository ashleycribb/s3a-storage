//! Internal 051 tests that require private `LrsStore.statements` backdating or fault injection.

use super::*;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

static FAULT_TEST_LOCK: Mutex<()> = Mutex::new(());

struct CrashHookGuard;
impl Drop for CrashHookGuard {
    fn drop(&mut self) {
        crate::compactor_gates::fault_injection::INJECT_CRASH_BEFORE_COMMIT
            .store(false, Ordering::SeqCst);
    }
}

struct TempArchive051(PathBuf);

impl TempArchive051 {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "s3a_lrs_051_{}_{}_{}.s3a",
            name,
            std::process::id(),
            now_ms()
        ));
        let _ = std::fs::remove_file(&p);
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempArchive051 {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn retention_mark_failure_emits_no_receipt() {
    let _guard = FAULT_TEST_LOCK.lock().unwrap();
    let temp_archive = TempArchive051::new("ret_mark_fail_051");
    let store = LrsStore::open_or_create(temp_archive.path()).unwrap();

    let stmt_json = serde_json::json!({
        "id": "66666666-6666-4666-8666-000000000001",
        "actor": {"mbox": "mailto:fail051@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/act/fail051"}
    })
    .to_string();
    let id = store.store_statement(&stmt_json, &[]).unwrap();

    // Backdate beyond 90 days
    let hundred_days_ago = now_ms() - (100 * 24 * 60 * 60 * 1000);
    {
        let mut stmts = store.statements.write().unwrap();
        if let Some(entry) = stmts.get_mut(&id) {
            entry.index_record.stored_timestamp_ms = hundred_days_ago;
        }
    }

    // Inject crash before commit so mark_statement fails.
    let _crash = CrashHookGuard;
    crate::compactor_gates::fault_injection::INJECT_CRASH_BEFORE_COMMIT
        .store(true, Ordering::SeqCst);
    let res = store.purge_and_compact_retention(90, "signer-fail");
    drop(_crash);

    assert!(
        res.is_err(),
        "purge_and_compact_retention must propagate mark_statement failure"
    );
    assert!(!store.has_mark(&id, MARK_RETENTION_EXPIRED));
    let (_, body, _) = store.get_statement(id, false).unwrap();
    assert!(
        body.contains("fail051@example.com"),
        "in-memory body must remain unchanged on mark failure"
    );
    let all = store
        .query_statements(StatementFilter {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert!(
        !all.statements
            .iter()
            .any(|s| s.contains("S3A Retention Purge Daemon")),
        "no receipt may be emitted when mark_statement fails"
    );
}

#[test]
fn retention_90_days_preserves_unexpired_and_legal_hold() {
    let _guard = FAULT_TEST_LOCK.lock().unwrap();
    let temp_archive = TempArchive051::new("ret_90d_unexp_051");
    let store = LrsStore::open_or_create(temp_archive.path()).unwrap();

    let exp_json = serde_json::json!({
        "id": "77777777-7777-4777-8777-000000000001",
        "actor": {"mbox": "mailto:exp90@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/act/exp90"}
    })
    .to_string();
    let hold_json = serde_json::json!({
        "id": "77777777-7777-4777-8777-000000000002",
        "actor": {"mbox": "mailto:hold90@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/act/hold90"}
    })
    .to_string();
    let fresh_json = serde_json::json!({
        "id": "77777777-7777-4777-8777-000000000003",
        "actor": {"mbox": "mailto:fresh90@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/act/fresh90"}
    })
    .to_string();

    let exp_id = store.store_statement(&exp_json, &[]).unwrap();
    let hold_id = store.store_statement(&hold_json, &[]).unwrap();
    let fresh_id = store.store_statement(&fresh_json, &[]).unwrap();

    store
        .mark_statement(hold_id, MARK_LEGAL_HOLD, true, 0)
        .unwrap();

    let hundred_days_ago = now_ms() - (100 * 24 * 60 * 60 * 1000);
    {
        let mut stmts = store.statements.write().unwrap();
        stmts
            .get_mut(&exp_id)
            .unwrap()
            .index_record
            .stored_timestamp_ms = hundred_days_ago;
        stmts
            .get_mut(&hold_id)
            .unwrap()
            .index_record
            .stored_timestamp_ms = hundred_days_ago;
    }

    let res = store.purge_and_compact_retention(90, "signer-90").unwrap();
    assert_eq!(res.purged_count, 1);
    assert_eq!(
        res.receipts[0].target_statement_id,
        "77777777-7777-4777-8777-000000000001"
    );
    assert!(!store.has_mark(&hold_id, MARK_RETENTION_EXPIRED));
    assert!(!store.has_mark(&fresh_id, MARK_RETENTION_EXPIRED));
    let (_, fresh_body, _) = store.get_statement(fresh_id, false).unwrap();
    assert!(fresh_body.contains("fresh90@example.com"));

    // Idempotent repeated call adds no duplicate receipt.
    let res2 = store.purge_and_compact_retention(90, "signer-90").unwrap();
    assert_eq!(res2.purged_count, 0);
    assert!(res2.receipts.is_empty());
}
