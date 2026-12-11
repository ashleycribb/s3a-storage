# NA-09: `agent list` shows a read-only summary per agent: seal state, charter, memory and amendments, rubrics, assessments and signature status, limits, contracts, certificates, manifest

Series: **named agents** (the trustworthy-agent file), prompt NA-09 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-09-agent-list-summary.md`. Branch: `feat/na-09-agent-list-summary`. Log heading: `## NA-09-agent-list-summary, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-09` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 014/021/022/023/030 (merged).
- **NA-02** memory amendments, **NA-03** limits, **NA-04** contracts, **NA-05** certificates, **NA-07** manifest (the summary counts their streams).

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `014` through `030` and `NA-01` through `NA-08`; `AGENTS.md` if present
- `crates/s3a-harness/src/main.rs` `run_agent_file_cli` `"list"` branch: today it prints one line per agent: `<name>\tagent_id=0x…\tflags=[…]\tversion=<n>`, and `--json` prints `Vec<NamedAgentSummary>`
- `crates/s3a-harness/src/named_agent.rs` `NamedAgentSummary`, `list_named_agent_files` (read only; do not change the struct)
- `crates/s3a-harness/tests/named_agent_files_test.rs` (must pass unedited)
- the load functions of every stream: `load_agent_charter_with_manual`, `load_agent_memory`, `load_effective_agent_memory`, `load_agent_assessments`, `load_agent_limits`, `load_job_contracts`, `load_job_certificates`, `load_agent_manifest`; `verify_sealed_archive`

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

Ashley's "what's left" list included showing charter, memory, and assessment on `agent list`. With NA-02 to NA-07 the file holds much more. A human should see, per agent, what the file contains and whether it verifies, without opening eight commands. This is read-only: counts and statuses, no scores, no combined numbers, no verdict.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Goal

1. **Library**: a new `crates/s3a-harness/src/agent_summary.rs` with `summarize_named_agent(root, name) -> Result<AgentFileSummary, StoreError>` and `list_named_agent_summaries(root) -> Vec<AgentSummaryRow>` where each row is `Ok(AgentFileSummary)` or `Unverifiable { name, reason }` (one bad file must not hide the others). `AgentFileSummary` (serde) holds:
   - `sealed: bool`
   - `charter`: `present`, `tools_count`, `has_job_manual`
   - `memory`: `long_term_entries`, `short_term_sessions`, `short_term_entries`, `amendments` `{forget, correct, summarize}`
   - `rubric_versions`
   - `assessments`: `self_count`, `human_count`, `human_signed_verified`, `human_signed_key_revoked`, `human_signed_key_not_registered`, `human_unsigned`
   - `limits`: `present`, `current_seq`
   - `contracts`: `count`, `principal_verified`, `principal_not_verified`, `unsigned`
   - `certificates`: `count`, `self_reported`, `human_verified`, `human_not_verified`
   - `manifest`: `present`, `profile_id` (string from the manifest, or `null`)
   Counts only. No score values, averages, or totals of scores.
2. **CLI** `agent list` (keep the existing first line **byte-identical** so existing tests and scripts still work):
   - after each existing line, print one indented summary line, for example: `  sealed=no charter=yes(3 tools) memory=long:4 short:2/5 amend:1/0/0 rubrics=1 assess=self:1 human:2(signed-verified:1 unsigned:1) limits=v0 contracts=1(verified:1) certs=1(human-verified:1) manifest=scholar` (exact field order and spelling as you implement it; document it in the README and pin it in the tests).
   - an unverifiable file prints its normal first line if Tile 18 loads (or `<name>\tTile 18 unreadable`), then `  integrity=unverifiable (<reason>)`, and after listing every agent the command exits 1.
   - `--json`: each element keeps every existing `NamedAgentSummary` key and value unchanged and adds `"summary": {…}` or `"integrity_error": "<reason>"`. Use `#[serde(flatten)]` on a wrapper; do not edit `NamedAgentSummary`.
   - `agent list --no-summary` prints exactly today's output (for scripts).
3. Read-only: listing writes nothing (agent files, registry, client identity unchanged byte-for-byte and by mtime).

## Out of scope (do not build)

