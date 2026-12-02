//! Prompt 033: TRAVERSE, NEIGHBORS and PATH must be given an archive path. A missing path is
//! an error. The executor must not quietly open `my.s3a` (or any other file) instead.
//!
//! Fail-first file. Do not edit it. It uses only API that exists on `main`
//! (`execute_query`, `S3AQLEngine::execute`, the public AST structs, `QlError::code`,
//! `QlError::to_json`, `Display`), so it compiles before the fix and the refusals fail at
//! run time.
//!
//! Several cases change the process working directory. They share one lock (`CWD_LOCK`) and
//! restore the directory before the temp folder is removed (needed on Windows). Every other
//! path in this file is absolute.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use s3a_core::graph::GenericGraphEdge;
use s3a_engine::graph::append_edges;
use s3a_engine::ql::{
    execute_query, NeighborsStatement, PathStatement, QlError, QueryResult, S3AQLEngine,
    S3AStatement, TraverseStatement,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);
static CWD_LOCK: Mutex<()> = Mutex::new(());

fn unique(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("s3a_033_{}_{}_{}", label, std::process::id(), id))
}

/// A temp directory that becomes the working directory while the guard lives.
struct CwdGuard {
    _lock: MutexGuard<'static, ()>,
    old: PathBuf,
    dir: PathBuf,
}
impl CwdGuard {
    fn enter(label: &str) -> Self {
        let lock = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::env::current_dir().unwrap();
        let dir = unique(label);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_current_dir(&dir).unwrap();
        CwdGuard {
            _lock: lock,
            old,
            dir,
        }
    }
}
impl Drop for CwdGuard {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.old);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn edge(from: &str, to: &str) -> GenericGraphEdge {
    GenericGraphEdge::new(from, to, "cites", "{}", [1u8; 32], 1_700_000_000)
}

/// Archive "ALPHA": X -> Y -> Z.
fn write_alpha(path: &Path) {
    append_edges(path, &[edge("X", "Y"), edge("Y", "Z")]).unwrap();
}
/// Archive "BETA": X -> Q only.
fn write_beta(path: &Path) {
    append_edges(path, &[edge("X", "Q")]).unwrap();
}

