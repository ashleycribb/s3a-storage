# NA-06: Settlement/clearing checker: a separate, read-only comparison of contract vs certificate vs audit log that produces a report; never moves money; a human decides

Series: **named agents** (the trustworthy-agent file), prompt NA-06 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-06-clearing-report.md`. Branch: `feat/na-06-clearing-report`. Log heading: `## NA-06-clearing-report, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-06` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- **NA-04 job contract** and **NA-05 job certificate** (and through them NA-01, NA-03, 030).

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `NA-01` through `NA-05`; `AGENTS.md` if present
- `crates/s3a-harness/src/job_contract.rs`, `job_certificate.rs`, `agent_limits.rs`, `client_identity.rs`, `agent_charter.rs` (the load functions only)
- `crates/s3a-harness/src/enforcement.rs`: `AuditEntry` fields (`seq`, `timestamp`, `agent_id`, `action`, `target`, `class`, `decision`, `reason`, `signed_off_by`, `prev_hash`, `hash`) and `AuditLog::verify_chain`. On `c5528b2` the MCP gate passes `now` as **Unix seconds** (`mcp.rs` around line 607, `.as_secs()`); contracts use milliseconds. Confirm this in the code you are on; if the unit differs or cannot be determined, do not compare times and say so in the report output and the log.
- `crates/s3a-harness/src/profile.rs`: `records_financial_data` (stays false)

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

The last step of the trust chain: before anyone treats a job as done (or pays for it, outside S3A), a checker that is **not** the working agent compares three things — what was agreed (contract), what was reported (certificate), and what the gate actually logged (audit log) — and lists every match and mismatch. That is "clearing" in the sense of reconciling records. It produces a report. It never writes to any record, never decides, and never moves money: there is no money anywhere in S3A. A human reads the report and decides.

Separation: the checker is a human-run CLI and library function. It is not an MCP tool, not in `ToolRegistry`, not callable by an agent, and it opens every file read-only.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## What the checker reads (all read-only)

- The agent file: Tile 18, charter, limits, contracts and contract signatures, certificates and certificate signatures (through the existing load functions, which verify and fail closed).
- `<root>/client/identity.s3a` (NA-01).
- The audit log named by the certificate's `audit.path`, or by `--audit <path>` (root-relative; resolved with `Sandbox::resolve_read_path`). If both exist and differ, check both and report each. The chain must verify with `AuditLog::verify_chain`; if the file's current SHA-256 differs from the certificate's `audit.file_sha256`, that is a finding (the log changed after certification), and the comparison then uses the current file.
- Evidence files named in certificates, re-hashed now.

If any **record** fails verification, the checker prints no report and exits non-zero (fail closed). Mismatches between records are not errors: they are findings.

## Report

`pub fn clear_job(root, name, job_id, audit_override: Option<&str>, audit_agent_ids: &[String]) -> Result<ClearingReport, StoreError>` in a new `crates/s3a-harness/src/clearing.rs`. The report holds:

