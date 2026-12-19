//! Prompt 038: `s3a_query` must not give an answer it cannot cite.
//!
//! Contract (JSON returned by `S3aQueryTool::execute`):
//!   answered:      {"status":"answered","query":Q,"count":N>=1,"results":[item,...]}
//!   cannot answer: {"status":"cannot_answer","reason":CODE,"detail":TEXT,"query":Q,"count":0,"results":[]}
//! Every item carries `source_record_id`, `content_hash` (sha256 hex of the record text), a
//! `pointer` to the original bytes ({archive, byte_offset, byte_length}; `archive` is relative to
//! the sandbox root, `/`-separated) and the cited `text`. Items come only from records that
//! `s3a_write` (or a hand-written file in the same entry format) put into a `.s3a` file in the
//! sandbox root or its `exports/` directory. Nothing is invented: no sample papers.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use s3a_harness::sandbox::Sandbox;
use s3a_harness::store::LocalStore;
use s3a_harness::tools::{S3aQueryTool, S3aWriteTool, Tool, ToolExecutionContext, ToolRegistry};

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

fn ctx() -> (ToolExecutionContext, TempDirGuard) {
    let tmp = TempDirGuard::new("s3a_cited_038");
    let sandbox = Sandbox::new(&tmp.path, false).expect("sandbox");
    let store = Arc::new(LocalStore::new(
        sandbox.default_db(),
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    ));
    let ctx = ToolExecutionContext {
        agent_id: "scholar_reviewer".to_string(),
        session_uuid: [0x1111_2222_3333_4444, 0x5555_6666_7777_8888],
        sandbox,
        store,
        grant_record: None,
    };
    (ctx, tmp)
}