struct TempFile(PathBuf);
impl TempFile {
    fn new(label: &str) -> Self {
        TempFile(unique(label).with_extension("s3a"))
    }
    fn q(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

// The three statements, each as (statement name, keyword the message must point to, text
// without a path, text with an explicit path placeholder).
const NO_PATH: [(&str, &str, &str); 7] = [
    ("TRAVERSE", "IN", "TRAVERSE FROM \"X\" DEPTH 2"),
    (
        "TRAVERSE",
        "IN",
        "TRAVERSE FROM \"X\" VIA \"cites\" DEPTH 2",
    ),
    ("NEIGHBORS", "FROM", "NEIGHBORS \"X\""),
    ("PATH", "FROM", "PATH \"X\" TO \"Z\""),
    ("PATH", "FROM", "PATH \"X\" TO \"Z\" VIA \"cites\""),
    ("PATH", "FROM", "VERSION 1; PATH \"X\" TO \"Z\""),
    ("NEIGHBORS", "FROM", "PRAGMA VERSION 1; NEIGHBORS \"X\";"),
];

fn expected_message(stmt: &str, kw: &str) -> String {
    format!("Missing archive path in {stmt} statement: expected {kw} \"<archive>\"")
}

fn expect_missing_path(q: &str, stmt: &str, kw: &str) -> QlError {
    match execute_query(q) {
        Ok(r) => panic!("`{q}` has no archive path but was accepted.\n  result: {r:?}"),
        Err(e) => {
            assert_eq!(e.code(), "parse_error", "code for `{q}`: {e}");
            assert_eq!(
                e.to_string(),
                format!(
                    "Parse error at line 0, col 0: {}",
                    expected_message(stmt, kw)
                ),
                "message for `{q}`"
            );
            e
        }
    }
}

fn nodes_of(r: QueryResult) -> Vec<String> {
    match r {
        QueryResult::GraphNeighbors { neighbors, .. } => {
            let mut v: Vec<String> = neighbors.into_iter().map(|e| e.to).collect();
            v.sort();
            v
        }
        QueryResult::GraphTraverse { visited_nodes, .. } => visited_nodes,
        QueryResult::GraphPath { nodes, found, .. } => {
            assert!(found || nodes.is_empty());
            nodes
        }
        other => panic!("not a graph result: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------------
// Case 1: no path is an error with the exact existing-style message, in an empty working
// directory (so nothing named `my.s3a` exists to satisfy the old default).
#[test]
fn case1_missing_path_is_an_error_for_every_graph_statement() {
    let _cwd = CwdGuard::enter("c1");
    assert!(!Path::new("my.s3a").exists());
    for (stmt, kw, q) in NO_PATH {
        expect_missing_path(q, stmt, kw);
    }
}

// Case 2: with a real `my.s3a` in the working directory the answer is still an error. The
// executor must not read the decoy. A single other `.s3a` file in the directory is not
// picked up either.
#[test]
fn case2_a_my_s3a_in_the_working_directory_is_not_a_default() {
    let _cwd = CwdGuard::enter("c2");
    write_alpha(Path::new("my.s3a"));
    // Sanity: the decoy holds the data these queries would return under the old default.
    assert!(Path::new("my.s3a").exists());
    for (stmt, kw, q) in NO_PATH {
        expect_missing_path(q, stmt, kw);
    }
    std::fs::rename("my.s3a", "only_one.s3a").unwrap();
    for (stmt, kw, q) in NO_PATH {
        expect_missing_path(q, stmt, kw);
    }
}

// Case 3: the refusal comes from the statement, so the same statement WITH a path works and
// the two answers differ. Also `my.s3a` written out explicitly is an ordinary path.
#[test]
fn case3_same_query_with_and_without_path_differ() {
    let _cwd = CwdGuard::enter("c3");
    write_alpha(Path::new("my.s3a"));
    let without = execute_query("NEIGHBORS \"X\"");
    assert!(without.is_err(), "no path must be an error: {without:?}");
    let with = execute_query("NEIGHBORS \"X\" FROM \"my.s3a\"").unwrap();
    assert_eq!(nodes_of(with), vec!["Y".to_string()]);
    let t = execute_query("TRAVERSE FROM \"X\" DEPTH 2 IN \"my.s3a\"").unwrap();
    assert_eq!(nodes_of(t), vec!["X", "Y", "Z"]);
    let p = execute_query("PATH \"X\" TO \"Z\" FROM \"my.s3a\"").unwrap();
    assert_eq!(nodes_of(p), vec!["X", "Y", "Z"]);
}

// Case 4 (control): an explicit absolute path is used as given, and two different archives
// give different answers for otherwise identical text. Both FROM and IN are accepted for
// TRAVERSE and for NEIGHBORS and PATH, as today.
#[test]
fn case4_control_explicit_paths_are_used_as_given() {
    let a = TempFile::new("alpha");
    let b = TempFile::new("beta");
    write_alpha(&a.0);
    write_beta(&b.0);
    let (pa, pb) = (a.q(), b.q());

    let na = nodes_of(execute_query(&format!("NEIGHBORS \"X\" FROM \"{pa}\"")).unwrap());
    let nb = nodes_of(execute_query(&format!("NEIGHBORS \"X\" FROM \"{pb}\"")).unwrap());
    assert_eq!(na, vec!["Y"]);
    assert_eq!(nb, vec!["Q"]);

    let ta = nodes_of(execute_query(&format!("TRAVERSE FROM \"X\" DEPTH 3 IN \"{pa}\"")).unwrap());
    let tb =
        nodes_of(execute_query(&format!("TRAVERSE FROM \"X\" DEPTH 3 FROM \"{pb}\"")).unwrap());
    assert_eq!(ta, vec!["X", "Y", "Z"]);
    assert_eq!(tb, vec!["X", "Q"]);

    let ra = nodes_of(
        execute_query(&format!("PATH \"X\" TO \"Z\" VIA \"cites\" FROM \"{pa}\"")).unwrap(),
    );
    let rb = nodes_of(execute_query(&format!("PATH \"X\" TO \"Z\" IN \"{pb}\"")).unwrap());
    assert_eq!(ra, vec!["X", "Y", "Z"]);
    assert!(rb.is_empty(), "no path from X to Z in BETA");
}

// Case 5: the rule lives in the executor, not only in the text parser. A statement built in
// code with `archive_path: None` is refused the same way; with `Some(path)` it runs.
#[test]
fn case5_executor_refuses_a_statement_built_without_a_path() {
    let _cwd = CwdGuard::enter("c5");
    write_alpha(Path::new("my.s3a")); // decoy: must not be read
    let cases: [(&str, &str, S3AStatement); 3] = [
        (
            "TRAVERSE",
            "IN",
            S3AStatement::Traverse(TraverseStatement {
                from_node: "X".into(),
                via_edge_type: None,
                depth: 2,
                archive_path: None,
                version: None,
            }),
        ),
        (
            "NEIGHBORS",
            "FROM",
            S3AStatement::Neighbors(NeighborsStatement {
                node: "X".into(),
                archive_path: None,
                version: None,
            }),
        ),
        (
            "PATH",
            "FROM",
            S3AStatement::Path(PathStatement {
                from_node: "X".into(),
                to_node: "Z".into(),
                via_edge_type: None,
                archive_path: None,
                version: None,
            }),
        ),
    ];
    for (name, kw, stmt) in cases {
        match S3AQLEngine::execute(&stmt) {
            Ok(r) => panic!("{name} without a path was executed: {r:?}"),
            Err(e) => {
                assert_eq!(e.code(), "parse_error");
                assert!(
                    e.to_string().ends_with(&expected_message(name, kw)),
                    "{name}: {e}"
                );
            }
        }
    }
    // The same NEIGHBORS statement with a path set works.
    let ok = S3AQLEngine::execute(&S3AStatement::Neighbors(NeighborsStatement {
        node: "X".into(),
        archive_path: Some("my.s3a".into()),
        version: None,
    }))
    .unwrap();
    assert_eq!(nodes_of(ok), vec!["Y"]);
}

// Case 6: error shape follows the existing QL conventions for a missing clause (compare
// "Missing SENSOR_ID in DELETE clause"): `parse_error`, line 0, col 0, JSON with exactly
// ok / code / message / line / col.
#[test]
fn case6_error_json_matches_existing_parse_error_shape() {
    let _cwd = CwdGuard::enter("c6");
    let e = expect_missing_path("TRAVERSE FROM \"X\" DEPTH 2", "TRAVERSE", "IN");
    let j: serde_json::Value = serde_json::from_str(&e.to_json()).expect("to_json is JSON");
    assert_eq!(j["ok"], false);
    assert_eq!(j["code"], "parse_error");
    assert_eq!(
        j["message"],
        "Missing archive path in TRAVERSE statement: expected IN \"<archive>\""
    );
    assert_eq!(j["line"], 0);
    assert_eq!(j["col"], 0);
    assert_eq!(j.as_object().unwrap().len(), 5, "no extra members: {j}");
    // Different statement, different message.
    let n = expect_missing_path("NEIGHBORS \"X\"", "NEIGHBORS", "FROM");
    assert_ne!(e.to_json(), n.to_json());
}

// Case 7 (control): the error is unchanged for things that are not this bug. An explicit
// path to a file that is not an S3A archive is still an I/O error, and SIFT / FETCH without
// FROM are still ordinary parse errors with their own messages.
#[test]
fn case7_control_other_errors_are_unchanged() {
    let _cwd = CwdGuard::enter("c7");
    std::fs::write("not_an_archive.s3a", b"this is not an s3a archive").unwrap();
    let e = execute_query("NEIGHBORS \"X\" FROM \"not_an_archive.s3a\"").unwrap_err();
    assert_eq!(e.code(), "io_error");

    for q in [
        "SIFT TELEMETRY WHERE SENSOR_ID = 1",
        "FETCH RECORD AT L0:T0:R0",
    ] {
        let e = execute_query(q).unwrap_err();
        assert_eq!(e.code(), "parse_error", "{q}");
        assert!(!e.to_string().contains("Missing archive path"), "{q}: {e}");
    }
}
