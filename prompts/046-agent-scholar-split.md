# 046: split agent.rs: paper registration, evidence links, TA pedagogy and literature actions move to agent_scholar.rs

**Names for Ashley to confirm before running (D-046, Dave's choice):** new module **`agent_scholar`** (`src/agent_scholar.rs`, following the existing `mcp_scholar.rs`) and extension trait **`ScholarLoopExt`** (following `s3a_pack_scholar::ScholarCrudExt`). Everything else keeps its current name.

Numbering note: on 2026-12-11 about 2:35 PM EST, `origin/main` was `23284e1` and its `prompts/` folder had 001–009, `LOG.md` entries up to 030 plus the named-agent (NA-*) entries, and Dave's prompt folder had 025–041. **040 is still left free on purpose** (reserved for the `mcp.rs` temp-dir sandbox fallback, not written yet). This series is **042–047**, one prompt per step 5–10 of `designs/harness-generalize-audit.md`, in this run order: 042 (step 5) → 043 (step 9) → 044 (step 6) → 045 (step 7) → 046 (step 8) → 047 (step 10). Before you start, re-read `prompts/LOG.md` and the `prompts/` folder; if this number is taken, stop and report it (do not renumber yourself; later prompts in the series refer to these numbers). Never edit a prompt file after it has been used.

Series: rename steps 5–10 of `designs/harness-generalize-audit.md`. This is **step 8**. Waits on: 042–045 merged on `main`.

This file is self-contained: the acceptance tests are embedded at the end, with their SHA-256. You need nothing else from Dave.

## Read first
- `prompts/README.md`, `prompts/LOG.md`
- `crates/s3a-harness/src/agent.rs` (whole file, 504 lines on `23284e1`) and the `pub use agent::{...}` block in `src/lib.rs` (~49–53).
- Callers: `src/main.rs` `run_autonomous_loop_demo` (~686, ~728) and `examples/research_agent_session.rs` (~51).
- The test files that ship with this prompt (embedded below). Copy them unchanged:
  - `agent_split_046_source_test.rs` to `crates/s3a-harness/tests/agent_split_046_source_test.rs` (SHA-256 `1b3873a14a7797f3531ee5099377f2c82c1757b686804368293b43ccfd75a2ff`)
  - `agent_split_046_test.rs` to `crates/s3a-harness/tests/agent_split_046_test.rs` (SHA-256 `94cb25f67ef94a41c2ccd833dfab40425761de9561ebe6953296f995f6d8d7a4`)

## Base and branch
Base: the latest `origin/main` **after 045 is merged**. Written and proven against `23284e1` + throwaway 042–045. Record the exact base SHA in the LOG and PR. The PR branches from and targets **`main`** in [ashleycribb/s3a-storage](https://github.com/ashleycribb/s3a-storage); never base it on another PR's branch (no stacked PRs: Ashley squash-merges). Branch name: `feat/046-agent-scholar-split`. One feature only.

## Why
Audit step 8: gates, confidence tiers and existence preflight stay in core; `register_paper`, literature actions and TA pedagogy move to the scholar side. NA-12 and NA-13 wait on this so they land on the final layout. Pure move: no behaviour change.

## Goal
- New file `src/agent_scholar.rs`, `pub mod agent_scholar;` in `lib.rs`. Move into it, unchanged: `enum TaGuidance`, and the two remaining `TA_VERB_*` consts (`TA_VERB_PROVIDED_ANALOGY`, `TA_VERB_REDIRECTED`). (`ResearchAction`, `TA_VERB_APPROVED_DRAFT`, `TA_VERB_ESCALATED`, and `GateRejectionLog` were already removed on `main` in #324; Ashley approved this rework on 2026-12-18.)
- In it, `pub trait ScholarLoopExt` with the four methods moved out of `impl ResearchLoopEngine`, same signatures (no `pub`): `raise_hand_to_ta`, `record_ta_decision`, `register_paper` (keep its `#[allow(clippy::too_many_arguments)]`), `link_evidence`; and `impl ScholarLoopExt for ResearchLoopEngine` with today's bodies.
- `agent.rs` keeps `EpistemicConfidenceTier`, `HallucinationRisk`, `GateStatus`, `HumanGateRequest`, `ResearchLoopEngine` and its other methods; its production code no longer contains the moved items, `AcademicPaperRecord` or `ResearchGraphEdgeRecord`.
- `lib.rs`: `pub use agent::{...}` without the moved names; `pub use agent_scholar::{ScholarLoopExt, TaGuidance, TA_VERB_PROVIDED_ANALOGY, TA_VERB_REDIRECTED};`. The old module path `s3a_harness::agent::TaGuidance` etc. no longer exists (no alias there).
- Callers that use the four methods import `ScholarLoopExt`.

## Expected forced edits (list every one in the LOG and PR with its reason)
- `src/main.rs` import line (`ScholarLoopExt`); `examples/research_agent_session.rs` import line.
- No existing test uses the moved items (checked on `23284e1`), so none should need an edit. If one does, flag it.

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
Report these as observations (file:line on your base), do not change them:
- The core gate still treats the TA "approved draft" verb as an approval: `agent.rs` `record_human_decision_with_gate` uses `VERB_ID_TA_APPROVED_DRAFT` (the 046 source test deliberately allows it).
- `HallucinationRisk::CurriculumContradiction` (TA pedagogy) is a variant of a core enum.
- `record_ai_step` / `record_human_decision` still write scholar tiles through `ScholarCrudExt`.
- The `ResearchLoopEngine` type name (audit line 52).

## Mutation checks (one at a time; each must make at least one of this prompt's tests fail; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | a dead `register_paper` left behind in `agent.rs` | `core_agent_module_has_no_scholar_items` |
| M2 | `raise_hand_to_ta` ignores the risk | case2 |
| M3 | `register_paper` ignores `is_oa` | case3 |
| M4 | `link_evidence` ignores `predicate_id` | case4 |
| M5 | `TA_VERB_REDIRECTED` set to `VERB_ID_TA_PROVIDED_ANALOGY` | case1 |

## Expected results
**Fail-first:** On `23284e1` + 042–045 with only the two test files added:
- `agent_split_046_test`: does not compile (`E0432` unresolved import `s3a_harness::agent_scholar`).
- `agent_split_046_source_test`: 0 passed, 2 failed (`agent_scholar.rs` missing; `agent.rs` still has the scholar items).
With the change: 4/4 and 2/2.

**What Dave already checked:** Dave's throwaway reference passes both files and keeps every earlier test in the series passing; M1–M5 killed as listed; full harness suite shows only the same 8 environment failures as `23284e1`.

Also run: `cargo fmt --all -- --check`; `cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings` (as Harness CI runs it); `cargo test -p s3a-harness --no-fail-fast` on your base **before** the change and again after, and list any failure with whether it also fails on the base. On Windows (native or `--target x86_64-pc-windows-gnu`), run this prompt's test files; if you cannot, say "Windows: not run" (do not claim it).

## Exact commands
```bash
git fetch origin
git switch -c feat/046-agent-scholar-split origin/main
git log -1 --format='%H %s'          # base: record it
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/base-harness.txt   # baseline before any change
cp <this file> prompts/046-agent-scholar-split.md
# create each test file from the blocks below at crates/s3a-harness/tests/<name>, then check:
sha256sum crates/s3a-harness/tests/agent_split_046_source_test.rs crates/s3a-harness/tests/agent_split_046_test.rs   # Windows: Get-FileHash -Algorithm SHA256 <file>
cargo test -p s3a-harness --test agent_split_046_source_test --test agent_split_046_test --no-fail-fast 2>&1 | tee /tmp/failfirst.txt   # must fail as described
git add prompts/046-agent-scholar-split.md crates/s3a-harness/tests/agent_split_046_source_test.rs crates/s3a-harness/tests/agent_split_046_test.rs
git commit -m '046-agent-scholar-split: fail-first acceptance tests' -m "$(grep -E 'test result|could not compile|^error\[' /tmp/failfirst.txt)"
# ... make the change ...
cargo fmt --all -- --check
cargo clippy -p s3a-harness --no-deps --all-targets -- -D warnings
cargo test -p s3a-harness --test agent_split_046_source_test --test agent_split_046_test --no-fail-fast
cargo test -p s3a-harness --no-fail-fast 2>&1 | tee /tmp/after-harness.txt
sha256sum crates/s3a-harness/tests/agent_split_046_source_test.rs crates/s3a-harness/tests/agent_split_046_test.rs   # unchanged
git push -u origin feat/046-agent-scholar-split   # feature branch only
```

## Report, LOG and PR
- Commit order: (1) the prompt file copied to `prompts/046-agent-scholar-split.md` plus the test files only, with the fail-first output in the commit message; (2) the change; (3) `cargo fmt` if needed; (4) the LOG entry. Do not amend or force-push pushed commits.
- Append a `prompts/LOG.md` entry with the template at the top of `LOG.md`, heading `## 046-agent-scholar-split, YYYY-MM-DD HH:MM`. It must have: Status, base commit, branch, commits, every file changed, the test SHA-256s (must match this prompt), fail-first counts, after-fix counts, the full `cargo test -p s3a-harness --no-fail-fast` counts with the names of any failures and whether they also fail on your base, every test/fixture/README/config edit with its reason (the "forced edits" list), the mutation table with results, new dependencies (expected: none), and the Windows result.
- After you push the branch and open the PR, update the entry's `Status:` line with the push state, branch and PR number in a final commit on the same branch.
- PR description: title `046: split agent.rs: paper registration, evidence links, TA pedagogy and literature actions move to agent_scholar.rs`; body: what changed, the forced edits (file:line, old → new, why), the decisions it depends on, test counts before/after, mutation results, "New dependencies: none" (or the list), and "Do not merge before Ashley reviews". Push only the feature branch; never push to `main`; do not merge or tag.

## Acceptance test files (copy byte-for-byte)

### `crates/s3a-harness/tests/agent_split_046_source_test.rs`
SHA-256 `1b3873a14a7797f3531ee5099377f2c82c1757b686804368293b43ccfd75a2ff`

```rust
//! Prompt 046 acceptance test: the core research loop module `agent.rs`
//! keeps gates, confidence tiers and existence preflight, and no longer
//! contains paper registration, evidence links, or Teacher Assistant pedagogy.
//! Those live in `agent_scholar.rs`.
//!
//! Reworked for #324 (`ResearchAction`, `TA_VERB_APPROVED_DRAFT`,
//! `TA_VERB_ESCALATED`, and `GateRejectionLog` were removed on main in #324).
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/agent_split_046_source_test.rs`.

use std::fs;
use std::path::PathBuf;

fn prod_src(file: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(file);
    let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
    let cut = text.find("#[cfg(test)]").unwrap_or(text.len());
    text[..cut].to_string()
}

/// The core gate still treats the Teacher Assistant "approved draft" verb
/// as an approval (`VERB_ID_TA_APPROVED_DRAFT` in
/// `record_human_decision_with_gate`); that coupling is out of scope here
/// and is not checked.
const SCHOLAR_ITEMS: [&str; 8] = [
    "fn register_paper",
    "fn link_evidence",
    "fn raise_hand_to_ta",
    "fn record_ta_decision",
    "enum TaGuidance",
    "TA_VERB_",
    "AcademicPaperRecord",
    "ResearchGraphEdgeRecord",
];

#[test]
fn core_agent_module_has_no_scholar_items() {
    let core = prod_src("agent.rs");
    for keep in [
        "pub struct ResearchLoopEngine",
        "pub enum EpistemicConfidenceTier",
        "fn preflight_check",
        "fn request_human_gate",
    ] {
        assert!(core.contains(keep), "agent.rs lost core item {keep}");
    }
    let hits: Vec<&str> = SCHOLAR_ITEMS
        .iter()
        .copied()
        .filter(|n| core.contains(n))
        .collect();
    assert!(
        hits.is_empty(),
        "agent.rs still has scholar items: {hits:?}"
    );
}

#[test]
fn scholar_agent_module_has_the_scholar_items() {
    let scholar = prod_src("agent_scholar.rs");
    for n in SCHOLAR_ITEMS {
        assert!(scholar.contains(n), "agent_scholar.rs is missing {n}");
    }
    assert!(scholar.contains("pub trait ScholarLoopExt"));
}
```

### `crates/s3a-harness/tests/agent_split_046_test.rs`
SHA-256 `94cb25f67ef94a41c2ccd833dfab40425761de9561ebe6953296f995f6d8d7a4`

```rust
//! Prompt 046 acceptance tests: the scholar parts of the research loop
//! (paper registration, evidence links, and Teacher Assistant pedagogy) live
//! in the scholar module `agent_scholar` and are reached through the
//! `ScholarLoopExt` trait. Behaviour is unchanged.
//!
//! Reworked for #324 (`ResearchAction`, `TA_VERB_APPROVED_DRAFT`, and
//! `TA_VERB_ESCALATED` were removed on main in #324).
//!
//! Copy this file unchanged to
//! `crates/s3a-harness/tests/agent_split_046_test.rs`.

use s3a_engine::{MmapReader, QuerySieve, S3ACrudEngine};
use s3a_harness::agent_scholar::{
    ScholarLoopExt, TaGuidance, TA_VERB_PROVIDED_ANALOGY, TA_VERB_REDIRECTED,
};
use s3a_harness::{HallucinationRisk, ResearchLoopEngine};
use s3a_pack_scholar::xapi::{VERB_ID_TA_PROVIDED_ANALOGY, VERB_ID_TA_REDIRECTED};
use s3a_pack_scholar::ScholarQueryExt;
use tempfile::tempdir;

fn db(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("split_046.s3a")
}

fn engine_at(dir: &std::path::Path) -> S3ACrudEngine {
    let engine = S3ACrudEngine::open_or_create(db(dir)).expect("engine");
    engine.enable_addon(s3a_core::ADDON_EDU).expect("addon");
    engine
}

#[test]
fn case1_ta_verbs_keep_their_frozen_ids() {
    assert_eq!(TA_VERB_PROVIDED_ANALOGY, VERB_ID_TA_PROVIDED_ANALOGY);
    assert_eq!(TA_VERB_REDIRECTED, VERB_ID_TA_REDIRECTED);
}

#[test]
fn case2_raise_hand_to_ta_depends_on_the_risk() {
    let loop_engine = ResearchLoopEngine::new([1, 2], 46);
    let analogy = loop_engine.raise_hand_to_ta(
        HallucinationRisk::UnverifiedAnalogy {
            proposed_analogy: "x".into(),
        },
        "q",
        "d",
        None,
    );
    let other = loop_engine.raise_hand_to_ta(
        HallucinationRisk::UnboundEntity { entity_hash: 7 },
        "q",
        "d",
        None,
    );
    assert!(
        matches!(analogy, TaGuidance::ProvideAlternativeAnalogy { .. }),
        "{analogy:?}"
    );
    assert!(
        matches!(other, TaGuidance::EscalateToOfficeHours { .. }),
        "{other:?}"
    );
    let given = loop_engine.raise_hand_to_ta(
        HallucinationRisk::UnboundEntity { entity_hash: 7 },
        "q",
        "d",
        Some(TaGuidance::ApproveDraft),
    );
    assert_eq!(given, TaGuidance::ApproveDraft);
}

#[test]
fn case3_register_paper_writes_the_given_paper() {
    let dir = tempdir().unwrap();
    let engine = engine_at(dir.path());
    let loop_engine = ResearchLoopEngine::new([3, 4], 46);
    loop_engine
        .register_paper(
            &engine,
            0x0460_0000_0000_0001,
            [0.2, 0.3, 0.4],
            11,
            2019,
            5,
            true,
        )
        .unwrap();
    loop_engine
        .register_paper(
            &engine,
            0x0460_0000_0000_0002,
            [0.7, 0.8, 0.9],
            22,
            2023,
            6,
            false,
        )
        .unwrap();
    drop(engine);
    let reader = MmapReader::open(db(dir.path())).unwrap();
    let sieve = QuerySieve::new(&reader);
    let mut got: Vec<(u64, u16, u32, u16)> = sieve
        .query_academic_papers_3d([0.0; 3], [1.0; 3], 0, u16::MAX)
        .into_iter()
        .map(|(p, _)| (p.paper_id, p.year, p.citation_count, p.open_access_flag))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (0x0460_0000_0000_0001, 2019, 11, 1),
            (0x0460_0000_0000_0002, 2023, 22, 0)
        ]
    );
}

#[test]
fn case4_link_evidence_writes_the_given_edge() {
    let dir = tempdir().unwrap();
    let engine = engine_at(dir.path());
    let loop_engine = ResearchLoopEngine::new([5, 6], 46);
    loop_engine
        .link_evidence(&engine, 0x46A, 0x46B, 3, 0.5)
        .unwrap();
    loop_engine
        .link_evidence(&engine, 0x46C, 0x46D, 4, 0.25)
        .unwrap();
    drop(engine);
    let reader = MmapReader::open(db(dir.path())).unwrap();
    let sieve = QuerySieve::new(&reader);
    let a = sieve.query_research_graph(Some(0x46A), None);
    let c = sieve.query_research_graph(Some(0x46C), None);
    assert_eq!(a.len(), 1);
    assert_eq!(c.len(), 1);
    assert_eq!((a[0].0.object_hash, a[0].0.predicate_id), (0x46B, 3));
    assert_eq!((c[0].0.object_hash, c[0].0.predicate_id), (0x46D, 4));
}
```