fn sha(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// Write one record with the real write tool; returns the content hash it reports.
fn write(ctx: &ToolExecutionContext, archive: &str, target: &str, content: &str) -> String {
    let res = S3aWriteTool
        .execute(
            &json!({ "target": target, "content": content, "archive_name": archive }),
            ctx,
        )
        .expect("s3a_write");
    assert_eq!(res["status"], "committed");
    res["content_hash"].as_str().unwrap().to_string()
}

fn query(ctx: &ToolExecutionContext, args: Value) -> Value {
    S3aQueryTool.execute(&args, ctx).expect(
        "s3a_query must return Ok(..) with a structured answer, never an Err for 'cannot answer'",
    )
}

const REASONS: [&str; 4] = [
    "no_archive_mounted",
    "no_matching_records",
    "hash_mismatch",
    "no_citable_records",
];

fn resolve_pointer(ctx: &ToolExecutionContext, pointer: &Value) -> Vec<u8> {
    let rel = pointer["archive"].as_str().expect("pointer.archive");
    assert!(
        !rel.contains('\\'),
        "pointer.archive must use '/' separators: {rel}"
    );
    let mut p = ctx.sandbox.root().to_path_buf();
    for part in rel.split('/') {
        p.push(part);
    }
    let bytes =
        std::fs::read(&p).unwrap_or_else(|e| panic!("pointer.archive {rel} does not exist: {e}"));
    let off = pointer["byte_offset"]
        .as_u64()
        .expect("pointer.byte_offset") as usize;
    let len = pointer["byte_length"]
        .as_u64()
        .expect("pointer.byte_length") as usize;
    assert!(
        len > 0 && off + len <= bytes.len(),
        "pointer {pointer} is outside the file"
    );
    bytes[off..off + len].to_vec()
}

/// The whole contract, applied to every response in every case.
fn assert_contract(ctx: &ToolExecutionContext, v: &Value, query_text: &str) {
    assert_eq!(v["query"], query_text, "response must echo the query: {v}");
    match v["status"].as_str() {
        Some("cannot_answer") => {
            let reason = v["reason"]
                .as_str()
                .unwrap_or_else(|| panic!("cannot_answer needs a reason: {v}"));
            assert!(REASONS.contains(&reason), "unknown reason {reason:?}: {v}");
            assert!(
                v["detail"].as_str().is_some_and(|d| !d.trim().is_empty()),
                "cannot_answer needs a human-readable detail: {v}"
            );
            assert_eq!(
                v["results"],
                json!([]),
                "cannot_answer must carry no results: {v}"
            );
            assert_eq!(v["count"], 0, "{v}");
        }
        Some("answered") => {
            let items = v["results"]
                .as_array()
                .unwrap_or_else(|| panic!("answered needs results: {v}"));
            assert!(
                !items.is_empty(),
                "answered with no items must be cannot_answer: {v}"
            );
            assert_eq!(v["count"].as_u64(), Some(items.len() as u64), "{v}");
            let mut ids = std::collections::BTreeSet::new();
            for it in items {
                let id = it["source_record_id"]
                    .as_str()
                    .unwrap_or_else(|| panic!("item without source_record_id: {it}"));
                assert!(!id.trim().is_empty(), "empty source_record_id: {it}");
                assert!(
                    ids.insert(id.to_string()),
                    "duplicate source_record_id {id}"
                );
                let h = it["content_hash"]
                    .as_str()
                    .unwrap_or_else(|| panic!("item without content_hash: {it}"));
                assert!(
                    h.len() == 64
                        && h.chars()
                            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
                    "content_hash must be 64 lowercase hex chars: {h}"
                );
                let text = it["text"]
                    .as_str()
                    .unwrap_or_else(|| panic!("item without text: {it}"));
                assert_eq!(
                    h,
                    sha(text),
                    "content_hash must be the sha256 of the cited text: {it}"
                );
                assert!(it["pointer"].is_object(), "item without pointer: {it}");
                // the pointer must really lead back to the original bytes
                let original =
                    String::from_utf8(resolve_pointer(ctx, &it["pointer"])).expect("utf8 record");
                assert!(
                    original.contains(text),
                    "pointer {} does not contain the cited text",
                    it["pointer"]
                );
            }
        }
        other => panic!("status must be \"answered\" or \"cannot_answer\", got {other:?}: {v}"),
    }
}

#[test]
fn case1_no_archive_means_cannot_answer_and_no_invented_papers() {
    let (ctx, _t) = ctx();
    let v = query(&ctx, json!({ "query": "protein" }));
    assert_contract(&ctx, &v, "protein");
    assert_eq!(v["status"], "cannot_answer", "{v}");
    assert_eq!(v["reason"], "no_archive_mounted", "{v}");
    let text = v.to_string();
    assert!(
        !text.contains("10.1038") && !text.contains("10.1126") && !text.contains("\"doi\""),
        "the sample-paper table must be gone, got: {text}"
    );
}

#[test]
fn case2_written_records_are_answered_with_full_citations() {
    let (ctx, _t) = ctx();
    let h1 = write(
        &ctx,
        "evidence.s3a",
        "claim",
        "Structural convergence in AlphaFold models",
    );
    let _h2 = write(&ctx, "evidence.s3a", "note", "Unrelated note about tides");
    let v = query(&ctx, json!({ "query": "alphafold" })); // case-insensitive
    assert_contract(&ctx, &v, "alphafold");
    assert_eq!(v["status"], "answered", "{v}");
    assert_eq!(v["count"], 1, "{v}");
    let it = &v["results"][0];
    assert_eq!(it["text"], "Structural convergence in AlphaFold models");
    assert_eq!(
        it["content_hash"], h1,
        "hash must equal the one s3a_write reported"
    );
    assert_eq!(it["pointer"]["archive"], "exports/evidence.s3a");
    assert_eq!(it["target"], "claim");
}

#[test]
fn case3_records_in_the_sandbox_root_and_in_exports_both_count() {
    let (ctx, _t) = ctx();
    write(&ctx, "a.s3a", "note", "tide table for harbour A");
    let root_text = "tide table for harbour B";
    let line = format!(
        "[1700000000] target: note, hash: {}, content: {}\n",
        sha(root_text),
        root_text
    );
    std::fs::write(ctx.sandbox.root().join("b.s3a"), line).unwrap();
    let v = query(&ctx, json!({ "query": "tide table" }));
    assert_contract(&ctx, &v, "tide table");
    assert_eq!(v["status"], "answered", "{v}");
    assert_eq!(v["count"], 2, "{v}");
    let mut archives: Vec<String> = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["pointer"]["archive"].as_str().unwrap().to_string())
        .collect();
    archives.sort();
    assert_eq!(
        archives,
        vec!["b.s3a".to_string(), "exports/a.s3a".to_string()]
    );
}

#[test]
fn case4_limit_applies_to_cited_items() {
    let (ctx, _t) = ctx();
    for i in 0..4 {
        write(
            &ctx,
            "many.s3a",
            "note",
            &format!("observation {i} about kelp"),
        );
    }
    let v = query(&ctx, json!({ "query": "kelp", "limit": 2 }));
    assert_contract(&ctx, &v, "kelp");
    assert_eq!(v["status"], "answered", "{v}");
    assert_eq!(v["count"], 2, "{v}");
}

#[test]
fn case5_archives_but_no_match_means_cannot_answer() {
    let (ctx, _t) = ctx();
    write(&ctx, "evidence.s3a", "note", "only about tides");
    let v = query(&ctx, json!({ "query": "quasar" }));
    assert_contract(&ctx, &v, "quasar");
    assert_eq!(v["status"], "cannot_answer", "{v}");
    assert_eq!(v["reason"], "no_matching_records", "{v}");
}

