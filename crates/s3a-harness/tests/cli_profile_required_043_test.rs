//! Prompt 043 acceptance tests: every CLI command that builds a store
//! (`run`, `resume`, `doctor`, `eval`) requires an explicit `--profile`,
//! checked before any other work. No default, no fallback.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/cli_profile_required_043_test.rs`.

use std::path::PathBuf;
use std::process::{Command, Stdio};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("s3a_043_cli_{}_{}_{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn harness(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_s3a-harness"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn s3a-harness");
    let mut s = String::from_utf8_lossy(&out.stderr).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stdout));
    (out.status.success(), s)
}

/// Each command with arguments that are otherwise complete enough to get
/// past argument parsing. `ROOT` is replaced by a fresh, not-yet-created
/// directory.
fn commands() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "run",
            vec!["run", "--root", "ROOT", "--mock", "--goal", "g"],
        ),
        ("resume", vec!["resume", "run-043", "--root", "ROOT"]),
        (
            "doctor",
            vec!["doctor", "--root", "ROOT", "--mock", "--no-config"],
        ),
        (
            "eval",
            vec![
                "eval",
                "--root",
                "ROOT",
                "--mock",
                "--set",
                "missing-043.jsonl",
            ],
        ),
    ]
}

fn with_root(args: &[&'static str], root: &str) -> Vec<String> {
    args.iter()
        .map(|a| {
            if *a == "ROOT" {
                root.to_string()
            } else {
                a.to_string()
            }
        })
        .collect()
}

#[test]
fn case1_missing_profile_is_refused_before_any_work() {
    for (name, args) in commands() {
        let dir = TempDir::new(name);
        let root = dir.0.join("root");
        let root_s = root.to_string_lossy().into_owned();
        let args = with_root(&args, &root_s);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (ok, out) = harness(&refs);
        assert!(!ok, "{name}: must fail without --profile; output:\n{out}");
        assert!(
            out.contains("--profile is required"),
            "{name}: must name the missing flag; output:\n{out}"
        );
        assert!(
            !root.exists(),
            "{name}: created --root before checking --profile"
        );
    }
}

#[test]
fn case2_unknown_profile_is_refused_without_alias() {
    for (name, args) in commands() {
        let dir = TempDir::new(name);
        let root = dir.0.join("root");
        let root_s = root.to_string_lossy().into_owned();
        let mut args = with_root(&args, &root_s);
        args.push("--profile".into());
        args.push("scholarly".into());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (ok, out) = harness(&refs);
        assert!(!ok, "{name}: unknown profile must fail; output:\n{out}");
        assert!(
            out.contains("unknown --profile 'scholarly'"),
            "{name}: output:\n{out}"
        );
        assert!(
            !root.exists(),
            "{name}: created --root for an unknown profile"
        );
    }
}

#[test]
fn case3_doctor_reports_the_selected_profile_verbs() {
    // Same command, different profile, different output: the verb count
    // in the store check comes from the selected profile.
    let dir = TempDir::new("doctor");
    let root = dir.0.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let root_s = root.to_string_lossy().into_owned();
    let n = s3a_pack_scholar::xapi::SCHOLAR_VERBS.len();
    let base = ["doctor", "--root", root_s.as_str(), "--mock", "--no-config"];

    let mut a: Vec<&str> = base.to_vec();
    a.extend(["--profile", "scholar"]);
    let (_, scholar_out) = harness(&a);
    assert!(
        !scholar_out.contains("--profile is required"),
        "{scholar_out}"
    );
    assert!(
        scholar_out.contains(&format!("({n} verbs available)")),
        "scholar doctor output:\n{scholar_out}"
    );

    let mut b: Vec<&str> = base.to_vec();
    b.extend(["--profile", s3a_harness::PROFILE_ID_BOOKKEEPING]);
    let (_, stub_out) = harness(&b);
    assert!(!stub_out.contains("--profile is required"), "{stub_out}");
    assert!(
        stub_out.contains("(0 verbs available)"),
        "bookkeeping doctor output:\n{stub_out}"
    );
}
