//! Prompt 034: a graph statement (TRAVERSE, NEIGHBORS, PATH) on an archive that does not exist
//! must return a typed error (`archive_not_found`). It must not return an empty answer, and it
//! must not create the file.
//!
//! Fail-first file. Do not edit it. It uses only API that exists on `main` (`execute_query`,
//! `S3AQLEngine::execute`, the public AST structs, `GraphIndex::build_from_file`,
//! `QlError::code`, `to_json`, `Display`), so it compiles before the fix and the refusals fail
//! at run time. Every path is absolute and built from `std::env::temp_dir()`; no case changes
//! the working directory.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::graph::GenericGraphEdge;
use s3a_engine::graph::{append_edges, GraphIndex};
use s3a_engine::ql::{
    execute_query, NeighborsStatement, PathStatement, QlError, QueryResult, S3AQLEngine,
    S3AStatement, TraverseStatement,
};
use s3a_engine::S3ACrudEngine;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("s3a_034_{}_{}_{}", label, std::process::id(), id))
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

fn edge(from: &str, to: &str) -> GenericGraphEdge {
    GenericGraphEdge::new(from, to, "cites", "{}", [1u8; 32], 1_700_000_000)
}

/// Archive with X -> Y -> Z.
fn write_alpha(path: &Path) {
    append_edges(path, &[edge("X", "Y"), edge("Y", "Z")]).unwrap();
}

fn escape_json(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The statements to run against `path`, as (label, query text).
fn graph_queries(path: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "TRAVERSE IN",
            format!("TRAVERSE FROM \"X\" DEPTH 2 IN \"{path}\""),
        ),
        (
            "TRAVERSE FROM",
            format!("TRAVERSE FROM \"X\" DEPTH 2 FROM \"{path}\""),
        ),
        (
            "TRAVERSE VIA",
            format!("TRAVERSE FROM \"X\" VIA \"cites\" DEPTH 2 IN \"{path}\""),
        ),
        ("NEIGHBORS FROM", format!("NEIGHBORS \"X\" FROM \"{path}\"")),
        ("NEIGHBORS IN", format!("NEIGHBORS \"X\" IN \"{path}\"")),
        ("PATH FROM", format!("PATH \"X\" TO \"Z\" FROM \"{path}\"")),
        (
            "PATH VIA",
            format!("PATH \"X\" TO \"Z\" VIA \"cites\" IN \"{path}\""),
        ),
        (
            "VERSION",
            format!("VERSION 1; NEIGHBORS \"X\" FROM \"{path}\""),
        ),
        (
            "PRAGMA",
            format!("PRAGMA VERSION 1; PATH \"X\" TO \"Z\" FROM \"{path}\";"),
        ),
    ]
}

fn expected_display(path: &str) -> String {
    format!("Archive not found: '{path}'")
}

