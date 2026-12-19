# 045: OpenAlex, Crossref and Retraction Watch tools only under the scholar profile; no default tool registry

**Decision for Ashley before running (D-045):** the audit (written against `3c36365`) says "move ... literature `s3a_query` behind the scholar profile". On `23284e1`, `s3a_query` no longer searches papers: it reads back records written by `s3a_write` in sandbox archives (domain-neutral), though its schema still carries `min_year` / `max_year` (reported as `unapplied_filters`). **This prompt keeps `s3a_query` in core** with core `s3a_write`. If Ashley wants it scholar-only, Dave rewrites the tests first; do not decide it here.

Numbering note: on 2026-12-11 about 2:35 PM EST, `origin/main` was `23284e1` and its `prompts/` folder had 001–009, `LOG.md` entries up to 030 plus the named-agent (NA-*) entries, and Dave's prompt folder had 025–041. **040 is still left free on purpose** (reserved for the `mcp.rs` temp-dir sandbox fallback, not written yet). This series is **042–047**, one prompt per step 5–10 of `designs/harness-generalize-audit.md`, in this run order: 042 (step 5) → 043 (step 9) → 044 (step 6) → 045 (step 7) → 046 (step 8) → 047 (step 10). Before you start, re-read `prompts/LOG.md` and the `prompts/` folder; if this number is taken, stop and report it (do not renumber yourself; later prompts in the series refer to these numbers). Never edit a prompt file after it has been used.

Series: rename steps 5–10 of `designs/harness-generalize-audit.md`. This is **step 7**. Waits on: 042, 043 and 044 merged on `main`.

This file is self-contained: the acceptance tests are embedded at the end, with their SHA-256. You need nothing else from Dave.

## Read first
- `prompts/README.md`, `prompts/LOG.md`
- `crates/s3a-harness/src/tools.rs`: `ToolRegistry` (`new`, `new_default`, `impl Default`, `list_tools`, `side_effects`), and the tool structs `S3aQueryTool`, `S3aWriteTool`, `OpenAlexLookupTool`, `CrossrefLookupTool`, `RetractionWatchCheckTool`, `PreflightCheckTool`, `SandboxBuildTool`, `RenderStepPreviewTool`, `ExtractPdfTextTool`, `SandboxJobTool`.
- `crates/s3a-harness/src/runtime.rs` `AgentRuntime::new`; `crates/s3a-harness/src/profile.rs` `McpToolPack`, `mcp_tool_packs`.
- The test files that ship with this prompt (embedded below). Copy them unchanged:
  - `tool_packs_045_source_test.rs` to `crates/s3a-harness/tests/tool_packs_045_source_test.rs` (SHA-256 `03d8866b1fc41de4c498d64c82cd5e458c33b466f2f2aa94fb86be4d12b22c84`)
  - `tool_packs_045_test.rs` to `crates/s3a-harness/tests/tool_packs_045_test.rs` (SHA-256 `01a61056bcc08c2750031639a906fac3eac9a6a6bee3851c9134718268d6849e`)

