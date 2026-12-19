# 042: rename the Store verbs to list_verbs / get_actor_timeline (breaking, no aliases)

Numbering note: on 2026-12-11 about 2:35 PM EST, `origin/main` was `23284e1` and its `prompts/` folder had 001–009, `LOG.md` entries up to 030 plus the named-agent (NA-*) entries, and Dave's prompt folder had 025–041. **040 is still left free on purpose** (reserved for the `mcp.rs` temp-dir sandbox fallback, not written yet). This series is **042–047**, one prompt per step 5–10 of `designs/harness-generalize-audit.md`, in this run order: 042 (step 5) → 043 (step 9) → 044 (step 6) → 045 (step 7) → 046 (step 8) → 047 (step 10). Before you start, re-read `prompts/LOG.md` and the `prompts/` folder; if this number is taken, stop and report it (do not renumber yourself; later prompts in the series refer to these numbers). Never edit a prompt file after it has been used.

Series: rename steps 5–10 of `designs/harness-generalize-audit.md`. This is **step 5**. Waits on: nothing in this series. (038 is merged, `b36846c`, #272.)

This file is self-contained: the acceptance tests are embedded at the end, with their SHA-256. You need nothing else from Dave.

## Read first
- `prompts/README.md`, `prompts/LOG.md`
- `crates/s3a-harness/src/store.rs`: the `Store` trait (4 methods, about lines 60–80) and both impls (`LocalStore`, `LrsStore`).
- Every caller of the two old methods (listed under Expected forced edits).
- The test files that ship with this prompt (embedded below). Copy them unchanged:
  - `store_verbs_042_no_alias_test.rs` to `crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs` (SHA-256 `ec10aa25bb30b012b06bba95748d1850e3f9f23a1243219ffdaa11064352a98b`)
  - `store_verbs_042_test.rs` to `crates/s3a-harness/tests/store_verbs_042_test.rs` (SHA-256 `311aa98e29a47d1a331e7e3739fe3d6bbeecc836130d31b952e3d14b0fed5145`)

## Base and branch
Base: `23284e1` ("Feat/na 15 conformance v2 bad seal (#310)"), or the latest `origin/main` if it is newer. Nothing in this series is merged yet. Record the exact base SHA in the LOG and PR. The PR branches from and targets **`main`** in [ashleycribb/s3a-storage](https://github.com/ashleycribb/s3a-storage); never base it on another PR's branch (no stacked PRs: Ashley squash-merges). Branch name: `feat/042-store-verb-rename`. One feature only.

## Why
The harness core is being made domain-neutral (audit `designs/harness-generalize-audit.md`, step 5; Ashley's decisions of 2026-11-30: explicit `--profile`, clean breaking rename, no aliases). The `Store` trait still has two scholar-named methods: `list_academic_verbs` and `get_researcher_timeline`. Ashley set the new names: **`list_verbs`** and **`get_actor_timeline`**. NA-11 needs this before it can start.

## Goal
Rename the two `Store` trait methods, both implementations, and every Rust caller:
- `fn list_academic_verbs(&self) -> Result<Vec<Value>, StoreError>` → `fn list_verbs(&self) -> Result<Vec<Value>, StoreError>`
- `fn get_researcher_timeline(&self, agent_id: Option<&str>, session_id: Option<&str>, limit: Option<usize>) -> Result<Vec<Value>, StoreError>` → `fn get_actor_timeline(...)` with the same parameters and return type.

Behaviour, signatures (apart from the name) and output are unchanged. The trait keeps exactly 4 methods. The MCP **tool names** served over JSON-RPC (`"list_academic_verbs"`, `"get_researcher_timeline"` as strings in `mcp_scholar.rs`) are **not** renamed here; prompt 044 does that. Only the Rust method calls change in `mcp_scholar.rs`.

## Expected forced edits (list every one in the LOG and PR with its reason)
These existing files call the old methods and must change (method name only, nothing else). Lines are on `23284e1`:
- `crates/s3a-harness/src/store.rs` 69, 72 (trait), 258, 273 (LocalStore), 521, 536 (LrsStore)
- `crates/s3a-harness/src/doctor.rs` 99
- `crates/s3a-harness/src/tools.rs` 1519, 1522 (in-crate mock `Store` impl in the test module)
- `crates/s3a-harness/src/mcp_scholar.rs` 652, 663 (method calls only; the string tool names stay)
- **Existing tests (forced edits, list them):** `tests/e2e_lrs_test.rs` 146, 176; `tests/protocol_and_sandbox_tests.rs` 491, 526; `tests/tool_registry_tests.rs` 164 (mock `Store` impl).

Docs and configs: none use the method names. `CHANGELOG.md` is history; do not edit it.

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
- MCP tool names (044), profile-selected validator (043), anything in `agent.rs`, `tools.rs` registry, or identity strings.
- Observation to report, not fix: `store.rs` still hard-wires `validate_scholar_profile`, `seed_default_agents` and `SCHOLAR_VERBS` (043 fixes that).

## Mutation checks (one at a time; each must make at least one of this prompt's tests fail; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | add a provided trait method `fn list_academic_verbs(&self) -> ... { self.list_verbs() }` (alias) | `old_store_method_names_are_gone`, `new_store_method_names_are_declared_on_the_trait` |
| M2 | `list_verbs` drops the last verb | case1 |
| M3 | `get_actor_timeline` ignores the session filter | case2 |
| M4 | `get_actor_timeline` ignores `limit` | case3 |
| M5 | inherent alias `pub fn get_researcher_timeline(&self) ...` on `LrsStore` | `old_store_method_names_are_gone` |

## Expected results
**Fail-first:** On `23284e1` with only the two test files added:
- `store_verbs_042_test`: does not compile, 11 × `error[E0599]` (no method `list_verbs` / `get_actor_timeline`; no such trait method).
- `store_verbs_042_no_alias_test`: 0 passed, 2 failed (16 old-name call sites listed: the ones under Expected forced edits).
With the change: 4/4 and 2/2 pass.

**What Dave already checked:** Dave proved this on the box: a throwaway reference change (the 16 lines above, sed rename) on `23284e1` makes all 6 tests pass, and M1–M5 each make at least one test fail (M1 killed by both no-alias tests; M2 case1; M3 case2; M4 case3; M5 `old_store_method_names_are_gone`). Full `cargo test -p s3a-harness --no-fail-fast` on the box: the same 8 environment failures as on `23284e1` (`dev_mode_off_starts_authenticated_lrs_without_insecure_dev`, `test_e2e_harness_lrs_store_statements_and_timeline` (needs `target/debug/s3a-lrs-server`), `test_harness_enqueues_sandbox_jobs`, `test_sandbox_env_contains_no_secrets`, and four `stack_tests` live-process tests); no new failures.

Also run: `cargo fmt --all -- --check`; `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings` (as Harness CI runs it); `cargo test -p s3a-harness --no-fail-fast` on your base **before** the change and again after, and list any failure with whether it also fails on the base. On Windows (native or `--target x86_64-pc-windows-gnu`), run this prompt's test files; if you cannot, say "Windows: not run" (do not claim it).

## Exact commands
```bash
git fetch origin
git switch -c feat/042-store-verb-rename origin/main
git log -1 --format='%H %s'          # base: record it
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/base-harness.txt   # baseline before any change
cp <this file> prompts/042-store-verb-rename.md
# create each test file from the blocks below at crates/s3a-harness/tests/<name>, then check:
sha256sum crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs crates/s3a-harness/tests/store_verbs_042_test.rs   # Windows: Get-FileHash -Algorithm SHA256 <file>
cargo test -p s3a-harness --test store_verbs_042_no_alias_test --test store_verbs_042_test --no-fail-fast 2>&1 | tee /tmp/failfirst.txt   # must fail as described
git add prompts/042-store-verb-rename.md crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs crates/s3a-harness/tests/store_verbs_042_test.rs
git commit -m '042-store-verb-rename: fail-first acceptance tests' -m "$(grep -E 'test result|could not compile|^error\[' /tmp/failfirst.txt)"
# ... make the change ...
cargo fmt --all -- --check
cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings
cargo test -p s3a-harness --test store_verbs_042_no_alias_test --test store_verbs_042_test --no-fail-fast
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/after-harness.txt
sha256sum crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs crates/s3a-harness/tests/store_verbs_042_test.rs   # unchanged
git push -u origin feat/042-store-verb-rename   # feature branch only
```

## Report, LOG and PR
- Commit order: (1) the prompt file copied to `prompts/042-store-verb-rename.md` plus the test files only, with the fail-first output in the commit message; (2) the change; (3) `cargo fmt` if needed; (4) the LOG entry. Do not amend or force-push pushed commits.
- Append a `prompts/LOG.md` entry with the template at the top of `LOG.md`, heading `## 042-store-verb-rename, YYYY-MM-DD HH:MM`. It must have: Status, base commit, branch, commits, every file changed, the test SHA-256s (must match this prompt), fail-first counts, after-fix counts, the full `cargo test -p s3a-harness --no-fail-fast` counts with the names of any failures and whether they also fail on your base, every test/fixture/README/config edit with its reason (the "forced edits" list), the mutation table with results, new dependencies (expected: none), and the Windows result.
- After you push the branch and open the PR, update the entry's `Status:` line with the push state, branch and PR number in a final commit on the same branch.
- PR description: title `042: rename the Store verbs to list_verbs / get_actor_timeline (breaking, no aliases)`; body: what changed, the forced edits (file:line, old → new, why), the decisions it depends on, test counts before/after, mutation results, "New dependencies: none" (or the list), and "Do not merge before Ashley reviews". Push only the feature branch; never push to `main`; do not merge or tag.

## Acceptance test files (copy byte-for-byte)

### `crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs`
SHA-256 `ec10aa25bb30b012b06bba95748d1850e3f9f23a1243219ffdaa11064352a98b`

```rust
//! Prompt 042 acceptance test: the old store method names are gone from
//! every Rust source in the workspace. No alias, no forwarding wrapper,
//! no `#[deprecated]` shim, and no caller left on the old name.
//!
//! The two MCP tool *names* (JSON strings served by `tools/list`) are out
//! of scope here; prompt 044 renames them. This test therefore looks only
//! for the method forms `<name>(`, which a string literal does not contain.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_verbs_042_no_alias_test.rs`.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if entry.file_type().expect("file type").is_dir() {
            if name == "target" || name.starts_with('.') || name == "node_modules" {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn old_store_method_names_are_gone() {
    // Built with concat! so this file never matches its own needles.
    let needles = [
        concat!("list_academic", "_verbs("),
        concat!("get_researcher", "_timeline("),
    ];
    let mut files = Vec::new();
    rust_files(&workspace_root().join("crates"), &mut files);
    assert!(
        files.len() > 50,
        "walked too few Rust files ({}); wrong root?",
        files.len()
    );
    let mut hits = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).unwrap_or_default();
        for (i, line) in text.lines().enumerate() {
            for n in needles {
                if line.contains(n) {
                    hits.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "old store method names still present (no aliases allowed):\n{}",
        hits.join("\n")
    );
}

#[test]
fn new_store_method_names_are_declared_on_the_trait() {
    let store_rs = workspace_root()
        .join("crates")
        .join("s3a-harness")
        .join("src")
        .join("store.rs");
    let text = fs::read_to_string(&store_rs).expect("read store.rs");
    let trait_start = text.find("pub trait Store").expect("Store trait");
    let trait_body = &text[trait_start..];
    let trait_end = trait_body.find("\n}").expect("end of Store trait");
    let trait_body = &trait_body[..trait_end];
    assert!(trait_body.contains("fn list_verbs("));
    assert!(trait_body.contains("fn get_actor_timeline("));
    // Exactly the four store operations; no extra forwarding method.
    assert_eq!(trait_body.matches("fn ").count(), 4, "{trait_body}");
}
```

### `crates/s3a-harness/tests/store_verbs_042_test.rs`
SHA-256 `311aa98e29a47d1a331e7e3739fe3d6bbeecc836130d31b952e3d14b0fed5145`

```rust
//! Prompt 042 acceptance tests: the `Store` API uses the domain-neutral
//! names `list_verbs` and `get_actor_timeline`. Breaking rename: no
//! aliases, no wrappers that keep the old names.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/store_verbs_042_test.rs`.

use s3a_harness::{LocalStore, LrsStore, Store};
use s3a_pack_scholar::xapi::SCHOLAR_VERBS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("s3a_042_{}_{}_{}", tag, std::process::id(), n));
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

/// The only place this file builds a `LocalStore`. If a later prompt
/// changes the constructor, this one line is the forced edit.
fn local_store(path: &Path) -> LocalStore {
    LocalStore::new(path, false)
}

fn human_statement(id: &str, session: &str, object: &str) -> Value {
    json!({
        "id": id,
        "actor": { "mbox": "mailto:reviewer-042@example.org", "name": "Reviewer 042" },
        "verb": { "id": "https://ashecribb.dev/xapi/verbs/reviewed" },
        "object": { "id": object, "objectType": "Activity" },
        "context": { "registration": session }
    })
}

/// Compile-time check: both stores expose the new names through the trait.
#[allow(dead_code)]
fn trait_has_new_names(store: &dyn Store) {
    let _ = store.list_verbs();
    let _ = store.get_actor_timeline(None, None, None);
}

#[allow(dead_code)]
fn lrs_store_has_new_names(store: &LrsStore) {
    let _ = store.list_verbs();
    let _ = store.get_actor_timeline(None, None, None);
}

#[test]
fn case1_list_verbs_returns_every_registered_verb_in_order() {
    let dir = TempDir::new("verbs");
    let store = local_store(&dir.0.join("verbs.s3a"));
    let verbs = store.list_verbs().expect("list_verbs");
    assert_eq!(verbs.len(), SCHOLAR_VERBS.len(), "one entry per verb");
    for (got, want) in verbs.iter().zip(SCHOLAR_VERBS.iter()) {
        assert_eq!(got["iri"], want.iri);
        assert_eq!(got["label"], want.label);
        assert_eq!(got["verb_id"], want.verb_id);
        assert_eq!(got["verb_bit"], want.verb_bit);
    }
    // Listing verbs reads nothing from disk and must not create the file.
    assert!(!dir.0.join("verbs.s3a").exists());
}

#[test]
fn case2_get_actor_timeline_filters_by_session_from_the_file() {
    let dir = TempDir::new("timeline");
    let db = dir.0.join("timeline.s3a");
    let store = local_store(&db);
    let session_a = "0a0a0a0a-1111-4111-8111-000000000001";
    let session_b = "0b0b0b0b-2222-4222-8222-000000000002";
    store
        .record_xapi_statement(&human_statement(
            "00000000-0000-4000-8000-0000000000a1",
            session_a,
            "https://example.org/activity/a1",
        ))
        .expect("record a1");
    store
        .record_xapi_statement(&human_statement(
            "00000000-0000-4000-8000-0000000000b1",
            session_b,
            "https://example.org/activity/b1",
        ))
        .expect("record b1");
    store
        .record_xapi_statement(&human_statement(
            "00000000-0000-4000-8000-0000000000b2",
            session_b,
            "https://example.org/activity/b2",
        ))
        .expect("record b2");

    let a = store
        .get_actor_timeline(None, Some(session_a), None)
        .expect("timeline a");
    let b = store
        .get_actor_timeline(None, Some(session_b), None)
        .expect("timeline b");
    assert_eq!(a.len(), 1, "session A has one event");
    assert_eq!(b.len(), 2, "session B has two events");
    // Different input, different output: the session filter is applied
    // to the stored records, not ignored.
    assert_ne!(a, b);
    let a_session = a[0]["session_uuid"].as_str().unwrap().to_ascii_lowercase();
    assert_eq!(a_session, session_a.replace('-', ""));
    for e in &b {
        let s = e["session_uuid"].as_str().unwrap().to_ascii_lowercase();
        assert_eq!(s, session_b.replace('-', ""));
        assert_eq!(e["actor_type"], "human");
    }

    let all = store
        .get_actor_timeline(None, None, None)
        .expect("timeline all");
    assert_eq!(all.len(), 3, "no session filter returns every event");
}

#[test]
fn case3_get_actor_timeline_honours_limit() {
    let dir = TempDir::new("limit");
    let db = dir.0.join("limit.s3a");
    let store = local_store(&db);
    let session = "0c0c0c0c-3333-4333-8333-000000000003";
    for (i, obj) in ["c1", "c2", "c3"].iter().enumerate() {
        store
            .record_xapi_statement(&human_statement(
                &format!("00000000-0000-4000-8000-0000000000c{}", i + 1),
                session,
                &format!("https://example.org/activity/{obj}"),
            ))
            .expect("record");
    }
    let one = store
        .get_actor_timeline(None, Some(session), Some(1))
        .expect("limit 1");
    let two = store
        .get_actor_timeline(None, Some(session), Some(2))
        .expect("limit 2");
    assert_eq!(one.len(), 1);
    assert_eq!(two.len(), 2);
}

#[test]
fn case4_get_actor_timeline_on_missing_file_is_empty_and_creates_nothing() {
    let dir = TempDir::new("missing");
    let db = dir.0.join("never-written.s3a");
    let store = local_store(&db);
    let events = store
        .get_actor_timeline(None, None, None)
        .expect("timeline on missing file");
    assert!(events.is_empty());
    assert!(!db.exists());
}
```
