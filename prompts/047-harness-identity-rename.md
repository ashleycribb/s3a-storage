# 047: neutral harness identity: MCP server name, default db file, crate description (breaking, no aliases)

**DO NOT RUN until Ashley picks the names (decision D-047).** The tests embed Dave's proposals; if Ashley picks different names, Dave rewrites the tests and SHAs first.
| Item | Old | Proposed (Dave's choice) |
|---|---|---|
| MCP `serverInfo.name` and README `mcpServers` key | `s3a-academic-harness` | **`s3a-harness`** (the crate and binary name) |
| Default db file (`Sandbox::default_db`, `--db` default of `mcp`/`run`/`resume`/`doctor`/`eval`) | `scholar_lab.s3a` | **`harness.s3a`** (alternative for Ashley: no default at all, `--db` required) |
| `crates/s3a-harness/Cargo.toml` `description` (and the root README crate table) | `Publishable research-agent harness and Model Context Protocol (MCP) server for S3A` | **`Profile-based agent harness and Model Context Protocol (MCP) server for S3A`** |
Also for Ashley: editing 029's frozen test and golden fixture (lines below); every user's Claude/Cursor config that names `s3a-academic-harness` or relies on `scholar_lab.s3a` breaks.

Numbering note: on 2026-12-11 about 2:35 PM EST, `origin/main` was `23284e1` and its `prompts/` folder had 001–009, `LOG.md` entries up to 030 plus the named-agent (NA-*) entries, and Dave's prompt folder had 025–041. **040 is still left free on purpose** (reserved for the `mcp.rs` temp-dir sandbox fallback, not written yet). This series is **042–047**, one prompt per step 5–10 of `designs/harness-generalize-audit.md`, in this run order: 042 (step 5) → 043 (step 9) → 044 (step 6) → 045 (step 7) → 046 (step 8) → 047 (step 10). Before you start, re-read `prompts/LOG.md` and the `prompts/` folder; if this number is taken, stop and report it (do not renumber yourself; later prompts in the series refer to these numbers). Never edit a prompt file after it has been used.

Series: rename steps 5–10 of `designs/harness-generalize-audit.md`. This is **step 10**. Waits on: 042–046 merged on `main`.

This file is self-contained: the acceptance tests are embedded at the end, with their SHA-256. You need nothing else from Dave.

## Read first
- `prompts/README.md`, `prompts/LOG.md`
- `crates/s3a-harness/src/mcp.rs` `initialize` response (~375); `src/sandbox.rs` `Sandbox::new` (~58) and `default_db`; `src/main.rs` the five `db_filename` defaults and the `--db` help line (~142); `Cargo.toml`; both READMEs.
- The test files that ship with this prompt (embedded below). Copy them unchanged:
  - `harness_identity_047_no_alias_test.rs` to `crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs` (SHA-256 `f9bbe747cc7a94034309a72bf37ac0c164187169b74b3bd87ca52f597f84224c`)
  - `harness_identity_047_test.rs` to `crates/s3a-harness/tests/harness_identity_047_test.rs` (SHA-256 `e278bfc8ae4c2bb08bfcb2c5a28bbf38d0c5f409bf0b545b56d8ad041165d8c7`)

## Base and branch
Base: the latest `origin/main` **after 046 is merged**. Written and proven against `23284e1` + throwaway 042–046. Record the exact base SHA in the LOG and PR. The PR branches from and targets **`main`** in [ashleycribb/s3a-storage](https://github.com/ashleycribb/s3a-storage); never base it on another PR's branch (no stacked PRs: Ashley squash-merges). Branch name: `feat/047-harness-identity-rename`. One feature only.

## Why
Audit step 10: docs/CLI identity rename (crate description, README, default db filename, MCP server id), breaking, no aliases. NA-13 waits on the final command and server names.

## Goal
- `initialize` reports `serverInfo.name` = `s3a-harness` for every profile.
- `Sandbox::default_db()` is `<root>/harness.s3a`; the five CLI `db_filename` defaults and the `--db` help text say `harness.s3a`. No fallback to an existing `scholar_lab.s3a` file.
- `crates/s3a-harness/Cargo.toml` `description` = `Profile-based agent harness and Model Context Protocol (MCP) server for S3A`; the root `README.md` crate table row says the same.
- `crates/s3a-harness/README.md`: `mcpServers` key `s3a-harness`, `--db harness.s3a`, help text line 97.

## Expected forced edits (list every one in the LOG and PR with its reason)
Lines on `23284e1` (+042–046):
- **Existing 029 test (needs D-047):** `tests/mcp_core_split_test.rs` 377 (server name), 451, 455, 456, 569 (no db file created for stubs), 622, 623 (search tests create the default db): old strings → new strings only.
- `tests/protocol_and_sandbox_tests.rs` 225–231 (server name assertion); in-crate test `src/lib.rs` 432.
- **Golden fixture (needs D-047):** `tests/fixtures/029-scholar-mcp-golden.json` line 10 (`serverInfo.name`) only.
- `README.md` 24; `crates/s3a-harness/README.md` 50, 56, 97. `CHANGELOG.md` is history: do not edit.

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
- README title and intro prose ("S3A Research Agent Harness", "publishable research-agent harness ...") and `keywords` in `Cargo.toml`: not renamed here; list them for Ashley.
- `mcp`'s `--db` flag does not change which file `s3a_search_library` reads (it always uses `Sandbox::default_db`); observation only.

## Mutation checks (one at a time; each must make at least one of this prompt's tests fail; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | server name depends on the profile (old name for scholar) | case1, `old_identity_strings_are_gone` |
| M2 | sandbox default db keeps the old file name | case2, case3, `old_identity_strings_are_gone` |
| M3 | sandbox falls back to an existing old db file | `old_identity_strings_are_gone` |
| M4 | crate description not renamed | case4, `old_identity_strings_are_gone` |

## Expected results
**Fail-first:** On `23284e1` + 042–046 (and on bare `23284e1`) with only the two test files added:
- `harness_identity_047_test`: 0 passed, 4 failed (server name `s3a-academic-harness`; default db `scholar_lab.s3a`; search says `Database not found at '<root>/scholar_lab.s3a'`; old description).
- `harness_identity_047_no_alias_test`: 0 passed, 1 failed (hits in `main.rs`, `mcp.rs`, `sandbox.rs`, `lib.rs`, the two tests, the golden fixture, both READMEs, `Cargo.toml`).
With the change: 4/4 and 1/1.

**What Dave already checked:** Dave's throwaway reference passes both files with every earlier test in the series still passing; `mcp_core_split_test` 13/13 and `protocol_and_sandbox_tests` 14/14 with the listed edits; full harness suite on the box after all six: 351 passed, 8 failed, the same 8 environment failures as `23284e1` (314 passed, 8 failed); clippy (CI flags) and `cargo fmt --check` clean. M1–M4 killed as listed (M3 only by the source scan).

Also run: `cargo fmt --all -- --check`; `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings` (as Harness CI runs it); `cargo test -p s3a-harness --no-fail-fast` on your base **before** the change and again after, and list any failure with whether it also fails on the base. On Windows (native or `--target x86_64-pc-windows-gnu`), run this prompt's test files; if you cannot, say "Windows: not run" (do not claim it).

## Exact commands
```bash
git fetch origin
git switch -c feat/047-harness-identity-rename origin/main
git log -1 --format='%H %s'          # base: record it
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/base-harness.txt   # baseline before any change
cp <this file> prompts/047-harness-identity-rename.md
# create each test file from the blocks below at crates/s3a-harness/tests/<name>, then check:
sha256sum crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs crates/s3a-harness/tests/harness_identity_047_test.rs   # Windows: Get-FileHash -Algorithm SHA256 <file>
cargo test -p s3a-harness --test harness_identity_047_no_alias_test --test harness_identity_047_test --no-fail-fast 2>&1 | tee /tmp/failfirst.txt   # must fail as described
git add prompts/047-harness-identity-rename.md crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs crates/s3a-harness/tests/harness_identity_047_test.rs
git commit -m '047-harness-identity-rename: fail-first acceptance tests' -m "$(grep -E 'test result|could not compile|^error\[' /tmp/failfirst.txt)"
# ... make the change ...
cargo fmt --all -- --check
cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings
cargo test -p s3a-harness --test harness_identity_047_no_alias_test --test harness_identity_047_test --no-fail-fast
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/after-harness.txt
sha256sum crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs crates/s3a-harness/tests/harness_identity_047_test.rs   # unchanged
git push -u origin feat/047-harness-identity-rename   # feature branch only
```

## Report, LOG and PR
- Commit order: (1) the prompt file copied to `prompts/047-harness-identity-rename.md` plus the test files only, with the fail-first output in the commit message; (2) the change; (3) `cargo fmt` if needed; (4) the LOG entry. Do not amend or force-push pushed commits.
- Append a `prompts/LOG.md` entry with the template at the top of `LOG.md`, heading `## 047-harness-identity-rename, YYYY-MM-DD HH:MM`. It must have: Status, base commit, branch, commits, every file changed, the test SHA-256s (must match this prompt), fail-first counts, after-fix counts, the full `cargo test -p s3a-harness --no-fail-fast` counts with the names of any failures and whether they also fail on your base, every test/fixture/README/config edit with its reason (the "forced edits" list), the mutation table with results, new dependencies (expected: none), and the Windows result.
- After you push the branch and open the PR, update the entry's `Status:` line with the push state, branch and PR number in a final commit on the same branch.
- PR description: title `047: neutral harness identity: MCP server name, default db file, crate description (breaking, no aliases)`; body: what changed, the forced edits (file:line, old → new, why), the decisions it depends on, test counts before/after, mutation results, "New dependencies: none" (or the list), and "Do not merge before Ashley reviews". Push only the feature branch; never push to `main`; do not merge or tag.

## Acceptance test files (copy byte-for-byte)

### `crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs`
SHA-256 `f9bbe747cc7a94034309a72bf37ac0c164187169b74b3bd87ca52f597f84224c`

```rust
//! Prompt 047 acceptance test: the old harness identity strings are gone
//! from workspace source, tests, fixtures, configs and current docs. No
//! alias server name, no fallback db file name. `CHANGELOG.md` files are
//! history and are not scanned.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/harness_identity_047_no_alias_test.rs`.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if name == "target" || name == "node_modules" || name.starts_with('.') {
                continue;
            }
            walk(&p, out);
        } else if name != "CHANGELOG.md"
            && matches!(
                p.extension().and_then(|x| x.to_str()),
                Some("rs" | "json" | "md" | "toml" | "yml" | "yaml" | "ps1" | "sh")
            )
        {
            out.push(p);
        }
    }
}

