use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use s3a_core::ADDON_EDU;
use s3a_engine::{MmapReader, QuerySieve};
use s3a_harness::{parse_profile_id, profile_for, ProfileError, PROFILE_ID_SCHOLAR};
use s3a_pack_scholar::xapi::{hash_iri, SCHOLAR_OWL_ONTOLOGY_IRI, SCHOLAR_XAPI_PROFILE_IRI};
use s3a_pack_scholar::ScholarQueryExt;

static COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "s3a_026_profile_{}_{}_{}",
            label,
            std::process::id(),
            id
        ));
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

fn run_harness(args: &[&str]) -> std::process::Output {
    Command::new(harness_bin())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("failed to spawn s3a-harness")
}

fn combined_output(out: &std::process::Output) -> String {
    let mut s = String::from_utf8_lossy(&out.stderr).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stdout));
    s
}

fn assert_missing_profile(out: &std::process::Output) {
    assert!(
        !out.status.success(),
        "missing --profile must be a non-zero exit, got {:?}: {}",
        out.status.code(),
        combined_output(out)
    );
    let text = combined_output(out).to_ascii_lowercase();
    assert!(
        text.contains("profile")
            && (text.contains("required")
                || text.contains("missing")
                || text.contains("no default")
                || text.contains("no fallback")),
        "stderr/stdout must say --profile is required with no default, got: {}",
        combined_output(out)
    );
    assert!(
        !text.contains("mcp server ready"),
        "must not start the MCP server when --profile is missing: {}",
        combined_output(out)
    );
}

fn assert_unknown_profile(out: &std::process::Output, got: &str) {
    assert!(
        !out.status.success(),
        "unknown --profile {:?} must be a non-zero exit, got {:?}: {}",
        got,
        out.status.code(),
        combined_output(out)
    );
    let text = combined_output(out);
    assert!(
        text.contains(got),
        "unknown-profile error must echo the original input {:?}, got: {}",
        got,
        text
    );
    let lower = text.to_ascii_lowercase();
    assert!(
        lower.contains("unknown") || lower.contains("unrecognized") || lower.contains("invalid"),
        "error must identify the profile as unknown, got: {}",
        text
    );
    assert!(
        !lower.contains("mcp server ready"),
        "must not start the MCP server for an unknown profile: {}",
        text
    );
}

#[test]
fn case1_mcp_missing_profile_is_an_error_with_no_fallback() {
    assert_eq!(parse_profile_id(None), Err(ProfileError::Missing));
    assert_missing_profile(&run_harness(&["mcp"]));
    assert_missing_profile(&run_harness(&["mcp-server"]));
    assert_missing_profile(&run_harness(&["mcp", "--profile"]));
    assert_missing_profile(&run_harness(&["mcp", "--profile", ""]));
    assert_missing_profile(&run_harness(&["mcp", "--profile", "   "]));
}

#[test]
fn case2_mcp_unknown_or_aliased_names_are_rejected() {
    for got in [
        "Scholar",
        "SCHOLAR",
        "scholar ",
        " scholar",
        "default",
        "edu",
        "research",
        "admin-office",
        "office",
        "typo",
    ] {
        assert_unknown_profile(&run_harness(&["mcp", "--profile", got]), got);
    }
}

#[test]
fn case3_mcp_profile_scholar_starts() {
    let out = run_harness(&["mcp", "--profile", "scholar"]);
    let text = combined_output(&out);
    assert!(
        out.status.success(),
        "mcp --profile scholar must start (stdin closed): {}",
        text
    );
    assert!(
        text.to_ascii_lowercase().contains("mcp server ready")
            || text.to_ascii_lowercase().contains("configured"),
        "scholar MCP must actually start, got: {}",
        text
    );
}

// 029 owns stub MCP behaviour (stub profiles now start a core-only MCP server).