#[test]
fn case6_a_record_whose_hash_does_not_verify_is_never_cited() {
    let (ctx, _t) = ctx();
    write(
        &ctx,
        "evidence.s3a",
        "claim",
        "genuine statement about plankton",
    );
    let path = ctx.sandbox.exports_dir().join("evidence.s3a");
    let tampered = std::fs::read_to_string(&path)
        .unwrap()
        .replace("genuine", "forged");
    std::fs::write(&path, tampered).unwrap();
    let v = query(&ctx, json!({ "query": "plankton" }));
    assert_contract(&ctx, &v, "plankton");
    assert_eq!(v["status"], "cannot_answer", "{v}");
    assert_eq!(v["reason"], "hash_mismatch", "{v}");
}

#[test]
fn case7_files_that_are_not_citable_records_are_never_answers() {
    let (ctx, _t) = ctx();
    std::fs::write(
        ctx.sandbox.root().join("junk.s3a"),
        [0xffu8, 0xfe, 0x00, 0x01, 0x02],
    )
    .unwrap();
    std::fs::write(
        ctx.sandbox.root().join("prose.s3a"),
        "plankton is mentioned here but this is not a record\n",
    )
    .unwrap();
    let v = query(&ctx, json!({ "query": "plankton" }));
    assert_contract(&ctx, &v, "plankton");
    assert_eq!(v["status"], "cannot_answer", "{v}");
    assert_eq!(v["reason"], "no_citable_records", "{v}");
    assert!(
        !v.to_string().contains("archive_count"),
        "the old 'archives mounted' summary is not an answer: {v}"
    );
}

#[test]
fn case8_multi_line_records_are_cited_whole() {
    let (ctx, _t) = ctx();
    let content = "first line about reefs\nsecond line with detail\nthird line";
    let h = write(&ctx, "multi.s3a", "note", content);
    write(&ctx, "multi.s3a", "note", "another record about reefs");
    let v = query(&ctx, json!({ "query": "second line" }));
    assert_contract(&ctx, &v, "second line");
    assert_eq!(v["status"], "answered", "{v}");
    assert_eq!(v["count"], 1, "{v}");
    assert_eq!(v["results"][0]["text"], content);
    assert_eq!(v["results"][0]["content_hash"], h);
}

#[test]
fn case9_year_filters_cannot_apply_to_records_and_say_so() {
    let (ctx, _t) = ctx();
    write(&ctx, "evidence.s3a", "claim", "AlphaFold convergence claim");
    let v = query(
        &ctx,
        json!({ "query": "AlphaFold", "min_year": 2020, "max_year": 2030 }),
    );
    assert_contract(&ctx, &v, "AlphaFold");
    assert_eq!(v["status"], "answered", "{v}");
    assert_eq!(
        v["unapplied_filters"],
        json!(["min_year", "max_year"]),
        "records carry no publication year, so the filters are not applied and the answer must say so: {v}"
    );
    let plain = query(&ctx, json!({ "query": "AlphaFold" }));
    assert!(
        plain.get("unapplied_filters").is_none(),
        "no filters given, none unapplied: {plain}"
    );
}

#[test]
fn case10_control_query_is_read_only_and_goes_through_the_registry() {
    let (ctx, _t) = ctx();
    write(&ctx, "evidence.s3a", "claim", "AlphaFold convergence claim");
    let path = ctx.sandbox.exports_dir().join("evidence.s3a");
    let before = std::fs::read(&path).unwrap();
    let registry = ToolRegistry::for_profile(s3a_harness::profile_for(
        s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
    ));
    assert_eq!(
        registry.side_effects("s3a_query"),
        Some(s3a_harness::permissions::SideEffects::ReadOnly)
    );
    let _ = query(&ctx, json!({ "query": "AlphaFold" }));
    let _ = query(&ctx, json!({ "query": "no such thing" }));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "s3a_query must not modify archives"
    );
}

#[test]
fn case11_limit_zero_is_an_invalid_argument_not_an_empty_answer() {
    let (ctx, _t) = ctx();
    write(&ctx, "evidence.s3a", "claim", "AlphaFold convergence claim");
    let err = S3aQueryTool
        .execute(&json!({ "query": "AlphaFold", "limit": 0 }), &ctx)
        .expect_err("limit 0 can never produce a cited answer");
    assert!(
        matches!(err, s3a_harness::tools::ToolError::InvalidArguments { ref tool, .. } if tool == "s3a_query"),
        "expected InvalidArguments for s3a_query, got {err:?}"
    );
}
