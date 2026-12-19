# 043: the store takes its validator, seeded agents and verb list from an explicit profile; run/resume/doctor/eval require --profile

Numbering note: on 2026-12-11 about 2:35 PM EST, `origin/main` was `23284e1` and its `prompts/` folder had 001–009, `LOG.md` entries up to 030 plus the named-agent (NA-*) entries, and Dave's prompt folder had 025–041. **040 is still left free on purpose** (reserved for the `mcp.rs` temp-dir sandbox fallback, not written yet). This series is **042–047**, one prompt per step 5–10 of `designs/harness-generalize-audit.md`, in this run order: 042 (step 5) → 043 (step 9) → 044 (step 6) → 045 (step 7) → 046 (step 8) → 047 (step 10). Before you start, re-read `prompts/LOG.md` and the `prompts/` folder; if this number is taken, stop and report it (do not renumber yourself; later prompts in the series refer to these numbers). Never edit a prompt file after it has been used.

Series: rename steps 5–10 of `designs/harness-generalize-audit.md`. This is **step 9**. Waits on: 042 merged on `main`.

This file is self-contained: the acceptance tests are embedded at the end, with their SHA-256. You need nothing else from Dave.

## Read first
- `prompts/README.md`, `prompts/LOG.md`
- `crates/s3a-harness/src/store.rs` (whole file), `crates/s3a-harness/src/profile.rs` (the `Profile` trait, the scholar impl, the stub impl, `parse_profile_id`, `known_profile_ids`, `profile_for`).
- `crates/s3a-harness/src/main.rs`: `require_cli_profile` and `take_profile_value` (about lines 184–210), `run_mcp_server` (how `mcp` already requires `--profile`), and `run_agent_cli`, `resume_agent_cli`, `run_doctor_cli`, `run_eval_cli`.
- `crates/s3a-pack-scholar/src/xapi.rs` `validate_scholar_profile`, `SCHOLAR_VERBS`; `crates/s3a-pack-scholar/src/records.rs` `seed_default_agents`.
- The test files that ship with this prompt (embedded below). Copy them unchanged:
  - `cli_profile_required_043_test.rs` to `crates/s3a-harness/tests/cli_profile_required_043_test.rs` (SHA-256 `e4a6105b89fe8e4744ff01784899b4fe860b8812b68047dc0865ae4c020a0d6e`)
  - `store_profile_rules_043_source_test.rs` to `crates/s3a-harness/tests/store_profile_rules_043_source_test.rs` (SHA-256 `a628323c642a69546c1cab97137b74d087efd63a984548784e50880cfa43d434`)
  - `store_profile_rules_043_test.rs` to `crates/s3a-harness/tests/store_profile_rules_043_test.rs` (SHA-256 `3118c0e63c1a1c51c1a9c537871118a176624e5d2f72b74f782a860f69d90024`)

