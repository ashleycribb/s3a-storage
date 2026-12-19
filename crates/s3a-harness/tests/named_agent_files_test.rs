use std::path::PathBuf;
use std::process::Command;

use s3a_engine::{verify_sealed_archive, MmapReader, QuerySieve};
use s3a_harness::{LocalStore, Store};
use s3a_pack_scholar::records::{
    AGENT_FLAG_ACTIVE, AGENT_FLAG_REQUIRES_HUMAN_GATE, AGENT_KIND_ORCHESTRATOR,
};
use s3a_pack_scholar::xapi::{hash_iri, SCHOLAR_OWL_ONTOLOGY_IRI, SCHOLAR_XAPI_PROFILE_IRI};
use s3a_pack_scholar::ScholarQueryExt;
use serde_json::json;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = uuid::Uuid::now_v7();
        let path = std::env::temp_dir().join(format!("{}_{}", prefix, unique));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_s3a-harness")
}

#[test]
fn test_agent_init_list_delete_and_empty_dir() {
    let guard = TempDirGuard::new("s3a_named_agent_list");
    let root = &guard.path;

    // 1. Empty agents/ directory -> agent list is empty (must not return seed_default_agents).
    std::fs::create_dir_all(root.join("agents")).unwrap();
    let empty_list = Command::new(harness_bin())
        .args(["agent", "list", "--root", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        empty_list.status.success(),
        "agent list on empty dir should succeed: {}",
        String::from_utf8_lossy(&empty_list.stderr)
    );
    let empty_stdout = String::from_utf8_lossy(&empty_list.stdout);
    assert!(
        !empty_stdout.contains("lab-assistant"),
        "agent list must not show seed name lab-assistant when agents/ is empty: {}",
        empty_stdout
    );

    // 2. Init ResearchAssistant and CitationChecker.
    let init_ra = Command::new(harness_bin())
        .args([
            "agent",
            "init",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
            "--profile",
            "scholar",
        ])
        .output()
        .unwrap();
    assert!(
        init_ra.status.success(),
        "agent init ResearchAssistant failed: {}",
        String::from_utf8_lossy(&init_ra.stderr)
    );

    let init_cc = Command::new(harness_bin())
        .args([
            "agent",
            "init",
            "CitationChecker",
            "--root",
            root.to_str().unwrap(),
            "--profile",
            "scholar",
        ])
        .output()
        .unwrap();
    assert!(
        init_cc.status.success(),
        "agent init CitationChecker failed: {}",
        String::from_utf8_lossy(&init_cc.stderr)
    );

    let ra_path = root.join("agents").join("ResearchAssistant.s3a");
    let cc_path = root.join("agents").join("CitationChecker.s3a");
    assert!(ra_path.exists(), "ResearchAssistant.s3a must exist");
    assert!(cc_path.exists(), "CitationChecker.s3a must exist");

    // Inspect Tile 18 AgentRegistryRecord from both files.
    let ra_reader = MmapReader::open(&ra_path).unwrap();
    let ra_sieve = QuerySieve::new(&ra_reader);
    let ra_agents = ra_sieve.query_agent_registry(None);
    assert_eq!(ra_agents.len(), 1);
    let ra_rec = ra_agents[0].0;
    assert_eq!(ra_rec.agent_id, hash_iri("ResearchAssistant"));
    assert_eq!(ra_rec.agent_kind, AGENT_KIND_ORCHESTRATOR);
    assert_eq!(
        ra_rec.flags,
        AGENT_FLAG_ACTIVE | AGENT_FLAG_REQUIRES_HUMAN_GATE
    );
    assert_eq!(
        ra_rec.xapi_profile_iri_hash,
        hash_iri(SCHOLAR_XAPI_PROFILE_IRI)
    );
    assert_eq!(
        ra_rec.owl_ontology_iri_hash,
        hash_iri(SCHOLAR_OWL_ONTOLOGY_IRI)
    );

    let cc_reader = MmapReader::open(&cc_path).unwrap();
    let cc_sieve = QuerySieve::new(&cc_reader);
    let cc_agents = cc_sieve.query_agent_registry(None);
    assert_eq!(cc_agents.len(), 1);
    let cc_rec = cc_agents[0].0;
    assert_eq!(cc_rec.agent_id, hash_iri("CitationChecker"));
    assert_ne!(ra_rec.agent_id, cc_rec.agent_id);
    drop(ra_reader);
    drop(cc_reader);

    // agent list shows both names.
    let both_list = Command::new(harness_bin())
        .args(["agent", "list", "--root", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(both_list.status.success());
    let both_stdout = String::from_utf8_lossy(&both_list.stdout);
    assert!(both_stdout.contains("ResearchAssistant"), "{}", both_stdout);
    assert!(both_stdout.contains("CitationChecker"), "{}", both_stdout);

    // 3. Delete CitationChecker.s3a -> agent list no longer shows CitationChecker.
    std::fs::remove_file(&cc_path).unwrap();
    let after_del = Command::new(harness_bin())
        .args(["agent", "list", "--root", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(after_del.status.success());
    let after_stdout = String::from_utf8_lossy(&after_del.stdout);
    assert!(
        after_stdout.contains("ResearchAssistant"),
        "{}",
        after_stdout
    );
    assert!(
        !after_stdout.contains("CitationChecker"),
        "Deleted agent must disappear from agent list: {}",
        after_stdout
    );
}

#[test]
fn test_agent_init_rejects_invalid_names_and_duplicates() {
    let guard = TempDirGuard::new("s3a_named_agent_invalid");
    let root = &guard.path;

    for bad in ["../escape", "foo/bar", "foo\\bar", "bad name", ".."] {
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "init",
                bad,
                "--root",
                root.to_str().unwrap(),
                "--profile",
                "scholar",
            ])
            .output()
            .unwrap();
        assert!(
            !out.status.success(),
            "agent init must reject invalid name '{}'",
            bad
        );
    }

    let first = Command::new(harness_bin())
        .args([
            "agent",
            "init",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
            "--profile",
            "scholar",
        ])
        .output()
        .unwrap();
    assert!(first.status.success());

    let ra_path = root.join("agents").join("ResearchAssistant.s3a");
    let before_id = {
        let reader = MmapReader::open(&ra_path).unwrap();
        QuerySieve::new(&reader).query_agent_registry(None)[0]
            .0
            .agent_id
    };

    let dup = Command::new(harness_bin())
        .args([
            "agent",
            "init",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
            "--profile",
            "scholar",
        ])
        .output()
        .unwrap();
    assert!(!dup.status.success(), "duplicate agent init must fail");

    let after_id = {
        let reader = MmapReader::open(&ra_path).unwrap();
        QuerySieve::new(&reader).query_agent_registry(None)[0]
            .0
            .agent_id
    };
    assert_eq!(before_id, after_id);
}

#[test]
fn test_named_agent_xapi_isolation_and_seal_verify() {
    let guard = TempDirGuard::new("s3a_named_agent_isolation");
    let root = &guard.path;

    for name in ["ResearchAssistant", "CitationChecker"] {
        let out = Command::new(harness_bin())
            .args([
                "agent",
                "init",
                name,
                "--root",
                root.to_str().unwrap(),
                "--profile",
                "scholar",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "init {} failed: {}",
            name,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Write human decision + AI trace into ResearchAssistant's .s3a via LocalStore::for_named_agent.
    let ra_store = LocalStore::for_named_agent(
        root,
        "ResearchAssistant",
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
    .unwrap();
    let cc_store = LocalStore::for_named_agent(
        root,
        "CitationChecker",
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
    .unwrap();

    let session_uuid = "11111111-2222-4333-8444-555555555555";
    let human_stmt = json!({
        "id": "aaaaaaaa-1111-4111-8111-111111111111",
        "actor": {
            "mbox": "mailto:dr.scholar@univ.edu",
            "name": "Dr. Scholar"
        },
        "verb": {
            "id": "https://ashecribb.dev/xapi/verbs/reviewed"
        },
        "object": {
            "id": "https://doi.org/10.1000/182",
            "objectType": "Activity"
        },
        "context": {
            "registration": session_uuid
        }
    });
    let ai_stmt = json!({
        "id": "bbbbbbbb-2222-4222-8222-222222222222",
        "actor": {
            "account": {
                "homePage": "https://s3a.dev/agents",
                "name": "ResearchAssistant"
            }
        },
        "verb": {
            "id": "https://ashecribb.dev/xapi/verbs/verified-claim"
        },
        "object": {
            "id": "https://doi.org/10.1000/182",
            "objectType": "Activity"
        },
        "context": {
            "registration": session_uuid,
            "extensions": {
                "https://ashecribb.dev/xapi/ext/human_cleared": true
            }
        }
    });

    ra_store.record_xapi_statement(&human_stmt).unwrap();
    ra_store.record_xapi_statement(&ai_stmt).unwrap();

    let ra_ctx = ra_store.get_session_context(session_uuid).unwrap();
    assert_eq!(ra_ctx["human_decisions_count"], 1);
    assert_eq!(ra_ctx["ai_traces_count"], 1);
    assert_eq!(ra_ctx["total_events"], 2);

    let cc_ctx = cc_store.get_session_context(session_uuid).unwrap();
    assert_eq!(
        cc_ctx["total_events"], 0,
        "ResearchAssistant writes must not leak into CitationChecker.s3a"
    );

    // Seal ResearchAssistant and verify with existing verify_sealed_archive path.
    let seal_out = Command::new(harness_bin())
        .args([
            "agent",
            "seal",
            "ResearchAssistant",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        seal_out.status.success(),
        "agent seal ResearchAssistant failed: {}",
        String::from_utf8_lossy(&seal_out.stderr)
    );

    let ra_path = root.join("agents").join("ResearchAssistant.s3a");
    let report = verify_sealed_archive(&ra_path, None).unwrap();
    assert!(
        report.is_sealed,
        "Sealed agent archive must pass verify_sealed_archive"
    );
}
