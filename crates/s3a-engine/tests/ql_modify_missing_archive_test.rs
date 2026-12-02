//! Prompt 035: DELETE and COMPACT must not create an archive that is not there. They return the
//! typed error `archive_not_found` and leave no file behind. INSERT is the one statement that
//! creates an archive, and it still does.
//!
//! Fail-first file. Do not edit it. It uses only API that exists on `main` (`execute_query`,
//! `S3AQLEngine::execute`, the public AST structs, `QlError::code`, `to_json`, `Display`), so it
//! compiles before the fix and the refusals fail at run time. Every path is absolute and built
//! from `std::env::temp_dir()`; no case changes the working directory.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_engine::ql::{
    execute_query, CompactStatement, DeleteStatement, QlError, QueryResult, S3AQLEngine,
    S3AStatement,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("s3a_035_{}_{}_{}", label, std::process::id(), id))
}

/// A fresh temp directory that is removed on drop. The archive paths used in the cases live
/// inside it, so "nothing was created" can be checked by listing the directory.
struct TempDir(PathBuf);
impl TempDir {
    fn new(label: &str) -> Self {
        let d = unique(label);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn entries(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn q(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Every DELETE clause order the parser accepts, plus preambles, plus COMPACT forms, against
/// `path`, as (label, query text, statement name).
fn modify_queries(path: &str) -> Vec<(&'static str, String)> {
    let d = |conds: &str| format!("DELETE TELEMETRY WHERE {conds} FROM \"{path}\"");
    vec![
        (
            "DELETE s-m-t",
            d("SENSOR_ID = 42 AND METRIC_ID = 99 AND TIME = 1000"),
        ),
        (
            "DELETE s-t-m",
            d("SENSOR_ID = 42 AND TIME = 1000 AND METRIC_ID = 99"),
        ),
        (
            "DELETE m-s-t",
            d("METRIC_ID = 99 AND SENSOR_ID = 42 AND TIME = 1000"),
        ),
        (
            "DELETE m-t-s",
            d("METRIC_ID = 99 AND TIME = 1000 AND SENSOR_ID = 42"),
        ),
        (
            "DELETE t-s-m",
            d("TIME = 1000 AND SENSOR_ID = 42 AND METRIC_ID = 99"),
        ),
        (
            "DELETE t-m-s",
            d("TIME = 1000 AND METRIC_ID = 99 AND SENSOR_ID = 42"),
        ),
        (
            "DELETE VERSION",
            format!(
                "VERSION 1; {}",
                d("SENSOR_ID = 42 AND METRIC_ID = 99 AND TIME = 1000")
            ),
        ),
        ("COMPACT", format!("COMPACT ARCHIVE \"{path}\"")),
        ("COMPACT ;", format!("COMPACT ARCHIVE \"{path}\";")),
        (
            "COMPACT PRAGMA",
            format!("PRAGMA VERSION 1; COMPACT ARCHIVE \"{path}\";"),
        ),
    ]
}

fn expected_display(path: &str) -> String {
    format!("Archive not found: '{path}'")
}

fn expect_not_found(label: &str, query: &str, path: &str) -> QlError {
    match execute_query(query) {
        Ok(r) => panic!(
            "[{label}] `{query}` names an archive that does not exist but returned Ok.\n  result: {r:?}"
        ),
        Err(e) => {
            assert_eq!(e.code(), "archive_not_found", "[{label}] code for `{query}`: {e}");
            assert_eq!(e.to_string(), expected_display(path), "[{label}] Display for `{query}`");
            e
        }
    }
}

fn insert(path: &str) -> QueryResult {
    execute_query(&format!(
        "INSERT TELEMETRY (1000, 42, 99, 123.45) INTO \"{path}\""
    ))
    .unwrap()
}

// ---------------------------------------------------------------------------------------
// Case 1: every DELETE and COMPACT form on an archive that does not exist is
// `archive_not_found` with the exact Display text.
#[test]
fn case1_delete_and_compact_on_a_missing_archive_are_archive_not_found() {
    let dir = TempDir::new("c1");
    let missing = q(&dir.file("nope.s3a"));
    for (label, query) in modify_queries(&missing) {
        expect_not_found(label, &query, &missing);
    }
}

// Case 2: refusing must not create anything: not the archive, not a sidecar, not a temp file.
// (Before the fix `open_or_create` writes a fresh archive header to the missing path.)
#[test]
fn case2_a_refused_delete_or_compact_leaves_no_file_behind() {
    let dir = TempDir::new("c2");
    assert!(dir.entries().is_empty());
    let missing = q(&dir.file("nope.s3a"));
    for (label, query) in modify_queries(&missing) {
        expect_not_found(label, &query, &missing);
        assert!(
            !Path::new(&missing).exists(),
            "[{label}] `{query}` created the archive it could not find"
        );
        assert!(
            dir.entries().is_empty(),
            "[{label}] `{query}` left files behind: {:?}",
            dir.entries()
        );
    }
}

// Case 3: a missing parent directory is the same error, and the parent is not created.
#[test]
fn case3_missing_parent_directory_is_archive_not_found_and_is_not_created() {
    let dir = TempDir::new("c3");
    let parent = dir.file("no_such_dir");
    let missing = q(&parent.join("a.s3a"));
    for (label, query) in modify_queries(&missing) {
        expect_not_found(label, &query, &missing);
    }
    assert!(!parent.exists(), "the missing parent directory was created");
    assert!(dir.entries().is_empty());
}

// Case 4: the rule is in the executor, not only in the text parser. Statements built in code
// with a missing path are refused the same way and create nothing.
#[test]
fn case4_executor_refuses_statements_built_with_a_missing_path() {
    let dir = TempDir::new("c4");
    let missing = q(&dir.file("nope.s3a"));
    let stmts: [(&str, S3AStatement); 2] = [
        (
            "DELETE",
            S3AStatement::Delete(DeleteStatement {
                sensor_id: 42,
                metric_id: 99,
                timestamp: 1000,
                from_path: missing.clone(),
                version: None,
            }),
        ),
        (
            "COMPACT",
            S3AStatement::Compact(CompactStatement {
                archive_path: missing.clone(),
                version: None,
            }),
        ),
    ];
    for (name, stmt) in stmts {
        match S3AQLEngine::execute(&stmt) {
            Ok(r) => panic!("{name} on a missing archive was executed: {r:?}"),
            Err(e) => {
                assert_eq!(e.code(), "archive_not_found", "{name}: {e}");
                assert_eq!(e.to_string(), expected_display(&missing), "{name}");
            }
        }
    }
    assert!(dir.entries().is_empty());
}

// Case 5 (control): INSERT is the statement that creates an archive, and it still does. On the
// archive it made, DELETE and COMPACT work: deleting a record that is there is `success: true`,
// deleting one that is not is `Ok` with `success: false` (not an error), COMPACT purges the
// tombstone. Must keep passing.
#[test]
fn case5_control_insert_still_creates_and_delete_compact_work_on_it() {
    let dir = TempDir::new("c5");
    let path = dir.file("made_by_insert.s3a");
    let p = q(&path);
    assert!(!path.exists());

    match insert(&p) {
        QueryResult::Inserted { .. } => {}
        other => panic!("INSERT must create the archive and return Inserted: {other:?}"),
    }
    assert!(path.exists(), "INSERT must still create a missing archive");

    let del = |t: u64| {
        execute_query(&format!(
            "DELETE TELEMETRY WHERE SENSOR_ID = 42 AND METRIC_ID = 99 AND TIME = {t} FROM \"{p}\""
        ))
    };
    match del(555).unwrap() {
        QueryResult::Deleted { success } => assert!(!success, "no such record: success false"),
        other => panic!("expected Deleted, got {other:?}"),
    }
    match del(1000).unwrap() {
        QueryResult::Deleted { success } => assert!(success, "the inserted record is deleted"),
        other => panic!("expected Deleted, got {other:?}"),
    }
    match execute_query(&format!("COMPACT ARCHIVE \"{p}\"")).unwrap() {
        QueryResult::Compacted { new_tile_count } => {
            assert_eq!(new_tile_count, 0, "the tombstoned record is purged")
        }
        other => panic!("expected Compacted, got {other:?}"),
    }
    // COMPACT on an existing archive with nothing to purge still works.
    match execute_query(&format!("COMPACT ARCHIVE \"{p}\"")).unwrap() {
        QueryResult::Compacted { .. } => {}
        other => panic!("expected Compacted, got {other:?}"),
    }
    assert_eq!(dir.entries(), vec!["made_by_insert.s3a".to_string()]);
}

// Case 6: a refused DELETE / COMPACT leaves no state behind. On a still-missing path they are
// refused; INSERT then creates the archive; and the same DELETE now finds the record.
#[test]
fn case6_a_refusal_leaves_no_state_and_insert_then_works() {
    let dir = TempDir::new("c6");
    let path = dir.file("later.s3a");
    let p = q(&path);
    let delete = format!(
        "DELETE TELEMETRY WHERE SENSOR_ID = 42 AND METRIC_ID = 99 AND TIME = 1000 FROM \"{p}\""
    );
    expect_not_found("delete before", &delete, &p);
    expect_not_found("compact before", &format!("COMPACT ARCHIVE \"{p}\""), &p);
    assert!(!path.exists());
    match insert(&p) {
        QueryResult::Inserted { .. } => {}
        other => panic!("expected Inserted, got {other:?}"),
    }
    match execute_query(&delete).unwrap() {
        QueryResult::Deleted { success } => assert!(success),
        other => panic!("expected Deleted, got {other:?}"),
    }
    assert_eq!(dir.entries(), vec!["later.s3a".to_string()]);
}

// Case 7: a file that exists but is empty (zero bytes) is not "missing". It must not be
// silently rewritten into an archive either: DELETE and COMPACT return an error and the file
// is still zero bytes. (Before the fix `open_or_create` writes an archive header into it.)
#[test]
fn case7_an_empty_existing_file_is_not_turned_into_an_archive() {
    let dir = TempDir::new("c7e");
    let empty = dir.file("empty.s3a");
    std::fs::write(&empty, b"").unwrap();
    let e = q(&empty);
    for (label, query) in modify_queries(&e) {
        match execute_query(&query) {
            Ok(r) => panic!("[{label}] `{query}` was accepted on an empty file: {r:?}"),
            Err(err) => assert_eq!(
                err.code(),
                "io_error",
                "[{label}] the file exists, so it is not `archive_not_found`: {err}"
            ),
        }
        assert_eq!(
            std::fs::metadata(&empty).unwrap().len(),
            0,
            "[{label}] `{query}` wrote into an existing empty file"
        );
    }
    assert_eq!(dir.entries(), vec!["empty.s3a".to_string()]);
}

// Case 8: error shape. `to_json()` has exactly `ok`, `code`, `message`, `path`; the path is
// JSON-escaped (a Windows path has backslashes); different missing paths give different
// errors; DELETE and COMPACT give the same error for the same path; `source()` is none.
#[test]
fn case8_error_shape_and_json_escaping() {
    let dir = TempDir::new("c8");
    // A path with a backslash in it on every platform: a separator on Windows, an ordinary
    // file-name character on Unix. It does not exist either way. The lexer has no escape
    // sequences: a backslash in a string literal is a backslash.
    let odd = q(&dir.file("back\\slash.s3a"));
    let other = q(&dir.file("other.s3a"));
    let del = format!(
        "DELETE TELEMETRY WHERE SENSOR_ID = 1 AND METRIC_ID = 2 AND TIME = 3 FROM \"{odd}\""
    );
    let e_del = expect_not_found("delete odd", &del, &odd);
    let e_cmp = expect_not_found("compact odd", &format!("COMPACT ARCHIVE \"{odd}\""), &odd);
    let e_other = expect_not_found(
        "compact other",
        &format!("COMPACT ARCHIVE \"{other}\""),
        &other,
    );

    let v: serde_json::Value = serde_json::from_str(&e_del.to_json()).expect("valid JSON");
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    keys.sort();
    assert_eq!(keys, vec!["code", "message", "ok", "path"], "{v}");
    assert_eq!(v["ok"], false);
    assert_eq!(v["code"], "archive_not_found");
    assert_eq!(v["path"], odd.as_str());
    assert_eq!(v["message"], format!("Archive not found: {odd}"));
    assert!(
        e_del.to_json().contains(&odd.replace('\\', "\\\\")),
        "JSON text must hold the escaped path: {}",
        e_del.to_json()
    );
    assert_eq!(e_del.to_json(), e_cmp.to_json());
    assert_ne!(e_del.to_json(), e_other.to_json());
    assert!(std::error::Error::source(&e_del).is_none());
    assert!(dir.entries().is_empty());
}
