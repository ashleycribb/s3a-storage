//! Prompt 036: the repo rules must live where agents read them (AGENTS.md, pointed to by
//! CLAUDE.md) and the rules that code can enforce must be enforced by code: module-scoped
//! clippy denies on the QL modules, run by a CI job that is allowed to fail the build.
//!
//! These tests read files only. They do not run clippy (that is the `engine-lint` CI job and the
//! command in the prompt), so they are fast and work on Windows runners without clippy installed.

use std::path::PathBuf;

const LINTS: [&str; 2] = [
    "clippy::wildcard_enum_match_arm",
    "clippy::match_wildcard_for_single_variants",
];

/// Files whose enum matches must be exhaustive. parser.rs is deliberately not here (12 token-match
/// wildcards remain; that is a later prompt) and neither is ql/mod.rs (an inner attribute there
/// would cascade into parser.rs).
const DENY_FILES: [&str; 4] = [
    "crates/s3a-engine/src/ql/ast.rs",
    "crates/s3a-engine/src/ql/error.rs",
    "crates/s3a-engine/src/ql/executor.rs",
    "crates/s3a-engine/src/ql/lexer.rs",
];

/// Each rule as one sentence that AGENTS.md must contain (case-insensitive, whitespace-collapsed).
const RULE_SENTENCES: [&str; 9] = [
    "tests must fail first",
    "one feature per pull request",
    "no fallbacks",
    "no invented defaults",
    "do not edit existing tests or fixtures without flagging",
    "must work on windows",
    "branch from main and target main",
    "do not write a second s3a engine in python",
    "every fact carries provenance",
];

const CI_JOB: &str = "engine-lint";
const CI_COMMAND: &str = "cargo clippy -p s3a-engine --lib --no-deps";

fn read(rel: &str) -> String {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    for part in rel.split('/') {
        p.push(part);
    }
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {rel}: {e}"))
}