## Base and branch
Base: the latest `origin/main` **after 042 is merged** (042 squash-merged into `main`). Written and proven against `23284e1` + a throwaway 042 reference. Record the exact base SHA in the LOG and PR. The PR branches from and targets **`main`** in [ashleycribb/s3a-storage](https://github.com/ashleycribb/s3a-storage); never base it on another PR's branch (no stacked PRs: Ashley squash-merges). Branch name: `feat/043-store-profile-rules`. One feature only.

## Why
Audit step 9: `store.rs` calls `validate_scholar_profile` and `seed_default_agents` and serves `SCHOLAR_VERBS` for every store, whatever the profile. Ashley's decision 1 (2026-11-30): an explicit `--profile` every time, no default, no fallback. Today only `mcp` and `agent init` require `--profile`; `run`, `resume`, `doctor` and `eval` build a store with no profile at all. NA-11 needs this (it waits on "Dave's profile-selected validator in `store.rs`").

## Goal
1. **Profile hooks** (add to the `Profile` trait in `profile.rs`; these exact names):
   - `pub type StatementValidator = fn(&serde_json::Value) -> Result<(), String>;`
   - `fn xapi_statement_validator(&self) -> Option<StatementValidator>;` scholar: `Some(validate_scholar_profile)`; stubs: `None`.
   - `fn seed_agent_registry(&self) -> Vec<AgentRegistryRecord>;` scholar: `seed_default_agents()`; stubs: empty.
   - `fn xapi_verbs(&self) -> Vec<serde_json::Value>;` scholar: today's `list_verbs` output exactly (keys `verb_id`, `iri`, `label`, `verb_bit`, same order as `SCHOLAR_VERBS`); stubs: empty.
2. **Stores take the profile explicitly** (no default, no `Option`):
   - `LocalStore::new(db_path, read_only, profile: &'static dyn Profile)`
   - `LocalStore::for_named_agent(root, name, read_only, profile)`
   - `LrsStore::new(endpoint, user, pass, read_only, profile)` and `LrsStore::with_options(endpoint, user, pass, read_only, allow_insecure_http, profile)`
   - inherent `pub fn profile_id(&self) -> ProfileId` on both. **Not** on the `Store` trait (042's test pins the trait at 4 methods).
3. **Rules come from the profile:** `list_verbs` returns `profile.xapi_verbs()`; the seeded registry is `profile.seed_agent_registry()`; `record_xapi_statement` runs the profile's validator. If the profile has no validator, return `StoreError::Validation` with the message `profile '<id>' has no xAPI statement validator; statement not recorded` **before** any file write or network call (no file created, an existing file unchanged). `store.rs` production code must not name `validate_scholar_profile`, `seed_default_agents`, `SCHOLAR_VERBS`, `PROFILE_ID_SCHOLAR`, `parse_profile_id(` or `"scholar"` (in-crate `#[cfg(test)]` code may).
4. **CLI:** `run`, `resume`, `doctor` and `eval` accept `--profile <id>` via the existing `take_profile_value`, and call the existing `require_cli_profile` **immediately after their argument loop**, before loading a config, creating `--root`, opening a store or any other I/O. Missing → exit non-zero with `--profile is required`; unknown → `unknown --profile '<value>'` (the existing `parse_profile_id` messages). Pass the selected profile to every store they build. Add `--profile <id>` (required) to each command's `--help` text. `mcp` keeps working as today and now passes its profile into the store.

## Expected forced edits (list every one in the LOG and PR with its reason)
Every existing caller of the four constructors must pass a profile. Tests and examples pass the scholar profile explicitly: `s3a_harness::profile_for(s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap())` (inside the crate: the same with `crate::profile::`). Files and sites on `23284e1` (+042):
- `src/main.rs` 342, 355, 871, 874, 1031, 1226, 1229, 1581 (use the CLI profile); `src/mcp.rs` 270 (use the dispatcher's `profile`); in-crate tests `src/store.rs` test module (5 `LrsStore::new`/`with_options` calls, ~664–703), `src/repair.rs` 495, `src/vcs.rs` 132; `examples/research_agent_session.rs` 40.
- **Existing tests (forced edits, list each):** `agent_assessment_test`, `agent_charter_test`, `agent_memory_test` (3), `cited_answers_test`, `e2e_lrs_test` (`LrsStore::new` at 143), `enforcement_tests` (2), `named_agent_files_test` (2), `operability_tests` (5), `permission_tests`, `protocol_and_sandbox_tests` (2), `runtime_core_tests` (9), `signed_assessment_test`, `stack_tests`, `tool_registry_tests` (3), `training_and_eval_tests` (4), `viewer_mcp_tests`: constructor argument only.
- **042's acceptance test** `tests/store_verbs_042_test.rs`: its single helper `local_store` (line 36) is the only forced edit, and it must become exactly:
```rust
fn local_store(path: &Path) -> LocalStore {
    LocalStore::new(
        path,
        false,
        s3a_harness::profile_for(
            s3a_harness::parse_profile_id(Some(s3a_harness::PROFILE_ID_SCHOLAR)).unwrap(),
        ),
    )
}
```
  After the edit its SHA-256 is `f53cd0b8066fcaad00a08cbaa983b84ddc7bfa48e33505abb3cbc744ed351fa2`. List it.
- **Docs (flag in the PR):** `docs/training.md` 224 (`s3a-harness eval ...`) and 233 (`s3a-harness run ...`): add `--profile scholar`. `docs/spec/S3A-VAULT.md:608` mentions `s3a-harness resume` without flags; leave it and list it.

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
- MCP tool names (044), tool registry (045), `agent.rs` (046), identity strings and the default db name (047).
- Observation: with no validator, a non-scholar profile refuses **every** statement, so its seeded registry is never consulted (mutation M7 below cannot be observed today). Ashley decides later what the stubs record.
- Observation: `LrsStore` still sends scholar-enriched statements for scholar; unchanged.

## Mutation checks (one at a time; each must make at least one of this prompt's tests fail; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | missing validator falls back to `validate_scholar_profile` | case2, case3, case4, `store_rs_does_not_name_scholar_rules` |
| M2 | stub profiles return the scholar verb list | case2, case4 (store), case3 (CLI doctor) |
| M3 | `LrsStore::record_xapi_statement` skips the profile validator | case4 (store) |
| M4 | `doctor` defaults `--profile` to scholar | case1 (CLI) |
| M5 | `eval` creates `--root` before checking `--profile` | case1, case2 (CLI) |
| M6 | `doctor` builds its store with the scholar profile, ignoring the selected one | case3 (CLI) |
| M7 | stub profiles seed the scholar agent registry | **none: equivalent mutant today** (see Out of scope). Report it as surviving and why; the source test stops `store.rs` from naming `seed_default_agents`. |

## Expected results
**Fail-first:** On `23284e1` + 042 with only the three test files added:
- `store_profile_rules_043_test`: does not compile, 14 errors (`E0061` constructors take one argument fewer; `E0599` no `profile_id`). On bare `23284e1`: 19 errors.
- `store_profile_rules_043_source_test`: 1 passed, 1 failed (`store_rs_does_not_name_scholar_rules`).
- `cli_profile_required_043_test`: 0 passed, 3 failed (`run` exits 0 with a config error; doctor under `bookkeeping` prints `27 verbs available`).
With the change: 4/4, 2/2, 3/3; 042's tests still 4/4 and 2/2.

**What Dave already checked:** Dave's throwaway reference on the box (`23284e1` + 042 + 043, 24 files) passes all 9 tests, keeps 042's 6 passing, and the full `cargo test -p s3a-harness --no-fail-fast` shows only the same 8 environment failures as `23284e1`. Mutations M1–M6 are killed as listed; M7 survives (equivalent).

Also run: `cargo fmt --all -- --check`; `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings` (as Harness CI runs it); `cargo test -p s3a-harness --no-fail-fast` on your base **before** the change and again after, and list any failure with whether it also fails on the base. On Windows (native or `--target x86_64-pc-windows-gnu`), run this prompt's test files; if you cannot, say "Windows: not run" (do not claim it).

## Exact commands
```bash
git fetch origin
git switch -c feat/043-store-profile-rules origin/main
git log -1 --format='%H %s'          # base: record it
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/base-harness.txt   # baseline before any change
cp <this file> prompts/043-store-profile-rules.md
# create each test file from the blocks below at crates/s3a-harness/tests/<name>, then check:
sha256sum crates/s3a-harness/tests/cli_profile_required_043_test.rs crates/s3a-harness/tests/store_profile_rules_043_source_test.rs crates/s3a-harness/tests/store_profile_rules_043_test.rs   # Windows: Get-FileHash -Algorithm SHA256 <file>
cargo test -p s3a-harness --test cli_profile_required_043_test --test store_profile_rules_043_source_test --test store_profile_rules_043_test --no-fail-fast 2>&1 | tee /tmp/failfirst.txt   # must fail as described
git add prompts/043-store-profile-rules.md crates/s3a-harness/tests/cli_profile_required_043_test.rs crates/s3a-harness/tests/store_profile_rules_043_source_test.rs crates/s3a-harness/tests/store_profile_rules_043_test.rs
git commit -m '043-store-profile-rules: fail-first acceptance tests' -m "$(grep -E 'test result|could not compile|^error\[' /tmp/failfirst.txt)"
# ... make the change ...
cargo fmt --all -- --check
cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings
cargo test -p s3a-harness --test cli_profile_required_043_test --test store_profile_rules_043_source_test --test store_profile_rules_043_test --no-fail-fast
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/after-harness.txt
sha256sum crates/s3a-harness/tests/cli_profile_required_043_test.rs crates/s3a-harness/tests/store_profile_rules_043_source_test.rs crates/s3a-harness/tests/store_profile_rules_043_test.rs   # unchanged
git push -u origin feat/043-store-profile-rules   # feature branch only
```

## Report, LOG and PR
- Commit order: (1) the prompt file copied to `prompts/043-store-profile-rules.md` plus the test files only, with the fail-first output in the commit message; (2) the change; (3) `cargo fmt` if needed; (4) the LOG entry. Do not amend or force-push pushed commits.
- Append a `prompts/LOG.md` entry with the template at the top of `LOG.md`, heading `## 043-store-profile-rules, YYYY-MM-DD HH:MM`. It must have: Status, base commit, branch, commits, every file changed, the test SHA-256s (must match this prompt), fail-first counts, after-fix counts, the full `cargo test -p s3a-harness --no-fail-fast` counts with the names of any failures and whether they also fail on your base, every test/fixture/README/config edit with its reason (the "forced edits" list), the mutation table with results, new dependencies (expected: none), and the Windows result.
- After you push the branch and open the PR, update the entry's `Status:` line with the push state, branch and PR number in a final commit on the same branch.
- PR description: title `043: the store takes its validator, seeded agents and verb list from an explicit profile; run/resume/doctor/eval require --profile`; body: what changed, the forced edits (file:line, old → new, why), the decisions it depends on, test counts before/after, mutation results, "New dependencies: none" (or the list), and "Do not merge before Ashley reviews". Push only the feature branch; never push to `main`; do not merge or tag.

## Acceptance test files (copy byte-for-byte)

### `crates/s3a-harness/tests/cli_profile_required_043_test.rs`
SHA-256 `e4a6105b89fe8e4744ff01784899b4fe860b8812b68047dc0865ae4c020a0d6e`

```rust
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
```

### `crates/s3a-harness/tests/store_profile_rules_043_source_test.rs`
SHA-256 `a628323c642a69546c1cab97137b74d087efd63a984548784e50880cfa43d434`

```rust
//! Prompt 043 acceptance test: `store.rs` no longer hardwires the scholar
//! rules. The scholar validator, seeded agents and verb list are reached
//! only through the selected profile.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_profile_rules_043_source_test.rs`.

use std::fs;
use std::path::PathBuf;

/// Production code of a harness source file: everything before the first
/// `#[cfg(test)]` (in-crate unit tests may name the scholar profile).
fn harness_src(file: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(file);
    let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    let cut = text.find("#[cfg(test)]").unwrap_or(text.len());
    let prod = text[..cut].to_string();
    assert!(
        prod.contains("pub trait Store") && prod.contains("impl Store for LocalStore"),
        "source scan did not find the store code in {}",
        p.display()
    );
    prod
}

#[test]
fn store_rs_does_not_name_scholar_rules() {
    let text = harness_src("store.rs");
    for needle in [
        concat!("validate_scholar", "_profile"),
        concat!("seed_default", "_agents"),
        concat!("SCHOLAR", "_VERBS"),
    ] {
        let hits: Vec<String> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| l.contains(needle))
            .map(|(i, l)| format!("store.rs:{}: {}", i + 1, l.trim()))
            .collect();
        assert!(
            hits.is_empty(),
            "{needle} still in store.rs:\n{}",
            hits.join("\n")
        );
    }
}

#[test]
fn store_constructors_have_no_profile_default() {
    // No store code may pick a profile by itself: no parse of a literal
    // profile id and no use of the scholar id constant in store.rs
    // production code.
    let text = harness_src("store.rs");
    for needle in [
        concat!("PROFILE_ID", "_SCHOLAR"),
        concat!("parse_profile", "_id("),
        "\"scholar\"",
    ] {
        assert!(!text.contains(needle), "store.rs contains {needle}");
    }
}
```

### `crates/s3a-harness/tests/store_profile_rules_043_test.rs`
SHA-256 `3118c0e63c1a1c51c1a9c537871118a176624e5d2f72b74f782a860f69d90024`

```rust
//! Prompt 043 acceptance tests: the store's domain rules (xAPI statement
//! validator, seeded agent registry, verb list) come from the profile the
//! caller selects. No default profile, no fallback to scholar.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_profile_rules_043_test.rs`.

use s3a_harness::{
    known_profile_ids, parse_profile_id, profile_for, LocalStore, LrsStore, Profile, Store,
    StoreError, PROFILE_ID_SCHOLAR,
};
use s3a_pack_scholar::xapi::SCHOLAR_VERBS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("s3a_043_{}_{}_{}", tag, std::process::id(), n));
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

fn scholar() -> &'static dyn Profile {
    profile_for(parse_profile_id(Some(PROFILE_ID_SCHOLAR)).expect("scholar profile"))
}