- `inputs`: contract seq, `contract_sha256`, principal signature status; each certificate (seq, author label, signature status, `certificate_sha256`); each audit log (path, `file_sha256`, entry count, chain status); client identity seq/hash now.
- `findings`: a list of `{ "kind": "<kind>", "detail": "<text built from the records>", "refs": [ … ] }` in a deterministic order (by kind, then refs). Kinds (exact strings; one per distinct problem):
  - `no_certificate`, `certificate_self_reported`, `no_audit_log`
  - `contract_signature_not_verified` (key revoked or not registered now)
  - `audit_action_outside_contract_tools` (an `Allow` audit entry for this agent whose `action` is not in the contract's `tools`)
  - `audit_denied_entries` (count of `Deny` entries for this agent; information)
  - `audit_human_only_actions` (entries with `class` `human_only`, listing `signed_off_by`; information)
  - `audit_outside_time_window` (an entry for this agent outside `starts_at_ms..ends_at_ms`, after converting units; omitted with a note if units cannot be confirmed)
  - `certificate_tool_without_audit_entry` (a `tools_used` tool with no `Allow` audit entry for this agent)
  - `audit_action_not_in_certificate` (an `Allow` action for this agent that no work item lists)
  - `evidence_missing`, `evidence_changed` (file gone, or SHA-256 now differs from the certificate)
  - `audit_log_changed_since_certificate`
  - `client_identity_changed`, `charter_changed`, `limits_changed` (pins from NA-04 no longer current)
  - `open_items_reported` (the certificate lists open items)
- `matched`: counts only (`tools_matched`, `evidence_unchanged`, `audit_entries_considered`).

Which audit entries belong to this agent: match `AuditEntry.agent_id` against the identifiers the harness actually uses for this agent. On `c5528b2` MCP uses `mcp-agent-<id>`; a named agent has no runtime id yet (NA-13 adds one). Implement the match as an explicit list the human passes with `--audit-agent-id <id>` (repeatable; required whenever an audit log is checked), and record the ids used in `inputs`. Never guess an id.

No verdict anywhere: no `pass`, `clear`, `cleared`, `settled`, `ok`, `approved`, `accepted`, `complete`, `score`, `overall`, or `total` key or status word. The plain output ends with exactly: `This report compares records. It is not a decision; a human decides.` The CLI exits 0 whenever a report was produced, with or without findings.

## Goal

1. Library: `clear_job` as above, plus `ClearingReport` / `Finding` types (serde, deterministic field order). The report contains no clock time, so the same inputs give byte-identical `--json` output.
2. CLI: `s3a-harness agent clear <Name> --job <job_id> [--audit <path>] [--audit-agent-id <id>]... [--json] [--root <dir>]`. Plain output: an inputs section, then one line per finding (`<kind>: <detail>`), then the matched counts, then the closing sentence. If there are no findings, print `Findings: none` (never "passed").
3. **Read-only and separate.** `clearing.rs` must not call any write function. It is not reachable from MCP, `ToolRegistry`, the viewer, or enforcement.

## Out of scope (do not build)

- Writing the report into any `.s3a` file, signing it, or storing a "cleared" flag (a later prompt may add a signed human decision record; not now)
- Payments, invoices, prices, balances, payouts, X Money, crypto, or any money movement or field
- Running the checker automatically at the end of a job; any agent-facing path
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/clearing_report_test.rs` and commit it **before** any implementation. Build the whole chain through the built binary and real code: client, charter, keys, limits, a signed contract with `tools` listing two tools, evidence files, a real audit log written by `AuditLog::file` + `EnforcementGate` `check_with` calls using an agent id string you then pass as `--audit-agent-id`, and a human-signed certificate. Choose timestamps the test controls (pass `now` explicitly to `check_with`). On current main these tests must fail. Record the failure.

Required cases:

1. **Consistent job.** Contract, certificate, and audit agree: `agent clear --json` has no mismatch findings (only information kinds the setup implies, which the test lists exactly), `matched` counts equal what the test computes, and the plain output ends with the exact closing sentence and contains `Findings:`.
2. **Each finding kind fires on its own.** One sub-case per kind above, each set up to trigger exactly that kind (for example: delete one evidence file → only `evidence_missing`; append a byte to another → `evidence_changed`; an `Allow` audit entry for a tool not in the contract → `audit_action_outside_contract_tools`; a certificate tool with no audit entry → `certificate_tool_without_audit_entry`; an entry outside the window → `audit_outside_time_window`; `client set` a new project → `client_identity_changed`; revoke the principal key → `contract_signature_not_verified`; no certificate → `no_certificate`; self certificate → `certificate_self_reported`; open items → `open_items_reported`; a log appended to after certification → `audit_log_changed_since_certificate`). Assert the kind strings exactly.
3. **Fail closed on bad records.** A tampered contract, certificate, or a broken audit chain → non-zero exit and no `Findings` line in output.
4. **Read-only.** SHA-256 and mtime of the agent file, `humans/registry.s3a`, `client/identity.s3a`, every evidence file, and the audit log are unchanged after `agent clear` (plain and `--json`). Walk `src/clearing.rs` at runtime: it contains none of `write_document_record`, `ensure_agent_file_writable`, `File::create`, `OpenOptions`, `fs::write`, `remove_file`, `rename`, `TcpStream`, `reqwest`, `ureq`, `Command::new`.
5. **No verdict, no money.** Neither plain nor `--json` output contains any of the forbidden status words above as a key or status (case-insensitive, outside quoted user text), nor `price`, `payment`, `invoice`, `balance`, `currency`, `payout`, `amount`. No new type has such a field.
6. **Deterministic.** Running `--json` twice gives byte-identical output.
7. **Never guesses agent ids.** With an audit log but no `--audit-agent-id`, the command exits non-zero with a message asking for it, and prints no findings.
8. **Separate from the agent.** Walk `src/`: only `clearing.rs`, `lib.rs`, and `main.rs` contain `clear_job` or `ClearingReport`; `mcp.rs`, `tools.rs`, `viewer.rs`, and `enforcement.rs` contain none.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test clearing_report_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Skip re-hashing evidence (report evidence unchanged always). Case 2 (`evidence_changed`) must fail.
2. Treat `Deny` entries as actions done (count them toward `audit_action_not_in_certificate`). Case 1 must fail.
3. Skip the contract-tools comparison. Case 2 (`audit_action_outside_contract_tools`) must fail.
4. Compare audit seconds to contract milliseconds without converting. Case 2 (`audit_outside_time_window`) or case 1 must fail.
5. Match audit entries for all agent ids instead of the given ones. Case 7 or case 1 must fail.
6. Add a `"status": "passed"` field when there are no findings. Case 5 must fail.
7. Write the report into the agent file. Case 4 must fail.
8. Skip `AuditLog::verify_chain`. Case 3 must fail.
9. Order findings by `HashMap` iteration. Case 6 must fail (if it does not on your machine, make case 6 run 20 times and compare).
10. Call `clear_job` from `mcp.rs`. Case 8 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test job ids, tools, evidence paths, agent id strings, human ids, and seeds and report the result (the expected answer is zero matches in files you touched). No money field, no money word in output, and no network call. Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-06-clearing-report` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/clearing_report_test.rs` only (plus this prompt file at `prompts/named-agents/NA-06-clearing-report.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/clearing.rs` (new), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section, the closing sentence, and the read-only rule), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-06-clearing-report, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified; `clearing.rs` contains no write call and no network call; nothing writes a report or a cleared flag; no money field exists. State the known limits: audit coverage depends on what the gate logged (no named-agent run log exists until NA-13); agent ids in the log are matched only against ids the human supplies.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-06-clearing-report`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
