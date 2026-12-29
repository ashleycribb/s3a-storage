//! Regression tests ensuring retention crash injection is isolated from concurrent writers.

use super::*;
use crate::compactor_gates::fault_injection::ScopedCrashBeforeCommitGuard;
use crate::{MmapReader, TelemetryRecord, TileWriter};
use s3a_core::{HyperTileHeader, TileType, MARK_RETENTION_EXPIRED};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "s3a_ret_iso_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn now_ms_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn make_raw_tile(tile_type: u32, payload: &[u8]) -> HyperTileHeader {
    let mut h = HyperTileHeader::new(0, tile_type);
    h.record_count = 1;
    h.payload_bytes = payload.len() as u32;
    h.data_crc32 = crc32c::crc32c(payload);
    h
}

fn run_retention_isolation_scenario() {
    let dir = TempDirGuard::new("iso_child");
    let ret_path = dir.file("retention.s3a");
    let single_path = dir.file("concurrent_single.s3a");
    let batch_path = dir.file("concurrent_batch.s3a");

    let store = LrsStore::open_or_create(&ret_path).expect("open retention store");
    let stmt_json = serde_json::json!({
        "id": "88888888-8888-4888-8888-000000000001",
        "actor": {"mbox": "mailto:iso@example.com"},
        "verb": {"id": "http://adlnet.gov/expapi/verbs/experienced"},
        "object": {"id": "http://example.com/act/iso"}
    })
    .to_string();
    let stmt_id = store.store_statement(&stmt_json, &[]).expect("store stmt");

    // Backdate beyond 90 days so retention attempts to mark it expired.
    let hundred_days_ago = now_ms_u64() - (100 * 24 * 60 * 60 * 1000);
    {
        let mut stmts = store.statements.write().expect("lock statements");
        if let Some(entry) = stmts.get_mut(&stmt_id) {
            entry.index_record.stored_timestamp_ms = hundred_days_ago;
        }
    }

    let barrier_active = Arc::new(Barrier::new(3));
    let barrier_done = Arc::new(Barrier::new(3));

    let b_active_single = Arc::clone(&barrier_active);
    let b_done_single = Arc::clone(&barrier_done);
    let single_handle = std::thread::spawn(move || {
        let mut writer = TileWriter::create(&single_path).expect("create single archive");
        b_active_single.wait();

        let rec = TelemetryRecord::new(1_000, 7, 1, 42.5);
        let write_res = writer.write_hyper_tile(TileType::TELEMETRY, &[rec], Some(&[1_000]), None);
        drop(writer);

        b_done_single.wait();

        write_res
            .expect("concurrent single-tile write must succeed while retention crash is armed");
        let reader = MmapReader::open(&single_path).expect("open single archive");
        assert_eq!(reader.tile_count(), 1);
        let (_hdr, payload) = reader.get_tile(0).expect("read single tile");
        let records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].timestamp, 1_000);
    });

    let b_active_batch = Arc::clone(&barrier_active);
    let b_done_batch = Arc::clone(&barrier_done);
    let batch_handle = std::thread::spawn(move || {
        let mut writer = TileWriter::create(&batch_path).expect("create batch archive");
        b_active_batch.wait();

        let payload_a = b"batch-isolation-a".to_vec();
        let payload_b = b"batch-isolation-b".to_vec();
        let hdr_a = make_raw_tile(62_101, &payload_a);
        let hdr_b = make_raw_tile(62_102, &payload_b);
        let write_res = writer.write_raw_hyper_tile_batch(&[
            (&hdr_a, payload_a.as_slice()),
            (&hdr_b, payload_b.as_slice()),
        ]);
        drop(writer);

        b_done_batch.wait();

        write_res.expect("concurrent batch write must succeed while retention crash is armed");
        let reader = MmapReader::open(&batch_path).expect("open batch archive");
        assert_eq!(reader.tile_count(), 2);
        let (_ha, raw_a) = reader.get_tile(0).expect("read batch tile 0");
        let (_hb, raw_b) = reader.get_tile(1).expect("read batch tile 1");
        assert_eq!(raw_a, payload_a.as_slice());
        assert_eq!(raw_b, payload_b.as_slice());
    });

    let _crash = super::retention_051_tests::arm_retention_crash_injection(&store);
    barrier_active.wait();
    let ret_res = store.purge_and_compact_retention(90, "signer-iso");
    barrier_done.wait();
    drop(_crash);

    let err = ret_res.expect_err("retention must fail when crash injection is armed");
    let err_msg = err.to_string();
    assert!(
        err_msg.contains("Crash simulated") || err_msg.contains("Interrupted"),
        "expected Interrupted simulated crash error, got: {err_msg}"
    );
    assert!(!store.has_mark(&stmt_id, MARK_RETENTION_EXPIRED));
    let (_, body, _) = store.get_statement(stmt_id, false).expect("get stmt");
    assert!(body.contains("iso@example.com"));
    let all = store
        .query_statements(StatementFilter {
            limit: 100,
            ..Default::default()
        })
        .expect("query statements");
    assert!(
        !all.statements
            .iter()
            .any(|s| s.contains("S3A Retention Purge Daemon")),
        "no receipt may be emitted on mark failure"
    );

    single_handle.join().expect("single writer thread");
    batch_handle.join().expect("batch writer thread");
}