## Base and branch
Base: the latest `origin/main` **after 044 is merged**. Written and proven against `23284e1` + throwaway 042–044. Record the exact base SHA in the LOG and PR. The PR branches from and targets **`main`** in [ashleycribb/s3a-storage](https://github.com/ashleycribb/s3a-storage); never base it on another PR's branch (no stacked PRs: Ashley squash-merges). Branch name: `feat/045-literature-tools-scholar-only`. One feature only.

## Why
Audit step 7: the external literature lookups are scholar-only; core keeps write, sandbox/repair and existence-only preflight. Today every runtime gets all ten tools via `ToolRegistry::new_default()` (also behind `impl Default`). NA-12 and NA-13 wait on this.

## Goal
- Replace `ToolRegistry::new_default()` with **`pub fn for_profile(profile: &'static dyn Profile) -> ToolRegistry`**: always registers the 7 core tools `s3a_query`, `s3a_write`, `preflight_check`, `sandbox_build`, `render_step_preview`, `extract_pdf_text`, `sandbox_job`; registers `openalex_lookup`, `crossref_lookup`, `retraction_watch_check` **only if** `profile.mcp_tool_packs()` contains `McpToolPack::Scholar` (reuse the existing pack flag; no new trait method).
- Remove `new_default` and `impl Default for ToolRegistry`. Keep `ToolRegistry::new()` (empty) and put `#[allow(clippy::new_without_default)]` on it with a one-line comment that a registry with tools is always built for an explicit profile (CI runs `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings`).
- `AgentRuntime::new(config, model, escalation_model, store, sandbox, profile: &'static dyn Profile)`: builds `tools` with `ToolRegistry::for_profile(profile)`. `run`, `resume` and `eval` pass the profile they already parse (043).
- No tool's name, schema, description or behaviour changes.

## Expected forced edits (list every one in the LOG and PR with its reason)
Lines on `23284e1` (+042–044):
- `src/runtime.rs` 183; `src/tools.rs` 1235–1239 (`impl Default`), 1252 (`new_default`), 1585 (in-crate test); `src/main.rs` 913, 1060, 1637; `src/repair.rs` 534 (in-crate test).
- **Existing tests (forced edits, list each):** `ToolRegistry::new_default()` → `ToolRegistry::for_profile(<scholar>)` in `cited_answers_test` 371, `enforcement_tests` 87, 109, 128, 249, `permission_tests` 421, `tool_registry_tests` 102, 122, 148, 371; `AgentRuntime::new(...)` gains the scholar profile argument in `operability_tests`, `runtime_core_tests`, `tool_registry_tests`, `training_and_eval_tests` (16 calls in total with `main.rs` and `repair.rs`). Use `s3a_harness::profile_for(s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap())`.

## Rules (all prompts in this series)
- **Clean breaking change.** No alias, no second match arm, no forwarding wrapper, no `#[deprecated]` shim, no re-export under the old name, no fallback, no invented default. Where a profile is needed it is passed explicitly; nothing picks `scholar` by itself.
- **One feature only:** exactly what the Goal says. Nothing from a later prompt in this series.
- **Acceptance tests are fixed.** Copy the test files below byte-for-byte and check their SHA-256 before your first commit. Do not edit them. Make them pass by changing the code.
- **Existing tests, fixtures, README examples and configs that use the old names:** edit only the ones listed under "Expected forced edits", and only in the way described there. Edits to tests or classifiers that the fix forces are expected (this happened in NA-10 and NA-15). List every one in the LOG entry and the PR description: file, line, old text → new text, and why. If you have to edit anything that is not on the list, you may do it, but flag it in a separate "Unlisted edits" section with the reason. Never edit a frozen item (below).
- **No second engine in Python.** Rust only. Do not add Python code paths that read or write `.s3a` files.
- **Dependencies:** add none. If you believe one is needed, stop and say why. The PR description must say "New dependencies: none" or name each one with its version and reason.
- **Windows-safe:** use `std::path`, `tempfile` / `std::env::temp_dir()`, `env!("CARGO_BIN_EXE_*")`, no shell, no `/` assumptions in OS paths. Document keys stay `/`.
- **Different input, different output.** Every test in this prompt that reads a file or a store proves that different input gives different output. Keep that true in any test you add.
- **Mutation check:** after the fix passes, apply each mutation in the table one at a time, run the listed tests, record pass/fail counts, then restore. Each mutation must make at least one of this prompt's tests fail. Report any that survive.

## Frozen (do not change; if your change seems to need one of these, stop and flag it)
- Conformance vectors: `conformance/named-agent-v1/**`, `conformance/named-agent-v2/**`, `conformance/**` generally, and `crates/s3a-spec-vectors`.
- Tile 18 `AgentRegistryRecord` 64-byte layout and every `TOOL_*`, `AGENT_KIND_*`, `AGENT_FLAG_*` value.
- Hashed IRIs: `SCHOLAR_XAPI_PROFILE_IRI`, `SCHOLAR_OWL_ONTOLOGY_IRI`, and every `https://ashecribb.dev/xapi/...` verb IRI and verb id.
- Tile 23 document keys and schemas, version 1 (`s3a-harness/agent/charter.v1.json`, `job_manual.v1.md`, `memory/long|short/...v1.json`, `rubric/`, `assessment/`; schemas `s3a.agent.charter|memory|rubric|assessment` v1).
- `scholar_pack_v1.schema.json` / `scholar_schema_contract.rs` layouts (tiles 10–15, 20) and `SCHOLAR_LAYOUT_VERSION_V1`.
- WASM acceptance 009 fixtures (`crates/s3a-wasm-snapshot/tests/fixtures/acceptance_009/`) and the pack-scholar 009 tests.
- The `ADDON_EDU` file-header bit and the tile-to-pack map.
- `seed_default_agents` slugs (`lab-assistant`, `claim-checker`, ...).
- `crates/s3a-harness/src/mcp.rs` sandbox temp-dir fallback (`Sandbox::new(...).unwrap_or_else(|_| Sandbox::new(std::env::temp_dir() ...))`, about line 269): reserved for prompt 040. Do not touch it, even though it is a fallback.

## Out of scope / observations
- `PreflightCheckTool` description still mentions academic-paper / citation checks (audit line 75); not changed here. Report it.
- MCP tools (unchanged since 029/044).

## Mutation checks (one at a time; each must make at least one of this prompt's tests fail; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | literature lookups registered for every profile | case2, case3 |
| M2 | a core tool (`s3a_query`) registered only under scholar | case2, case3 |
| M3 | `AgentRuntime::new` ignores its profile and always uses scholar | case3 |
| M4 | `impl Default for ToolRegistry` restored (even an empty one) | `no_default_tool_registry_remains` |

## Expected results
**Fail-first:** On `23284e1` + 042–044 with only the two test files added:
- `tool_packs_045_test`: does not compile, 3 errors (`E0599` no `ToolRegistry::for_profile` ×2, `E0061` `AgentRuntime::new` takes 5 arguments).
- `tool_packs_045_source_test`: 0 passed, 1 failed (`new_default(` / `impl Default for ToolRegistry` hits).
With the change: 3/3 and 1/1.

**What Dave already checked:** Dave's throwaway reference passes both files, keeps 042–044's tests passing, `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings` clean (needs the `allow` above), and the full harness suite shows only the same 8 environment failures as `23284e1`. M1–M4 killed as listed.

Also run: `cargo fmt --all -- --check`; `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings` (as Harness CI runs it); `cargo test -p s3a-harness --no-fail-fast` on your base **before** the change and again after, and list any failure with whether it also fails on the base. On Windows (native or `--target x86_64-pc-windows-gnu`), run this prompt's test files; if you cannot, say "Windows: not run" (do not claim it).

## Exact commands
```bash
git fetch origin
git switch -c feat/045-literature-tools-scholar-only origin/main
git log -1 --format='%H %s'          # base: record it
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/base-harness.txt   # baseline before any change
cp <this file> prompts/045-literature-tools-scholar-only.md
# create each test file from the blocks below at crates/s3a-harness/tests/<name>, then check:
sha256sum crates/s3a-harness/tests/tool_packs_045_source_test.rs crates/s3a-harness/tests/tool_packs_045_test.rs   # Windows: Get-FileHash -Algorithm SHA256 <file>
cargo test -p s3a-harness --test tool_packs_045_source_test --test tool_packs_045_test --no-fail-fast 2>&1 | tee /tmp/failfirst.txt   # must fail as described
git add prompts/045-literature-tools-scholar-only.md crates/s3a-harness/tests/tool_packs_045_source_test.rs crates/s3a-harness/tests/tool_packs_045_test.rs
git commit -m '045-literature-tools-scholar-only: fail-first acceptance tests' -m "$(grep -E 'test result|could not compile|^error\[' /tmp/failfirst.txt)"
# ... make the change ...
cargo fmt --all -- --check
cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings
cargo test -p s3a-harness --test tool_packs_045_source_test --test tool_packs_045_test --no-fail-fast
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/after-harness.txt
sha256sum crates/s3a-harness/tests/tool_packs_045_source_test.rs crates/s3a-harness/tests/tool_packs_045_test.rs   # unchanged
git push -u origin feat/045-literature-tools-scholar-only   # feature branch only
```

## Report, LOG and PR
- Commit order: (1) the prompt file copied to `prompts/045-literature-tools-scholar-only.md` plus the test files only, with the fail-first output in the commit message; (2) the change; (3) `cargo fmt` if needed; (4) the LOG entry. Do not amend or force-push pushed commits.
- Append a `prompts/LOG.md` entry with the template at the top of `LOG.md`, heading `## 045-literature-tools-scholar-only, YYYY-MM-DD HH:MM`. It must have: Status, base commit, branch, commits, every file changed, the test SHA-256s (must match this prompt), fail-first counts, after-fix counts, the full `cargo test -p s3a-harness --no-fail-fast` counts with the names of any failures and whether they also fail on your base, every test/fixture/README/config edit with its reason (the "forced edits" list), the mutation table with results, new dependencies (expected: none), and the Windows result.
- After you push the branch and open the PR, update the entry's `Status:` line with the push state, branch and PR number in a final commit on the same branch.
- PR description: title `045: OpenAlex, Crossref and Retraction Watch tools only under the scholar profile; no default tool registry`; body: what changed, the forced edits (file:line, old → new, why), the decisions it depends on, test counts before/after, mutation results, "New dependencies: none" (or the list), and "Do not merge before Ashley reviews". Push only the feature branch; never push to `main`; do not merge or tag.

## Acceptance test files (copy byte-for-byte)

### `crates/s3a-harness/tests/tool_packs_045_source_test.rs`
SHA-256 `03d8866b1fc41de4c498d64c82cd5e458c33b466f2f2aa94fb86be4d12b22c84`

```rust
//! Prompt 045 acceptance test: there is no default tool registry. Every
//! registry is built for an explicit profile, so no caller can get the
//! scholar literature tools without selecting the scholar profile.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/tool_packs_045_source_test.rs`.

use std::fs;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|x| x.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_default_tool_registry_remains() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for sub in ["src", "tests", "examples", "benches"] {
        walk(&crate_dir.join(sub), &mut files);
    }
    assert!(files.len() > 30, "scan found only {} files", files.len());
    let needles = [
        concat!("new", "_default("),
        concat!("impl Default for ", "ToolRegistry"),
        concat!("ToolRegistry::", "default("),
    ];
    let mut hits = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).unwrap();
        for (i, line) in text.lines().enumerate() {
            for needle in needles {
                if line.contains(needle) {
                    hits.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "default registry still used:\n{}",
        hits.join("\n")
    );
}
```

### `crates/s3a-harness/tests/tool_packs_045_test.rs`
SHA-256 `01a61056bcc08c2750031639a906fac3eac9a6a6bee3851c9134718268d6849e`

```rust
//! Prompt 045 acceptance tests: the external literature lookups (OpenAlex,
//! Crossref, Retraction Watch) are registered only for the scholar profile.
//! The core runtime tools are registered for every profile. The tool
//! registry and the agent runtime take the profile explicitly; there is no
//! default registry.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/tool_packs_045_test.rs`.

use std::collections::BTreeSet;
use std::sync::Arc;

use s3a_harness::{
    known_profile_ids, parse_profile_id, profile_for, AgentRuntime, LocalStore, MockModel, Profile,
    Sandbox, Store, ToolRegistry, PROFILE_ID_SCHOLAR,
};
use tempfile::tempdir;

/// Runtime tools every profile gets.
const CORE_RUNTIME_TOOLS: [&str; 7] = [
    "s3a_query",
    "s3a_write",
    "preflight_check",
    "sandbox_build",
    "render_step_preview",
    "extract_pdf_text",
    "sandbox_job",
];

/// Runtime tools only the scholar profile gets.
const SCHOLAR_RUNTIME_TOOLS: [&str; 3] = [
    "openalex_lookup",
    "crossref_lookup",
    "retraction_watch_check",
];

fn scholar() -> &'static dyn Profile {
    profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).expect("scholar"))
}