/// Every known profile other than scholar, read from the catalog (no
/// hardcoded stub ids).
fn non_scholar_profiles() -> Vec<&'static dyn Profile> {
    let v: Vec<&'static dyn Profile> = known_profile_ids()
        .iter()
        .map(|id| profile_for(*id))
        .filter(|p| p.id().as_str() != PROFILE_ID_SCHOLAR)
        .collect();
    assert!(!v.is_empty(), "catalog has no non-scholar profile");
    v
}

fn human_statement(id: &str, session: &str) -> Value {
    json!({
        "id": id,
        "actor": { "mbox": "mailto:reviewer-043@example.org", "name": "Reviewer 043" },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/reviewed" },
        "object": { "id": "https://example.org/activity/043", "objectType": "Activity" },
        "context": { "registration": session }
    })
}

fn assert_scholar_verbs(verbs: &[Value]) {
    assert_eq!(verbs.len(), SCHOLAR_VERBS.len());
    for (got, want) in verbs.iter().zip(SCHOLAR_VERBS.iter()) {
        assert_eq!(got["iri"], want.iri);
        assert_eq!(got["verb_bit"], want.verb_bit);
    }
}

/// Compile-time check of the constructor shapes this prompt requires.
#[allow(dead_code)]
fn constructor_shapes(root: &Path, p: &'static dyn Profile) {
    let _a: LocalStore = LocalStore::new(root.join("x.s3a"), false, p);
    let _b: Result<LocalStore, StoreError> =
        LocalStore::for_named_agent(root, "Agent043", false, p);
    let _c: LrsStore = LrsStore::new("https://lrs.example.org/xapi", None, None, false, p);
    let _d: LrsStore =
        LrsStore::with_options("https://lrs.example.org/xapi", None, None, false, false, p);
}