#[test]
fn case5_agent_init_missing_profile_is_an_error_and_writes_nothing() {
    let guard = TempDirGuard::new("init_missing");
    let root = guard.path.to_str().unwrap();
    let name = "NoProfileAgent";
    let out = run_harness(&["agent", "init", name, "--root", root]);
    assert_missing_profile(&out);
    assert!(
        !guard
            .path
            .join("agents")
            .join(format!("{name}.s3a"))
            .exists(),
        "agent init without --profile must not create a file"
    );

    let no_value = run_harness(&["agent", "init", name, "--root", root, "--profile"]);
    assert_missing_profile(&no_value);
}

#[test]
fn case6_agent_init_profile_scholar_uses_today_s_constants() {
    let guard = TempDirGuard::new("init_scholar");
    let root = guard.path.to_str().unwrap();
    let name = "ScholarAgent";
    let out = run_harness(
        [
            "agent",
            "init",
            name,
            "--root",
            root,
            "--profile",
            PROFILE_ID_SCHOLAR,
        ]
        .as_slice(),
    );
    assert!(
        out.status.success(),
        "agent init --profile scholar failed: {}",
        combined_output(&out)
    );

    let path = guard.path.join("agents").join(format!("{name}.s3a"));
    assert!(path.exists(), "scholar init must create {}", path.display());

    let reader = MmapReader::open(&path).unwrap();
    let sieve = QuerySieve::new(&reader);
    let records = sieve.query_agent_registry(None);
    assert_eq!(records.len(), 1);
    let rec = records[0].0;
    assert_eq!(
        rec.xapi_profile_iri_hash,
        hash_iri(SCHOLAR_XAPI_PROFILE_IRI)
    );
    assert_eq!(
        rec.owl_ontology_iri_hash,
        hash_iri(SCHOLAR_OWL_ONTOLOGY_IRI)
    );

    let profile = profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).unwrap());
    assert_eq!(profile.addon_mask(), ADDON_EDU);
    assert_eq!(
        profile.default_xapi_profile_iri(),
        Some(SCHOLAR_XAPI_PROFILE_IRI)
    );
}

#[test]
fn case7_agent_init_stub_profile_does_not_write_scholar_iris() {
    // Flagged 027 edit: once Tile 18 is a core tile, stub agent init must
    // succeed and write a file with no scholar IRIs, no ADDON_EDU, and zero
    // scholar tool bits (it used to fail closed because tile 18 required
    // ADDON_EDU).
    let guard = TempDirGuard::new("init_stub");
    let root = guard.path.to_str().unwrap();
    for (name, id) in [
        ("OfficeAgent", "admin_office"),
        ("BooksAgent", "bookkeeping"),
        ("MaintAgent", "maintenance"),
        ("ResellAgent", "reseller"),
    ] {
        let out = run_harness(&["agent", "init", name, "--root", root, "--profile", id]);
        let text = combined_output(&out);
        assert!(
            out.status.success(),
            "agent init --profile {id} must succeed once Tile 18 is core: {text}"
        );
        let path = guard.path.join("agents").join(format!("{name}.s3a"));
        assert!(
            path.exists(),
            "stub init for {id} must create a named agent file"
        );
        let reader = MmapReader::open(&path).unwrap();
        assert_eq!(
            reader.addon_mask() & ADDON_EDU,
            0,
            "stub file for {id} must not enable ADDON_EDU"
        );
        let rec = QuerySieve::new(&reader).query_agent_registry(None)[0].0;
        assert_eq!(rec.xapi_profile_iri_hash, 0);
        assert_eq!(rec.owl_ontology_iri_hash, 0);
        assert_eq!(rec.allowed_tool_mask, 0);
        assert_ne!(
            parse_profile_id(Some(id)),
            Err(ProfileError::Missing),
            "{id} is a known stub id, not Missing"
        );
    }
    assert!(
        !profile_for(parse_profile_id(Some("bookkeeping")).unwrap()).records_financial_data(),
        "bookkeeping stub still records nothing financial"
    );
}