#[test]
fn retention_crash_injection_isolates_concurrent_single_and_batch_writes() {
    if std::env::var_os("S3A_RETENTION_CRASH_ISOLATION_CHILD").is_some() {
        run_retention_isolation_scenario();
        return;
    }

    let exe = std::env::current_exe().expect("current test binary");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("lrs_store::retention_crash_isolation_tests::retention_crash_injection_isolates_concurrent_single_and_batch_writes")
        .arg("--nocapture")
        .env("S3A_RETENTION_CRASH_ISOLATION_CHILD", "1")
        .output()
        .expect("spawn isolated subprocess");

    assert!(
        output.status.success(),
        "isolated subprocess failed (status={:?}):\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn scoped_crash_injection_cleared_after_panic() {
    let dir = TempDirGuard::new("panic_clear");
    let path = dir.file("panic_recovery.s3a");
    let mut writer = TileWriter::create(&path).expect("create archive");
    let uuid = writer.file_uuid();

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = ScopedCrashBeforeCommitGuard::new(uuid);
        panic!("simulated panic while scoped crash guard is held");
    }));
    assert!(panicked.is_err(), "catch_unwind must observe the panic");

    let rec = TelemetryRecord::new(2_000, 9, 1, 99.0);
    writer
        .write_hyper_tile(TileType::TELEMETRY, &[rec], Some(&[2_000]), None)
        .expect("write after panic must succeed because drop guard cleared scoped hook");
    drop(writer);

    let reader = MmapReader::open(&path).expect("open archive");
    assert_eq!(reader.tile_count(), 1);
    let (_hdr, payload) = reader.get_tile(0).expect("read tile");
    let records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].timestamp, 2_000);
}

#[test]
fn post_crash_same_writer_triggers_header_crc_mismatch() {
    let dir = TempDirGuard::new("crc_consequence");
    let path = dir.file("crc_consequence.s3a");
    let mut writer = TileWriter::create(&path).expect("create archive");
    let uuid = writer.file_uuid();

    let guard = ScopedCrashBeforeCommitGuard::new(uuid);
    let rec1 = TelemetryRecord::new(1_000, 1, 1, 10.0);
    let first_err = writer
        .write_hyper_tile(TileType::TELEMETRY, &[rec1], Some(&[1_000]), None)
        .expect_err("first write must fail with simulated crash");
    assert_eq!(first_err.kind(), io::ErrorKind::Interrupted);
    drop(guard);

    let rec2 = TelemetryRecord::new(2_000, 2, 1, 20.0);
    let second_err = writer
        .write_hyper_tile(TileType::TELEMETRY, &[rec2], Some(&[2_000]), None)
        .expect_err("second write on same writer must fail verification due to stale data_end");
    assert_eq!(second_err.kind(), io::ErrorKind::InvalidData);
    assert!(
        second_err
            .to_string()
            .contains("After-gate output tile header CRC mismatch on disk"),
        "unexpected error: {second_err}"
    );
}