#[test]
fn case1_scholar_store_keeps_scholar_rules() {
    let dir = TempDir::new("scholar");
    let db = dir.0.join("scholar.s3a");
    let store = LocalStore::new(&db, false, scholar());
    assert_eq!(store.profile_id().as_str(), PROFILE_ID_SCHOLAR);
    assert_scholar_verbs(&store.list_verbs().unwrap());
    let session = "04304304-1111-4111-8111-000000000001";
    store
        .record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000001",
            session,
        ))
        .expect("scholar records a valid statement");
    assert!(db.exists());
    let tl = store.get_actor_timeline(None, Some(session), None).unwrap();
    assert_eq!(tl.len(), 1);
}

#[test]
fn case2_non_scholar_store_refuses_statements_and_lists_no_verbs() {
    for p in non_scholar_profiles() {
        let dir = TempDir::new(p.id().as_str());
        let db = dir.0.join("stub.s3a");
        let store = LocalStore::new(&db, false, p);
        assert_eq!(store.profile_id().as_str(), p.id().as_str());
        assert!(
            store.list_verbs().unwrap().is_empty(),
            "{}: a profile with no verbs lists none",
            p.id().as_str()
        );
        let err = store
            .record_xapi_statement(&human_statement(
                "04300000-0000-4000-8000-000000000002",
                "04304304-2222-4222-8222-000000000002",
            ))
            .expect_err("non-scholar profile must refuse an xAPI statement");
        match err {
            StoreError::Validation(msg) => {
                assert!(msg.contains(p.id().as_str()), "names the profile: {msg}");
                assert!(msg.contains("statement validator"), "{msg}");
            }
            other => panic!("{}: expected Validation, got {other:?}", p.id().as_str()),
        }
        assert!(
            !db.exists(),
            "{}: refused write created a file",
            p.id().as_str()
        );
    }
}

