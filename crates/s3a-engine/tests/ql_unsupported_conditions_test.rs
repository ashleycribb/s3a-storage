//! Prompt 032: the core S3A-QL SIFT executor must refuse a WHERE condition it does not
//! handle (`unsupported_condition`) instead of silently dropping it.
//!
//! Fail-first file. Do not edit it. It uses only API that exists on `main` (`execute_query`,
//! `QlError::code`, `QlError::to_json`, `Display`), so it compiles before the fix and
//! the refusals fail at run time, not at compile time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use s3a_engine::ql::{execute_query, register_pack_sift_handler, QlError, QueryResult, SiftDomain};
use s3a_engine::{EmbeddingRecord128, TelemetryRecord, TileType, TileWriter};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        Temp(std::env::temp_dir().join(format!(
            "s3a_032_{}_{}_{}.s3a",
            label,
            std::process::id(),
            id
        )))
    }
    fn q(&self) -> String {
        // Same quoting style as the existing ql_v1 and graph tests.
        self.0.to_string_lossy().into_owned()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Five telemetry records: (ts, sensor, metric).
/// 100:(1,10) 200:(1,11) 300:(2,10) 400:(2,11) 500:(3,10)
fn telemetry_archive(label: &str) -> Temp {
    let t = Temp::new(label);
    let recs = vec![
        TelemetryRecord::new(100, 1, 10, 1.0),
        TelemetryRecord::new(200, 1, 11, 2.0),
        TelemetryRecord::new(300, 2, 10, 3.0),
        TelemetryRecord::new(400, 2, 11, 4.0),
        TelemetryRecord::new(500, 3, 10, 5.0),
    ];
    let ts: Vec<u64> = recs.iter().map(|r| r.timestamp).collect();
    let mut w = TileWriter::create(&t.0).unwrap();
    w.write_hyper_tile(TileType::TELEMETRY, &recs, Some(&ts), None)
        .unwrap();
    t
}

/// Three embeddings: id 1 = [1,0,0] @1000, id 2 = [.7071,.7071,0] @2000, id 3 = [0,0,1] @3000.
fn embedding_archive(label: &str) -> Temp {
    let t = Temp::new(label);
    let mut v1 = [0.0f32; 128];
    v1[0] = 1.0;
    let mut v2 = [0.0f32; 128];
    v2[0] = std::f32::consts::FRAC_1_SQRT_2;
    v2[1] = std::f32::consts::FRAC_1_SQRT_2;
    let mut v3 = [0.0f32; 128];
    v3[2] = 1.0;
    let recs = vec![
        EmbeddingRecord128::new(1, 1000, v1),
        EmbeddingRecord128::new(2, 2000, v2),
        EmbeddingRecord128::new(3, 3000, v3),
    ];
    let ts = vec![1000u64, 2000, 3000];
    let mut w = TileWriter::create(&t.0).unwrap();
    w.write_hyper_tile(TileType::EMBEDDING, &recs, Some(&ts), None)
        .unwrap();
    t
}

fn telemetry_stamps(q: &str) -> Vec<u64> {
    match execute_query(q).unwrap_or_else(|e| panic!("query should succeed: {q}\n  got: {e}")) {
        QueryResult::TelemetryList(l) => l.iter().map(|(r, _)| r.timestamp).collect(),
        other => panic!("expected TelemetryList for {q}, got {other:?}"),
    }
}

fn embedding_ids(q: &str) -> Vec<u64> {
    match execute_query(q).unwrap_or_else(|e| panic!("query should succeed: {q}\n  got: {e}")) {
        QueryResult::EmbeddingList(l) => l.iter().map(|(r, _, _)| r.id).collect(),
        other => panic!("expected EmbeddingList for {q}, got {other:?}"),
    }
}

/// Run a query that must be refused as `unsupported_condition`. Returns the error.
fn refused(q: &str) -> QlError {
    match execute_query(q) {
        Ok(r) => panic!("query was accepted but a condition is unsupported: {q}\n  result: {r:?}"),
        Err(e) => {
            assert_eq!(
                e.code(),
                "unsupported_condition",
                "wrong error code for {q}: {e}"
            );
            e
        }
    }
}

fn json_of(e: &QlError) -> serde_json::Value {
    serde_json::from_str(&e.to_json()).unwrap_or_else(|x| panic!("to_json is not JSON: {x}"))
}

// Condition spellings, as a user would type them, with the name the error must report.
const ACTOR: (&str, &str) = ("ACTOR_ID = 7", "ACTOR_ID");
const VERB: (&str, &str) = ("VERB_ID = 7", "VERB_ID");
const BLOCK: (&str, &str) = ("BLOCK_HEIGHT BETWEEN 1 AND 2", "BLOCK_HEIGHT");
const LAT: (&str, &str) = ("LATITUDE BETWEEN 1.0 AND 2.0", "LATITUDE");
const LON: (&str, &str) = ("LONGITUDE BETWEEN 1.0 AND 2.0", "LONGITUDE");
const ELEV: (&str, &str) = ("ELEVATION BETWEEN 1.0 AND 2.0", "ELEVATION");
const SPATIAL: (&str, &str) = (
    "SPATIAL_BOX IN SIMPLEX(MIN [0.0, 0.0, 0.0], MAX [1.0, 1.0, 1.0])",
    "SPATIAL_BOX",
);
const SIM: (&str, &str) = (
    "SIMILARITY TO [1.0, 0.0, 0.0] USING COSINE THRESHOLD 0.5",
    "SIMILARITY",
);
const COMPOSE: (&str, &str) = (
    "COMPOSE SIMILARITY TO [1.0, 0.0, 0.0] WEIGHT 0.5",
    "COMPOSE",
);
const SENSOR: (&str, &str) = ("SENSOR_ID = 1", "SENSOR_ID");
const METRIC: (&str, &str) = ("METRIC_ID = 10", "METRIC_ID");

/// Conditions the telemetry executor does not handle.
const TELEMETRY_UNSUPPORTED: [(&str, &str); 9] =
    [ACTOR, VERB, BLOCK, LAT, LON, ELEV, SPATIAL, SIM, COMPOSE];
/// Conditions the embeddings executor does not handle.
const EMBEDDINGS_UNSUPPORTED: [(&str, &str); 9] =
    [SENSOR, METRIC, ACTOR, VERB, BLOCK, LAT, LON, ELEV, SPATIAL];

// ---------------------------------------------------------------------------------------
// Case 1: every unsupported condition on SIFT TELEMETRY is refused, alone.
#[test]
fn case1_telemetry_refuses_each_unsupported_condition() {
    let t = telemetry_archive("c1");
    for (cond, name) in TELEMETRY_UNSUPPORTED {
        let q = format!("SIFT TELEMETRY FROM \"{}\" WHERE {}", t.q(), cond);
        let e = refused(&q);
        let j = json_of(&e);
        assert_eq!(j["condition"], name, "condition name for: {cond}");
        assert_eq!(j["domain"], "telemetry", "domain for: {cond}");
    }
}

// Case 2: same for SIFT EMBEDDINGS.
#[test]
fn case2_embeddings_refuses_each_unsupported_condition() {
    let t = embedding_archive("c2");
    for (cond, name) in EMBEDDINGS_UNSUPPORTED {
        let q = format!("SIFT EMBEDDINGS FROM \"{}\" WHERE {}", t.q(), cond);
        let e = refused(&q);
        let j = json_of(&e);
        assert_eq!(j["condition"], name, "condition name for: {cond}");
        assert_eq!(j["domain"], "embeddings", "domain for: {cond}");
    }
}

// Case 3: an unsupported condition next to supported ones refuses the whole query. It must
// not return a partly filtered result. Position in the WHERE list does not matter.
#[test]
fn case3_unsupported_among_supported_refuses_whole_query() {
    let t = telemetry_archive("c3");
    let p = t.q();
    for q in [
        format!("SIFT TELEMETRY FROM \"{p}\" WHERE ACTOR_ID = 5 AND TIME BETWEEN 0 AND 9999 AND SENSOR_ID = 1"),
        format!("SIFT TELEMETRY FROM \"{p}\" WHERE TIME BETWEEN 0 AND 9999 AND ACTOR_ID = 5 AND SENSOR_ID = 1"),
        format!("SIFT TELEMETRY FROM \"{p}\" WHERE TIME BETWEEN 0 AND 9999 AND SENSOR_ID = 1 AND METRIC_ID = 10 AND ACTOR_ID = 5"),
    ] {
        let e = refused(&q);
        assert_eq!(json_of(&e)["condition"], "ACTOR_ID", "{q}");
    }
    let e = embedding_archive("c3e");
    let q = format!(
        "SIFT EMBEDDINGS FROM \"{}\" WHERE TIME BETWEEN 0 AND 9999 AND SENSOR_ID = 1",
        e.q()
    );
    assert_eq!(json_of(&refused(&q))["condition"], "SENSOR_ID");
}

// Case 4: with two unsupported conditions the FIRST one in query order is named, so
// different input gives different output.
#[test]
fn case4_first_unsupported_condition_in_query_order_is_reported() {
    let t = telemetry_archive("c4");
    let p = t.q();
    let a = refused(&format!(
        "SIFT TELEMETRY FROM \"{p}\" WHERE ACTOR_ID = 1 AND VERB_ID = 2"
    ));
    let b = refused(&format!(
        "SIFT TELEMETRY FROM \"{p}\" WHERE VERB_ID = 2 AND ACTOR_ID = 1"
    ));
    assert_eq!(json_of(&a)["condition"], "ACTOR_ID");
    assert_eq!(json_of(&b)["condition"], "VERB_ID");
    assert_ne!(a.to_json(), b.to_json());
    assert_ne!(a.to_string(), b.to_string());
    // Same condition, different domain: the domain field differs too.
    let e = embedding_archive("c4e");
    let c = refused(&format!(
        "SIFT EMBEDDINGS FROM \"{}\" WHERE ACTOR_ID = 1",
        e.q()
    ));
    assert_eq!(json_of(&c)["condition"], "ACTOR_ID");
    assert_eq!(json_of(&c)["domain"], "embeddings");
    assert_ne!(a.to_json(), c.to_json());
}

// Case 5: error shape follows the existing QL conventions (see ql_v1.rs for the others):
// stable snake_case `code()`, JSON with ok:false / code / message plus structured fields,
// and `Display` of the form "<Label>: <detail>".
#[test]
fn case5_error_shape_matches_ql_conventions() {
    let t = telemetry_archive("c5");
    let e = refused(&format!(
        "SIFT TELEMETRY FROM \"{}\" WHERE ACTOR_ID = 7",
        t.q()
    ));
    let j = json_of(&e);
    assert_eq!(j["ok"], false);
    assert_eq!(j["code"], "unsupported_condition");
    assert_eq!(
        j["message"],
        "SIFT telemetry does not support condition 'ACTOR_ID'"
    );
    assert_eq!(j["domain"], "telemetry");
    assert_eq!(j["condition"], "ACTOR_ID");
    assert_eq!(
        j.as_object().unwrap().len(),
        5,
        "no extra JSON members: {j}"
    );
    assert!(e
        .to_json()
        .starts_with(r#"{"ok":false,"code":"unsupported_condition","message":"#));
    assert_eq!(
        e.to_string(),
        "Unsupported condition: SIFT telemetry does not support condition 'ACTOR_ID'"
    );
    // Not one of the older codes.
    for old in [
        "parse_error",
        "pack_required",
        "addon_required",
        "unsupported_layout",
        "not_found",
        "io_error",
        "internal_error",
    ] {
        assert_ne!(e.code(), old);
    }
    // The existing codes are unchanged (control; same text as ql_v1.rs asserts).
    let parse = execute_query("SIFT NOT_A_DOMAIN FROM \"test.s3a\"").unwrap_err();
    assert_eq!(parse.code(), "parse_error");
    let pack = execute_query("SIFT KINEMATICS FROM \"non_existent.s3a\"").unwrap_err();
    assert_eq!(pack.code(), "pack_required");
}

// Case 6: the refusal comes from the query, not from the file. A missing archive and a
// valid archive give the same refusal; a supported query on the missing archive is still
// an ordinary io_error.
#[test]
fn case6_refusal_does_not_depend_on_the_file() {
    let t = telemetry_archive("c6");
    let missing = std::env::temp_dir().join(format!("s3a_032_missing_{}.s3a", std::process::id()));
    let missing_s = missing.to_string_lossy().into_owned();
    assert!(!Path::new(&missing).exists());
    let on_file = refused(&format!(
        "SIFT TELEMETRY FROM \"{}\" WHERE ACTOR_ID = 7",
        t.q()
    ));
    let on_missing = refused(&format!(
        "SIFT TELEMETRY FROM \"{missing_s}\" WHERE ACTOR_ID = 7"
    ));
    assert_eq!(on_file.to_json(), on_missing.to_json());
    let on_missing_emb = refused(&format!(
        "SIFT EMBEDDINGS FROM \"{missing_s}\" WHERE SENSOR_ID = 7"
    ));
    assert_eq!(json_of(&on_missing_emb)["condition"], "SENSOR_ID");
    // Control: a supported query on a missing file is an io_error, not a refusal.
    let io = execute_query(&format!(
        "SIFT TELEMETRY FROM \"{missing_s}\" WHERE SENSOR_ID = 1"
    ))
    .unwrap_err();
    assert_eq!(io.code(), "io_error");
    assert!(
        !missing.exists(),
        "a refused or failed read must not create the file"
    );
}

// Case 7: LIMIT is not a condition. An unsupported condition is refused with or without it.
#[test]
fn case7_limit_does_not_hide_an_unsupported_condition() {
    let t = telemetry_archive("c7");
    let q = format!(
        "SIFT TELEMETRY FROM \"{}\" WHERE VERB_ID = 3 LIMIT 2",
        t.q()
    );
    assert_eq!(json_of(&refused(&q))["condition"], "VERB_ID");
    let q0 = format!(
        "SIFT TELEMETRY FROM \"{}\" WHERE ACTOR_ID = 3 LIMIT 0",
        t.q()
    );
    assert_eq!(json_of(&refused(&q0))["condition"], "ACTOR_ID");
}

// Case 8 (control): the supported conditions still work and still filter. Different
// conditions give different records, so the refusal above is not a blanket "no".
#[test]
fn case8_control_supported_telemetry_conditions_still_filter() {
    let t = telemetry_archive("c8");
    let p = t.q();
    let all = telemetry_stamps(&format!("SIFT TELEMETRY FROM \"{p}\""));
    assert_eq!(all, vec![100, 200, 300, 400, 500]);
    assert_eq!(
        telemetry_stamps(&format!("SIFT TELEMETRY FROM \"{p}\" WHERE SENSOR_ID = 1")),
        vec![100, 200]
    );
    assert_eq!(
        telemetry_stamps(&format!("SIFT TELEMETRY FROM \"{p}\" WHERE SENSOR_ID = 2")),
        vec![300, 400]
    );
    assert_eq!(
        telemetry_stamps(&format!("SIFT TELEMETRY FROM \"{p}\" WHERE METRIC_ID = 10")),
        vec![100, 300, 500]
    );
    assert_eq!(
        telemetry_stamps(&format!(
            "SIFT TELEMETRY FROM \"{p}\" WHERE TIME BETWEEN 150 AND 450"
        )),
        vec![200, 300, 400]
    );
    assert_eq!(
        telemetry_stamps(&format!(
            "SIFT TELEMETRY FROM \"{p}\" WHERE TIME BETWEEN 0 AND 9999 AND SENSOR_ID = 2 AND METRIC_ID = 11"
        )),
        vec![400]
    );
    assert_eq!(
        telemetry_stamps(&format!(
            "SIFT TELEMETRY FROM \"{p}\" WHERE METRIC_ID = 10 LIMIT 2"
        )),
        vec![100, 300]
    );
}

// Case 9 (control): the supported embeddings conditions still work and different input
// gives different output.
#[test]
fn case9_control_supported_embedding_conditions_still_work() {
    let t = embedding_archive("c9");
    let p = t.q();
    assert_eq!(
        embedding_ids(&format!(
            "SIFT EMBEDDINGS FROM \"{p}\" WHERE SIMILARITY TO [1.0, 0.0, 0.0] USING COSINE THRESHOLD 0.9"
        )),
        vec![1]
    );
    assert_eq!(
        embedding_ids(&format!(
            "SIFT EMBEDDINGS FROM \"{p}\" WHERE SIMILARITY TO [0.0, 0.0, 1.0] USING COSINE THRESHOLD 0.9"
        )),
        vec![3]
    );
    assert_eq!(
        embedding_ids(&format!(
            "SIFT EMBEDDINGS FROM \"{p}\" WHERE TIME BETWEEN 1500 AND 4000 AND SIMILARITY TO [1.0, 0.0, 0.0] USING COSINE THRESHOLD 0.0"
        )),
        vec![2, 3]
    );
    let ranked = embedding_ids(&format!(
        "SIFT EMBEDDINGS FROM \"{p}\" WHERE TIME BETWEEN 500 AND 4000 COMPOSE SIMILARITY TO [1.0, 0.0, 0.0] WEIGHT 0.6 AND SPATIAL_PROXIMITY [1.0, 0.0, 0.0] WEIGHT 0.3 AND DECAY HALFLIFE 1000 WEIGHT 0.1 LIMIT 2;"
    ));
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0], 1);
}

// Case 10 (frozen control): pack domains are not touched. With no handler registered the
// answer is still pack_required, whatever the condition. With a handler registered the
// handler still receives the condition list unchanged (here ACTOR_ID on GIS_MESH, which
// the engine does not judge).
#[test]
fn case10_pack_domains_are_unchanged() {
    let pr = execute_query("SIFT KINEMATICS FROM \"nowhere.s3a\" WHERE SENSOR_ID = 1").unwrap_err();
    assert_eq!(pr.code(), "pack_required");

    register_pack_sift_handler(
        SiftDomain::GisMesh,
        Arc::new(|sift| {
            Ok(QueryResult::PackData {
                domain: sift.domain,
                count: sift.conditions.len(),
                summary: format!("{:?}", sift.conditions),
                json_payload: None,
            })
        }),
    );
    match execute_query("SIFT GIS_MESH FROM \"nowhere.s3a\" WHERE ACTOR_ID = 9 AND VERB_ID = 4")
        .expect("a registered pack handler must still receive the statement")
    {
        QueryResult::PackData { count, summary, .. } => {
            assert_eq!(count, 2);
            assert!(summary.contains("ActorId(9)") && summary.contains("VerbId(4)"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

// Case 11 (control): statements other than SIFT are unaffected. FETCH, INSERT, DELETE
// and COMPACT run as before.
#[test]
fn case11_other_statements_are_unaffected() {
    let t = Temp::new("c11");
    let p = t.q();
    execute_query(&format!("INSERT TELEMETRY (1000, 4, 9, 1.5) INTO \"{p}\"")).unwrap();
    match execute_query(&format!("FETCH RECORD AT L0:T0:R0 FROM \"{p}\"")).unwrap() {
        QueryResult::Telemetry(r) => assert_eq!((r.sensor_id, r.metric_id), (4, 9)),
        other => panic!("unexpected {other:?}"),
    }
    match execute_query(&format!(
        "DELETE TELEMETRY WHERE SENSOR_ID = 4 AND METRIC_ID = 9 AND TIME = 1000 FROM \"{p}\""
    ))
    .unwrap()
    {
        QueryResult::Deleted { success } => assert!(success),
        other => panic!("unexpected {other:?}"),
    }
    match execute_query(&format!("COMPACT ARCHIVE \"{p}\"")).unwrap() {
        QueryResult::Compacted { .. } => {}
        other => panic!("unexpected {other:?}"),
    }
}