- Any score display, ranking, sorting by quality, or "health" score
- Changing `NamedAgentSummary`, `list_named_agent_files`, or any stream's format
- A new top-level command
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/agent_list_summary_test.rs` and commit it **before** any implementation. Build three agents through the built binary: one fully populated (charter, memory with one forget, rubric, self and human assessments with one signed, limits, signed contract, human certificate, manifest), one bare from `agent init` with a non-scholar profile chosen from `known_profile_ids()` at runtime, and one whose amendment stream is tampered. On current main these tests must fail. Record the failure.

Required cases:

1. **Counts match the file.** For the populated agent, every summary field equals what the test computes by reading the documents directly with `list_all_documents` / `read_document_record` (not by calling the summary code).
2. **First line unchanged.** Each agent's first output line equals the line today's code prints (compute the expected line from Tile 18 values in the test, in today's format); `--no-summary` output equals today's full output; `named_agent_files_test` passes unedited.
3. **JSON keeps old keys.** Every key and value of `NamedAgentSummary` is present and unchanged in each `--json` element; `summary` is present for good files.
4. **One bad file does not hide others.** With the tampered agent present: both good agents are listed with summaries; the bad one shows `integrity=unverifiable (…)`; exit code 1; `--json` has `integrity_error` for it.
5. **Signature statuses.** Revoke the human's key: the summary moves the signed assessment from verified to key_revoked and the contract from verified to not verified; nothing else changes.
6. **Read-only.** Bytes and mtimes of all agent files, `humans/registry.s3a`, and `client/identity.s3a` unchanged after `agent list` and `agent list --json`.
7. **No verdict.** Output contains none of `score`, `overall`, `average`, `pass`, `approved`, `healthy` (case-insensitive) outside agent names.
8. **Bare agent.** The non-scholar bare agent shows `charter=no`, zero counts, `limits=none`, `manifest=none` (whatever exact tokens you document), and `sealed=no`.

A test that only checks exit codes or help text is not enough.

## Implementation rules

- One feature only. No stubs, no default or example data in production code, no fallbacks, no invented defaults. A missing value is an error or an explicit empty, never a placeholder.
- Use `s3a_engine::document` for every Tile 23 read and write. Do not hand-roll tile bytes or add a second document format.
- Reuse existing helpers instead of copying them: `agent_memory::{sha256_hex, now_ms, parse_seq_filename, normalize_session_uuid}`, `named_agent::{agent_file_path, load_matching_tile18_record, format_agent_id, ensure_agent_file_writable}`, `human_keys::{validate_human_id, load_signing_key_file, load_human_keys, normalize_and_validate_pubkey_hex}`. You may move shared stream-verification code into a private helper, but every existing test must still pass **unedited** and existing behavior must not change.
- Do not expose anything new through the MCP dispatcher, `ToolRegistry`, the viewer, or any agent-facing tool. The only write paths are the library API and the CLI a human runs.
- Windows-safe: paths with `Path::join`, no shell-outs, permission checks only under `#[cfg(unix)]`. Ashley runs Antigravity on Windows (`x86_64-pc-windows-gnu`).
- `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings` clean for your files (report any pre-existing warning in files you did not touch), and `rustfmt --check` on every touched `.rs` file.
- `cargo test -p s3a-harness --no-fail-fast` passes apart from the pre-existing failures. Also run `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry` and report counts. Do not mark anything `#[ignore]`.
- No new dependencies unless this prompt names one.

### Pre-existing failures (do not fix, do not hide)

Run the suite on your base before you change anything and write down exactly what fails. Expected, and not yours to fix:

- `cargo test -p s3a-harness`: 2 failures in `gate_approval_verbs_tests` (`gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`).
- `cargo test -p s3a-spec-vectors`: `spec_fields_check::structured_spec_fields_match_code_bidirectionally` has failed since 029.
- `cargo fmt --all --check`: diffs in `crates/s3a-cli/tests/folder_pack_extract.rs` and `crates/s3a-pack-scholar/tests/scholar_schema_contract.rs` (Dave's 039 fixes these; if 039 has merged, they are gone).
- The dependency-advisory CI check (cargo audit / deny) is red on main for reasons outside this crate.
- On some Linux machines `proxy_tests::test_sandbox_env_contains_no_secrets` fails with "Permission denied (os error 13)"; it is machine-specific.

Report the same list after your change, with counts. Anything new that fails is yours.

## Mutation checks (required)

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test agent_list_summary_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Count forgotten memory entries as long-term entries removed (subtract them). Case 1 must fail.
2. Change the first line format (for example add the summary on the same line). Case 2 must fail.
3. Rename a `NamedAgentSummary` key in JSON. Case 3 must fail.
4. Abort the whole list on the first unverifiable file. Case 4 must fail.
5. Exit 0 when a file is unverifiable. Case 4 must fail.
6. Cache signature status instead of recomputing from the registry. Case 5 must fail.
7. Add an `average_score` field. Case 7 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test agent names, memory texts, human ids, and seeds and report the result (the expected answer is zero matches in files you touched). Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-09-agent-list-summary` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/agent_list_summary_test.rs` only (plus this prompt file at `prompts/named-agents/NA-09-agent-list-summary.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/agent_summary.rs` (new), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (the summary line format), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-09-agent-list-summary, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified; `NamedAgentSummary` and `list_named_agent_files` unchanged; the first output line and `--no-summary` output are unchanged; listing writes nothing.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-09-agent-list-summary`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