#[test]
fn case3_same_statement_same_file_different_profile_different_result() {
    let dir = TempDir::new("same-input");
    let db = dir.0.join("shared.s3a");
    let session = "04304304-3333-4333-8333-000000000003";
    LocalStore::new(&db, false, scholar())
        .record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000003",
            session,
        ))
        .expect("scholar write");
    let before = std::fs::read(&db).unwrap();
    for p in non_scholar_profiles() {
        let r = LocalStore::new(&db, false, p).record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000004",
            session,
        ));
        assert!(r.is_err(), "{}: must refuse", p.id().as_str());
        assert_eq!(
            std::fs::read(&db).unwrap(),
            before,
            "{}: refused write changed the file",
            p.id().as_str()
        );
    }
}

#[test]
fn case4_lrs_store_selects_rules_before_any_network_call() {
    // Port 9 (discard) on loopback: any network attempt fails as a
    // Network error, so a Validation error proves the refusal came first.
    let endpoint = "http://127.0.0.1:9/xapi";
    let s = LrsStore::with_options(endpoint, None, None, false, false, scholar());
    assert_eq!(s.profile_id().as_str(), PROFILE_ID_SCHOLAR);
    assert_scholar_verbs(&s.list_verbs().unwrap());
    for p in non_scholar_profiles() {
        let s = LrsStore::with_options(endpoint, None, None, false, false, p);
        assert_eq!(s.profile_id().as_str(), p.id().as_str());
        assert!(s.list_verbs().unwrap().is_empty());
        match s.record_xapi_statement(&human_statement(
            "04300000-0000-4000-8000-000000000005",
            "04304304-5555-4555-8555-000000000005",
        )) {
            Err(StoreError::Validation(msg)) => {
                assert!(msg.contains(p.id().as_str()), "{msg}");
                assert!(msg.contains("statement validator"), "{msg}");
            }
            other => panic!("{}: expected Validation, got {other:?}", p.id().as_str()),
        }
    }
}
```