fn non_scholar_profiles() -> Vec<&'static dyn Profile> {
    let v: Vec<&'static dyn Profile> = known_profile_ids()
        .iter()
        .map(|id| profile_for(*id))
        .filter(|p| p.id().as_str() != PROFILE_ID_SCHOLAR)
        .collect();
    assert!(!v.is_empty());
    v
}

fn names(reg: &ToolRegistry) -> BTreeSet<String> {
    reg.list_tools(None).into_iter().map(|t| t.name).collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn config() -> s3a_harness::AgentConfig {
    s3a_harness::AgentConfig {
        id: "agent_045".to_string(),
        name: "Agent 045".to_string(),
        system_prompt: "test".to_string(),
        model: "mock".to_string(),
        escalation_model: None,
        limits: s3a_harness::RunLimits::default(),
        thresholds: s3a_harness::DecisionThresholds::default(),
        safe_defaults: s3a_harness::SafeDefaults::default(),
        allowed_tools: Vec::new(),
        require_grant: false,
        network: Default::default(),
    }
}

#[test]
fn case1_scholar_registry_has_core_and_literature_tools() {
    let reg = ToolRegistry::for_profile(scholar());
    let mut want = set(&CORE_RUNTIME_TOOLS);
    want.extend(set(&SCHOLAR_RUNTIME_TOOLS));
    assert_eq!(names(&reg), want);
    for t in SCHOLAR_RUNTIME_TOOLS
        .iter()
        .chain(CORE_RUNTIME_TOOLS.iter())
    {
        assert!(reg.side_effects(t).is_some(), "scholar: {t} undeclared");
    }
}

#[test]
fn case2_non_scholar_registry_has_core_tools_only() {
    for p in non_scholar_profiles() {
        let reg = ToolRegistry::for_profile(p);
        assert_eq!(names(&reg), set(&CORE_RUNTIME_TOOLS), "{}", p.id().as_str());
        for t in SCHOLAR_RUNTIME_TOOLS {
            assert!(
                reg.side_effects(t).is_none(),
                "{}: {t} must not be registered",
                p.id().as_str()
            );
        }
    }
}

#[test]
fn case3_runtime_tools_follow_the_profile_it_is_given() {
    let dir = tempdir().unwrap();
    let build = |p: &'static dyn Profile, tag: &str| {
        let root = dir.path().join(tag);
        let sandbox = Sandbox::new(&root, false).unwrap();
        let store: Arc<dyn Store> = Arc::new(LocalStore::new(root.join("rt.s3a"), false, p));
        AgentRuntime::new(
            config(),
            Arc::new(MockModel::new("mock-model")),
            None,
            store,
            sandbox,
            p,
        )
    };
    let rs = build(scholar(), "scholar");
    let mut want = set(&CORE_RUNTIME_TOOLS);
    want.extend(set(&SCHOLAR_RUNTIME_TOOLS));
    assert_eq!(names(&rs.tools), want);
    for p in non_scholar_profiles() {
        let r = build(p, p.id().as_str());
        assert_eq!(
            names(&r.tools),
            set(&CORE_RUNTIME_TOOLS),
            "{}",
            p.id().as_str()
        );
    }
}
```