fn expect_not_found(label: &str, query: &str, path: &str) -> QlError {
    match execute_query(query) {
        Ok(r) => panic!("[{label}] `{query}` names an archive that does not exist but returned Ok.\n  result: {r:?}"),
        Err(e) => {
            assert_eq!(e.code(), "archive_not_found", "[{label}] code for `{query}`: {e}");
            assert_eq!(e.to_string(), expected_display(path), "[{label}] Display for `{query}`");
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
// Case 1: every graph statement, with FROM and IN, with VIA, and with a version preamble, on
// an archive that does not exist is `archive_not_found` with the exact Display text.
#[test]
fn case1_every_graph_statement_on_a_missing_archive_is_archive_not_found() {
    let dir = TempDir::new("c1");
    let missing = q(&dir.file("nope.s3a"));
    for (label, query) in graph_queries(&missing) {
        expect_not_found(label, &query, &missing);
    }
}

// Case 2: refusing must not create anything: not the archive, not a sidecar, not a temp file.
#[test]
fn case2_a_refused_graph_statement_leaves_no_file_behind() {
    let dir = TempDir::new("c2");
    assert!(dir.entries().is_empty());
    let missing = q(&dir.file("nope.s3a"));
    for (label, query) in graph_queries(&missing) {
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
    for (label, query) in graph_queries(&missing) {
        expect_not_found(label, &query, &missing);
    }
    assert!(!parent.exists(), "the missing parent directory was created");
    assert!(dir.entries().is_empty());
}

// Case 4 (control): an archive that exists is read as before. One with edges answers; one with
// no edges (a real, empty archive) is an `Ok` empty answer, and so is a node that is not in a
// real archive. "Empty" is only the right answer when the archive is there.
#[test]
fn case4_control_existing_archives_still_answer_including_empty_ones() {
    let dir = TempDir::new("c4");
    let alpha = dir.file("alpha.s3a");
    write_alpha(&alpha);
    let a = q(&alpha);
    assert_eq!(
        nodes_of(execute_query(&format!("NEIGHBORS \"X\" FROM \"{a}\"")).unwrap()),
        vec!["Y"]
    );
    assert_eq!(
        nodes_of(execute_query(&format!("TRAVERSE FROM \"X\" DEPTH 3 IN \"{a}\"")).unwrap()),
        vec!["X", "Y", "Z"]
    );
    assert_eq!(
        nodes_of(execute_query(&format!("PATH \"X\" TO \"Z\" FROM \"{a}\"")).unwrap()),
        vec!["X", "Y", "Z"]
    );
    // A node that is not in a real archive: empty, not an error.
    assert!(
        nodes_of(execute_query(&format!("NEIGHBORS \"NOBODY\" FROM \"{a}\"")).unwrap()).is_empty()
    );
    // A real archive with no graph edges at all: empty, not an error.
    let empty = dir.file("empty.s3a");
    S3ACrudEngine::open_or_create(&empty).unwrap();
    assert!(empty.exists());
    let e = q(&empty);
    for (label, query) in graph_queries(&e) {
        let r = execute_query(&query);
        assert!(
            r.is_ok(),
            "[{label}] an existing empty archive must answer: {r:?}"
        );
    }
    assert!(nodes_of(execute_query(&format!("NEIGHBORS \"X\" FROM \"{e}\"")).unwrap()).is_empty());
}

// Case 5: the rule is in the executor, not only in the text parser. Statements built in code
// with `Some(missing)` are refused the same way and create nothing.
#[test]
fn case5_executor_refuses_statements_built_with_a_missing_path() {
    let dir = TempDir::new("c5");
    let missing = q(&dir.file("nope.s3a"));
    let stmts: [(&str, S3AStatement); 3] = [
        (
            "TRAVERSE",
            S3AStatement::Traverse(TraverseStatement {
                from_node: "X".into(),
                via_edge_type: None,
                depth: 2,
                archive_path: Some(missing.clone()),
                version: None,
            }),
        ),
        (
            "NEIGHBORS",
            S3AStatement::Neighbors(NeighborsStatement {
                node: "X".into(),
                archive_path: Some(missing.clone()),
                version: None,
            }),
        ),
        (
            "PATH",
            S3AStatement::Path(PathStatement {
                from_node: "X".into(),
                to_node: "Z".into(),
                via_edge_type: Some("cites".into()),
                archive_path: Some(missing.clone()),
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

// Case 6: the root cause. `GraphIndex::build_from_file` on a path that does not exist is an
// `io::ErrorKind::NotFound` error, not an empty index, and creates nothing.
#[test]
fn case6_build_from_file_reports_a_missing_file() {
    let dir = TempDir::new("c6");
    let missing = dir.file("nope.s3a");
    match GraphIndex::build_from_file(&missing) {
        Ok(_) => panic!("build_from_file returned an index for a file that does not exist"),
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "{e}"),
    }
    assert!(!missing.exists());
    assert!(dir.entries().is_empty());
    // And on a real archive it still builds.
    let alpha = dir.file("alpha.s3a");
    write_alpha(&alpha);
    assert!(GraphIndex::build_from_file(&alpha).is_ok());
}

// Case 7: error shape. `to_json()` has exactly `ok`, `code`, `message`, `path`; the path is
// JSON-escaped (a Windows path has backslashes); two different missing paths give different
// errors; `source()` is none.
#[test]
fn case7_error_shape_and_json_escaping() {
    let dir = TempDir::new("c7");
    // A path with a backslash in it on every platform: a separator on Windows, an ordinary
    // file-name character on Unix. It does not exist either way.
    let odd = q(&dir.file("back\\slash.s3a"));
    let other = q(&dir.file("other.s3a"));
    // The lexer has no escape sequences: a backslash in a string literal is a backslash.
    let e1 = expect_not_found("odd", &format!("NEIGHBORS \"X\" FROM \"{odd}\""), &odd);
    let e2 = expect_not_found(
        "other",
        &format!("NEIGHBORS \"X\" FROM \"{other}\""),
        &other,
    );

    let v: serde_json::Value = serde_json::from_str(&e1.to_json()).expect("to_json is valid JSON");
    let obj = v.as_object().unwrap();
    let mut keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
    keys.sort();
    assert_eq!(keys, vec!["code", "message", "ok", "path"], "{v}");
    assert_eq!(v["ok"], false);
    assert_eq!(v["code"], "archive_not_found");
    assert_eq!(
        v["path"],
        odd.as_str(),
        "the path is carried unchanged and escaped in the JSON text"
    );
    assert_eq!(v["message"], format!("Archive not found: {odd}"));
    assert!(
        e1.to_json().contains(&escape_json(&odd)),
        "JSON text must hold the escaped path: {}",
        e1.to_json()
    );
    assert_ne!(e1.to_json(), e2.to_json());
    assert!(std::error::Error::source(&e1).is_none());
    assert!(dir.entries().is_empty());
}

// Case 8 (control): the other errors keep their own codes. A file that exists but is not an
// archive is `io_error` (not `archive_not_found`); FETCH and SIFT on a missing file are still
// `io_error`; a graph statement without a path is still a parse error.
#[test]
fn case8_control_other_errors_keep_their_codes() {
    let dir = TempDir::new("c8");
    let junk = dir.file("junk.s3a");
    std::fs::write(&junk, b"this is not an archive").unwrap();
    let j = q(&junk);
    let e = execute_query(&format!("NEIGHBORS \"X\" FROM \"{j}\""))
        .expect_err("junk is not an archive");
    assert_eq!(e.code(), "io_error", "{e}");

    let missing = q(&dir.file("nope.s3a"));
    let f =
        execute_query(&format!("FETCH RECORD AT L0:T0:R0 FROM \"{missing}\"")).expect_err("fetch");
    assert_eq!(f.code(), "io_error", "{f}");
    let s = execute_query(&format!("SIFT TELEMETRY FROM \"{missing}\"")).expect_err("sift");
    assert_eq!(s.code(), "io_error", "{s}");

    // Parser: SIFT without FROM is an ordinary parse error with its own text.
    let p = execute_query("SIFT TELEMETRY").expect_err("sift without from");
    assert_eq!(p.code(), "parse_error", "{p}");
    assert!(!Path::new(&missing).exists());
}
