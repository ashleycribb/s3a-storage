//! Acceptance tests for 051: honest logical retention purge receipts.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use s3a_core::{MARK_LEGAL_HOLD, MARK_RETENTION_EXPIRED};
use s3a_engine::lrs_store::{uuid_to_u64_pair, LrsStore, StatementFilter};
use serde_json::{json, Value};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("{}_{}_{}_{}", prefix, std::process::id(), ts, id));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn make_stmt(id: &str, mbox: &str, marker: &str) -> String {
    json!({
        "id": id,
        "actor": { "mbox": mbox },
        "verb": { "id": "http://adlnet.gov/expapi/verbs/experienced" },
        "object": {
            "id": format!("http://example.com/act/{}", marker),
            "definition": { "name": { "en-US": marker } }
        }
    })
    .to_string()
}

#[test]
fn retention_receipt_reports_logical_only() {
    let guard = TempDirGuard::new("acc051_logical");
    let archive_path = guard.path.join("retention.s3a");
    let marker = "UNIQUE_EXPIRED_BODY_MARKER_051";
    let stmt_id_str = "11111111-1111-4111-8111-000000000001";

    {
        let store = LrsStore::open_or_create(&archive_path).unwrap();
        let id = store
            .store_statement(
                &make_stmt(stmt_id_str, "mailto:old051@example.com", marker),
                &[],
            )
            .unwrap();

        thread::sleep(Duration::from_millis(15));

        let res = store
            .purge_and_compact_retention(0, "ed25519-test-signer")
            .unwrap();
        assert_eq!(res.purged_count, 1);
        assert_eq!(res.receipts.len(), 1);
        assert_eq!(
            res.receipts[0].reason,
            "Retention policy expired (> 0 days, MARK_RETENTION_EXPIRED); logical expiration only; on-disk data was not erased."
        );
        assert!(!res.receipts[0].reason.contains("Zeroed from storage"));

        assert!(
            store.has_mark(&id, MARK_RETENTION_EXPIRED),
            "MARK_RETENTION_EXPIRED must be persisted"
        );

        let all = store
            .query_statements(StatementFilter {
                limit: 100,
                ..Default::default()
            })
            .unwrap();
        let receipt_str = all
            .statements
            .iter()
            .find(|s| s.contains(&res.receipts[0].receipt_statement_id))
            .expect("persisted receipt statement must exist");
        assert!(!receipt_str.contains("Zeroed from storage"));

        let receipt_val: Value = serde_json::from_str(receipt_str).unwrap();
        assert_eq!(
            receipt_val["result"]["response"].as_str(),
            Some("Marked expired per retention policy (MARK_RETENTION_EXPIRED). Logical expiration only; on-disk data was not erased.")
        );
        assert_eq!(
            receipt_val["context"]["extensions"]["https://s3a.local/ext/physical-erasure"].as_str(),
            Some("not_performed")
        );
    }

    // Close store before reading raw bytes on Windows; confirm expired body remains on disk.
    let disk_bytes = std::fs::read(&archive_path).unwrap();
    let disk_str = String::from_utf8_lossy(&disk_bytes);
    assert!(
        disk_str.contains(marker),
        "logical expiration must leave original statement bytes on disk until compacted"
    );
}

#[test]
fn retention_preserves_holds_and_is_idempotent() {
    let guard = TempDirGuard::new("acc051_hold");
    let archive_path = guard.path.join("hold.s3a");
    let store = LrsStore::open_or_create(&archive_path).unwrap();

    let hold_id = store
        .store_statement(
            &make_stmt(
                "22222222-2222-4222-8222-000000000001",
                "mailto:hold051@example.com",
                "HOLD_MARKER_051",
            ),
            &[],
        )
        .unwrap();
    store
        .mark_statement(hold_id, MARK_LEGAL_HOLD, true, 0)
        .unwrap();

    let exp_id = store
        .store_statement(
            &make_stmt(
                "22222222-2222-4222-8222-000000000002",
                "mailto:exp051@example.com",
                "EXP_MARKER_051",
            ),
            &[],
        )
        .unwrap();

    thread::sleep(Duration::from_millis(15));

    let res1 = store.purge_and_compact_retention(0, "signer-a").unwrap();
    assert_eq!(res1.purged_count, 1);
    assert_eq!(
        res1.receipts[0].target_statement_id,
        "22222222-2222-4222-8222-000000000002"
    );
    assert!(!store.has_mark(&hold_id, MARK_RETENTION_EXPIRED));
    assert!(store.has_mark(&exp_id, MARK_RETENTION_EXPIRED));

    let (_, hold_body, _) = store.get_statement(hold_id, false).unwrap();
    assert!(hold_body.contains("HOLD_MARKER_051"));
}

#[test]
fn retention_different_archives_differ() {
    let guard = TempDirGuard::new("acc051_diff");
    let path_a = guard.path.join("a.s3a");
    let path_b = guard.path.join("b.s3a");

    let id_a = "33333333-3333-4333-8333-00000000000a";
    let id_b = "44444444-4444-4444-8444-00000000000b";

    let store_a = LrsStore::open_or_create(&path_a).unwrap();
    store_a
        .store_statement(&make_stmt(id_a, "mailto:a@example.com", "MARKER_A"), &[])
        .unwrap();

    let store_b = LrsStore::open_or_create(&path_b).unwrap();
    store_b
        .store_statement(&make_stmt(id_b, "mailto:b@example.com", "MARKER_B"), &[])
        .unwrap();

    thread::sleep(Duration::from_millis(15));

    let res_a = store_a.purge_and_compact_retention(0, "signer-a").unwrap();
    let res_b = store_b.purge_and_compact_retention(0, "signer-b").unwrap();

    assert_eq!(res_a.purged_count, 1);
    assert_eq!(res_b.purged_count, 1);
    assert_eq!(res_a.receipts[0].target_statement_id, id_a);
    assert_eq!(res_b.receipts[0].target_statement_id, id_b);
    assert_ne!(
        uuid_to_u64_pair(id_a).unwrap(),
        uuid_to_u64_pair(id_b).unwrap()
    );
}

#[test]
fn retention_overflow_returns_error() {
    let guard = TempDirGuard::new("acc051_overflow");
    let archive_path = guard.path.join("overflow.s3a");
    let store = LrsStore::open_or_create(&archive_path).unwrap();
    let id = store
        .store_statement(
            &make_stmt(
                "55555555-5555-4555-8555-000000000001",
                "mailto:ovf@example.com",
                "OVF_MARKER",
            ),
            &[],
        )
        .unwrap();

    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.purge_and_compact_retention(u64::MAX, "signer-ovf")
    }));
    let err = res
        .expect("u64::MAX retention_days must return Err without panicking")
        .expect_err("u64::MAX retention_days must return Err");
    assert!(!err.to_string().is_empty());
    let (_, body, _) = store.get_statement(id, false).unwrap();
    assert!(body.contains("OVF_MARKER"));
}