fn squash(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[test]
fn agents_md_states_every_repo_rule() {
    let text = read("AGENTS.md");
    let flat = squash(&text);
    let missing: Vec<&str> = RULE_SENTENCES
        .iter()
        .copied()
        .filter(|s| !flat.contains(*s))
        .collect();
    assert!(
        missing.is_empty(),
        "AGENTS.md is missing these rules (write each sentence verbatim): {missing:?}"
    );
    let lines = text.lines().count();
    assert!(
        (15..=120).contains(&lines),
        "AGENTS.md must be short enough to be read ({lines} lines; allowed 15..=120)"
    );
}

#[test]
fn agents_md_names_the_enforcement() {
    let flat = squash(&read("AGENTS.md"));
    for needle in [
        LINTS[0],
        LINTS[1],
        CI_JOB,
        "crates/s3a-engine/src/ql/",
        "parser.rs",
    ] {
        assert!(
            flat.contains(needle),
            "AGENTS.md must say what is enforced and where; it never mentions `{needle}`"
        );
    }
}

#[test]
fn claude_md_points_at_agents_md_and_readme_links_it() {
    let claude = read("CLAUDE.md");
    assert!(
        claude.contains("AGENTS.md"),
        "CLAUDE.md must point at AGENTS.md"
    );
    assert!(
        claude.lines().count() <= 20,
        "CLAUDE.md is a pointer, not a second copy of the rules ({} lines)",
        claude.lines().count()
    );
    assert!(
        read("README.md").contains("AGENTS.md"),
        "README.md must link to AGENTS.md"
    );
}

fn header_of(src: &str) -> String {
    // everything before the first item line
    let mut out = String::new();
    for line in src.lines() {
        let t = line.trim_start();
        let is_item = [
            "use ",
            "pub ",
            "mod ",
            "fn ",
            "impl",
            "struct ",
            "enum ",
            "const ",
            "type ",
            "static ",
            "extern ",
            "#[",
            "trait ",
            "macro_rules!",
        ]
        .iter()
        .any(|p| t.starts_with(p));
        if is_item {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[test]
fn ql_modules_deny_enum_wildcards() {
    let mut problems = Vec::new();
    for f in DENY_FILES {
        let src = read(f);
        let header: String = header_of(&src).split_whitespace().collect();
        let attr = header
            .find("#![deny(")
            .map(|i| &header[i + "#![deny(".len()..])
            .and_then(|rest| rest.find(")]").map(|j| &rest[..j]));
        match attr {
            None => problems.push(format!(
                "{f}: no inner `#![deny(...)]` before the first item"
            )),
            Some(list) => {
                let names: Vec<&str> = list.split(',').filter(|s| !s.is_empty()).collect();
                for l in LINTS {
                    if !names.contains(&l) {
                        problems.push(format!("{f}: `#![deny(...)]` does not deny {l}"));
                    }
                }
            }
        }
        // the lints may be named exactly once in the file: in that deny (no allow/expect elsewhere)
        let flat: String = src.split_whitespace().collect();
        for l in LINTS {
            let n = flat.matches(l).count();
            if n != 1 {
                problems.push(format!(
                    "{f}: {l} appears {n} times (must be exactly once, in the deny)"
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn ql_mod_rs_does_not_cascade_the_deny_into_parser_rs() {
    let flat: String = read("crates/s3a-engine/src/ql/mod.rs")
        .split_whitespace()
        .collect();
    let parser: String = read("crates/s3a-engine/src/ql/parser.rs")
        .split_whitespace()
        .collect();
    for l in LINTS {
        assert!(
            !flat.contains(l),
            "ql/mod.rs must not name {l}: an inner attribute there also covers parser.rs (out of scope)"
        );
        assert!(
            !parser.contains(l),
            "parser.rs must not name {l} yet (12 token-match wildcards remain; later prompt)"
        );
    }
}

/// The lines of the job `id` in a workflow file (text scan; no YAML dependency).
fn job_block(yaml: &str, id: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = yaml.lines().collect();
    let header = format!("  {id}:");
    let start = lines.iter().position(|l| l.trim_end() == header)?;
    let mut block = vec![lines[start].to_string()];
    for l in &lines[start + 1..] {
        let indent = l.len() - l.trim_start().len();
        if !l.trim().is_empty() && indent <= 2 {
            break;
        }
        block.push((*l).to_string());
    }
    Some(block)
}

#[test]
fn ci_has_an_engine_lint_job_that_can_fail_the_build() {
    let yaml = read(".github/workflows/rust-ci.yml");
    let block =
        job_block(&yaml, CI_JOB).unwrap_or_else(|| panic!("rust-ci.yml has no job `{CI_JOB}`"));
    let text = block.join("\n");
    let run_line = block
        .iter()
        .find(|l| l.contains(CI_COMMAND))
        .unwrap_or_else(|| panic!("job `{CI_JOB}` never runs `{CI_COMMAND}`"));
    assert!(
        run_line.trim_start().starts_with("- run:") && run_line.trim_end().ends_with(CI_COMMAND),
        "the lint must be a plain `- run: {CI_COMMAND}` step, found: {run_line}"
    );
    assert!(
        !text.contains("continue-on-error"),
        "job `{CI_JOB}` must not use continue-on-error"
    );
    assert!(
        !text.contains("|| true") && !text.contains("; true"),
        "job `{CI_JOB}` must not swallow the exit code"
    );
    assert!(
        text.contains("components: clippy"),
        "job `{CI_JOB}` must install the clippy component"
    );
    assert!(
        !text.contains("-A clippy") && !text.contains("--allow"),
        "job `{CI_JOB}` must not allow the enforced lints on the command line"
    );
}

#[test]
fn ci_lint_job_is_not_hidden_behind_a_trigger_filter() {
    let yaml = read(".github/workflows/rust-ci.yml");
    let head: String = yaml
        .lines()
        .take_while(|l| !l.starts_with("jobs:"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        head.contains("pull_request:"),
        "rust-ci.yml must run on pull_request"
    );
    assert!(
        !head.contains("paths:") && !head.contains("paths-ignore:"),
        "rust-ci.yml must not filter by paths (the lint must run on every PR)"
    );
}