#[test]
fn old_identity_strings_are_gone() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("docs"), &mut files);
    walk(&root.join(".github"), &mut files);
    files.push(root.join("README.md"));
    assert!(files.len() > 100, "scan found only {} files", files.len());
    let needles = [
        concat!("s3a-academic", "-harness"),
        concat!("scholar", "_lab.s3a"),
        concat!("Publishable research", "-agent harness"),
    ];
    let mut hits = Vec::new();
    for f in &files {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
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
        "old identity still present:\n{}",
        hits.join("\n")
    );
}
```

### `crates/s3a-harness/tests/harness_identity_047_test.rs`
SHA-256 `e278bfc8ae4c2bb08bfcb2c5a28bbf38d0c5f409bf0b545b56d8ad041165d8c7`

```rust
//! Prompt 047 acceptance tests: the harness identity is domain-neutral.
//! The MCP server reports `s3a-harness` for every profile, the sandbox's
//! default database file is `harness.s3a`, and the crate description no
//! longer calls the harness a research-agent harness. Clean breaking rename:
//! no alias server name and no fallback to the old file name.
//!
//! PROPOSED NAMES (need Ashley's pick before this prompt runs):
//! `s3a-harness`, `harness.s3a`, and the description string below.
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/harness_identity_047_test.rs`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use s3a_harness::{known_profile_ids, profile_for, Sandbox};
use serde_json::{json, Value};
use tempfile::tempdir;

const SERVER_NAME: &str = "s3a-harness";
const DEFAULT_DB_FILE: &str = "harness.s3a";
const DESCRIPTION: &str =
    "Profile-based agent harness and Model Context Protocol (MCP) server for S3A";

fn old_server_name() -> &'static str {
    concat!("s3a-academic", "-harness")
}

fn old_db_file() -> &'static str {
    concat!("scholar", "_lab.s3a")
}

fn run_mcp(profile: &str, root: &Path, requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_s3a-harness"))
        .args([
            "mcp",
            "--profile",
            profile,
            "--root",
            root.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn s3a-harness mcp");
    let mut stdin = child.stdin.take().unwrap();
    let payload: String = requests
        .iter()
        .map(|r| format!("{}\n", serde_json::to_string(r).unwrap()))
        .collect();
    let w = std::thread::spawn(move || {
        let _ = stdin.write_all(payload.as_bytes());
    });
    let out = child.wait_with_output().expect("wait");
    w.join().unwrap();
    assert!(
        out.status.success(),
        "{profile}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

fn initialize() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2024-11-05",
        "capabilities": {},
        "clientInfo": {"name": "test-047", "version": "0"}
    }})
}

#[test]
fn case1_every_profile_reports_the_neutral_server_name() {
    for id in known_profile_ids() {
        let p = profile_for(*id).id().as_str();
        let root = tempdir().unwrap();
        let lines = run_mcp(p, root.path(), &[initialize()]);
        let init = lines
            .iter()
            .find(|v| v["id"] == 1)
            .unwrap_or_else(|| panic!("{p}: no initialize response"));
        assert_eq!(init["result"]["serverInfo"]["name"], SERVER_NAME, "{p}");
        assert!(!init.to_string().contains(old_server_name()), "{p}");
    }
}

#[test]
fn case2_sandbox_default_db_is_the_neutral_file() {
    let a = tempdir().unwrap();
    let b = tempdir().unwrap();
    let sa = Sandbox::new(a.path(), false).unwrap();
    let sb = Sandbox::new(b.path(), false).unwrap();
    assert_eq!(
        sa.default_db().file_name().unwrap().to_str().unwrap(),
        DEFAULT_DB_FILE
    );
    // Different root, different path: the file sits inside the given root.
    assert_eq!(sa.default_db(), sa.root().join(DEFAULT_DB_FILE));
    assert_eq!(sb.default_db(), sb.root().join(DEFAULT_DB_FILE));
    assert_ne!(sa.default_db(), sb.default_db());
    assert!(!sa.root().join(old_db_file()).exists());
}

#[test]
fn case3_scholar_search_reads_the_neutral_default_db() {
    // With no database present, the scholar search names the file it looked
    // for. It must be the neutral default inside the given root.
    let root = tempdir().unwrap();
    let lines = run_mcp(
        "scholar",
        root.path(),
        &[
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "s3a_search_library", "arguments": {}
            }}),
        ],
    );
    let resp = lines
        .iter()
        .find(|v| v["id"] == 2)
        .expect("search response");
    let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(text.contains(DEFAULT_DB_FILE), "{text}");
    assert!(!text.contains(old_db_file()), "{text}");
}

#[test]
fn case4_crate_description_is_neutral() {
    assert_eq!(env!("CARGO_PKG_DESCRIPTION"), DESCRIPTION);
}
```
