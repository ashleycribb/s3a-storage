# NA-05: End-of-job certificate: what was done against the contract, with evidence hashes the harness computes (a record, not a verdict)

Series: **named agents** (the trustworthy-agent file), prompt NA-05 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-05-job-certificate.md`. Branch: `feat/na-05-job-certificate`. Log heading: `## NA-05-job-certificate, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-05` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 030 human key registry (#263).
- **NA-04 job contract** (a certificate always points at one contract).

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `023-agent-assessment`, `030-signed-human-assessments`, `NA-04-job-contract`; `AGENTS.md` if present
- `crates/s3a-harness/src/job_contract.rs` (NA-04): `load_job_contracts`, `find_job_contract`, `contract_sha256`
- `crates/s3a-harness/src/enforcement.rs`: `AuditEntry`, `AuditLog::file` (append-only JSON Lines), **`AuditLog::verify_chain`**. Read only; call `verify_chain`, do not change it. Note on `c5528b2` no production code writes an `AuditLog::file`; the MCP gate uses the in-memory log. NA-13 adds a file log for named-agent runs. Until then a certificate can carry an audit log only if a human points at one.
- `crates/s3a-harness/src/sandbox.rs`: `Sandbox::resolve_read_path` (031) for confining evidence and audit paths to the root
- `crates/s3a-harness/src/agent_assessment.rs`: the `self` / `human` assessor split and the signature stream (reuse the pattern)

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

When a job ends, someone should write down what was done, which tools were used, which files are the evidence, and what is still open, pointed at the contract it was done under. That is the certificate. It is a record, written either by the agent's operator as a **self-report** (unsigned, labeled as such) or by a registered **human** who signs it. It never says the job passed, was accepted, or was good; NA-06's checker compares contract, certificate, and log, and a human decides.

Evidence must not be fabricated: the certificate names files under the harness root, and **the harness** reads and hashes them. The input never carries a hash.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| certificates | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/certificate/<seq>.v1.json` |
| certificate signatures | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/certificate-signature/<seq>.v1.json` |

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Stored formats

```json
{
  "schema": "s3a.agent.certificate",
  "version": 1,
  "agent_name": "<file stem>",
  "agent_id": "0x…",
  "seq": 0,
  "prev_sha256": null,
  "contract_seq": 0,
  "contract_sha256": "<hex of the contract's stored bytes>",
  "job_id": "…",
  "author_kind": "self",
  "author_id": "<agent_name when self; human_id when human>",
  "work_items": [
    {
      "description": "…",
      "tools_used": ["…"],
      "evidence": [ { "path": "<root-relative, / separated>", "sha256": "<computed>", "size_bytes": 0 } ]
    }
  ],
  "open_items": ["…"],
  "audit": { "path": "<root-relative>", "file_sha256": "<computed>", "entries": 0, "first_seq": 1, "last_seq": 0, "last_hash": "<from the log>" },
  "written_at_ms": 0
}
```

`audit` is `null` when no audit log is given. Input file for `certificate add` (`deny_unknown_fields`): exactly `work_items` (each with `description`, `tools_used`, and `evidence` as a list of root-relative **paths only**) and `open_items`. Contract seq, job id, author, hashes, sizes, and the audit summary are computed.

Certificate signature entry (human certificates only; 030 shape): schema `s3a.agent.certificate.signature`, version 1, `agent_name`, `agent_id`, `seq`, `prev_sha256`, `certificate_seq`, `certificate_sha256`, `contract_seq`, `human_id`, `public_key_hex`, `registry_key_seq`, `signature_hex`, `written_at_ms`. Message (`pub fn certificate_signature_message(...)`): header `s3a.agent.certificate.signature.v1`, then `agent_name=`, `agent_id=`, `certificate_seq=`, `certificate_sha256=`, `contract_seq=`, `human_id=`, `public_key_hex=`.

Rules (refuse and write nothing on any violation):

- `--contract <seq>` must name an existing contract whose signature status is `verified` (an unsigned contract, or one whose key is revoked or unregistered, cannot be certified against; the message says why).
- `author_kind` is `self` (CLI `--self`; no key; shown as `self-reported, not verified`) or `human` (CLI `--human <id> --key <path>`; the human needs an active registry key; the certificate and its signature are written in one command, as in NA-04).
- At most one certificate per (`contract_seq`, `author_kind`, `author_id`).
- Every `tools_used` entry must appear in the contract's `tools`. A tool outside the contract is refused here (the checker in NA-06 still looks at the audit log, which may show more).
- Evidence paths: NA-03 path syntax; resolved with `Sandbox::resolve_read_path` against the root; must be an existing regular file; hashed by the harness (SHA-256 of the bytes read now) with its size. Duplicate paths in one work item refused. Paths under `agents/`, `humans/`, or `client/` are refused (evidence is work product, not the harness's own records).
- `--audit <path>`: root-relative JSON Lines in `AuditEntry` format, resolved with `resolve_read_path`; every line must parse; `AuditLog::verify_chain` must return `Ok`; the summary is computed from it. Any failure refuses the certificate (fail closed).
- `description`, `open_items[]`: 1–4000 chars, no leading/trailing whitespace. `work_items` non-empty. `open_items` may be empty.

## Goal

1. **Library API** in a new `crates/s3a-harness/src/job_certificate.rs`, re-exported from `lib.rs`:
   - `add_job_certificate(root, name, contract_seq, &JobCertificateInput, author: CertificateAuthor, audit_path: Option<&str>) -> Result<JobCertificateEntry, StoreError>` where `CertificateAuthor` is `SelfReport` or `Human { human_id, signing_key }`.
   - `load_job_certificates(root, name) -> Result<JobCertificatesView, StoreError>`: each certificate with `certificate_sha256`, author label, and signature status (`verified` / `key_revoked` / `key_not_registered` / `self_reported`). On read the certificate's `contract_sha256` must equal the contract's stored bytes hash, or `Err`.
   - Do **not** re-hash evidence on read here (files can legitimately move after a job); NA-06 does that comparison and reports it.
2. **CLI** under `agent`:
   - `s3a-harness agent certificate add <Name> --contract <seq> (--self | --human <HumanId> --key <path.key>) --from <cert.json> [--audit <path>] [--root <dir>]`
   - `s3a-harness agent certificate show <Name> [--contract <seq>] [--json] [--root <dir>]`: prints work items, evidence with full hashes, open items, the audit summary or `Audit log: none given`, and the author line: `Author: self-reported by <agent>, not verified` or the 030-style human line. Ends with: `A certificate is a record of what was reported. It is not a verdict; a human decides.`
3. **Grants nothing, changes nothing else.** Tile 18 and every other document unchanged; evidence and audit files unchanged (opened read-only); enforcement, MCP, `ToolRegistry`, and the proxy do not read certificates.

## Out of scope (do not build)

- Comparing certificate to log or re-hashing evidence (NA-06)
- Writing an audit log during runs (NA-13); changing `AuditLog` or `AuditEntry`
- Any automatic certificate written by the harness at the end of a run; any agent-facing path
- Scores, grades, acceptance, payment, or money fields
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/job_certificate_test.rs` and commit it **before** any implementation. Set up through the built binary: `client set`, charter, `agent human add` for `Ashley` and `Bob`, limits, `contract add` signed by Ashley. Create real evidence files under the temp root (for example `drafts/report.md`). Build a real audit log in the test with `AuditLog::file(<root>/logs/audit.jsonl)` and `EnforcementGate::set_audit_log` + a few `check_with` calls, so the file is produced by the real code, not hand-written. On current main these tests must fail. Record the failure.

Required cases:

1. **Self-report round trip.** `certificate add ResearchAssistant --contract 0 --self --from cert.json`. Read `certificate/000000.v1.json` directly: `author_kind` `self`, `author_id` `ResearchAssistant`, `contract_sha256` equals the SHA-256 of the stored contract bytes, each evidence `sha256` and `size_bytes` equal what the test computes from the file, `audit` null. `show` prints the self-reported line.
2. **Human certificate signed.** `--human Ashley --key ashley.key --audit logs/audit.jsonl`: the signature entry verifies against a message rebuilt in the test; `audit.entries`, `first_seq`, `last_seq`, `last_hash`, and `file_sha256` match the file.
3. **No caller hashes.** An input with an `evidence` item that is an object with `sha256`, or any `sha256`/`size_bytes`/`contract_sha256`/`audit` field, is refused (unknown field), nothing written.
4. **Evidence refusals** (nothing written): missing file; a directory; `../outside.txt`; an absolute path; `agents/ResearchAssistant.s3a`; `humans/registry.s3a`; duplicate path in one item; on Unix a symlink to outside the root.
5. **Contract refusals** (nothing written): `--contract 7`; an unsigned contract (create one by writing a contract entry whose signature write you skip: use the library's lower-level write or `write_document_record_kind` with a correctly chained entry and no signature); a contract whose principal key was revoked; a tool in `tools_used` that is not in the contract; a second self certificate for the same contract.
6. **Audit refusals** (nothing written): a log with one line edited (chain fails); a log with a non-JSON line; a path outside the root.
7. **Tampering fails closed.** (a) overwrite the contract tail so the certificate's `contract_sha256` no longer matches; (b) overwrite certificate 0 changing one description (its signature fails, for the human one); (c) a gap. Each makes `certificate show` exit non-zero without printing descriptions.
8. **Read-only on evidence and log.** Evidence and audit file bytes and mtimes are unchanged after `add` and `show`.
9. **Sealed fails closed, reads work.** After `agent seal`, `certificate add` refuses; `show` works.
10. **Grants nothing; wording.** Tile 18 and all other documents unchanged. Walk `src/` at runtime: only `job_certificate.rs`, `lib.rs`, and `main.rs` may contain `job_certificate` or `certificate-signature`; `enforcement.rs`, `mcp.rs`, `tools.rs` contain none. No output contains `pass`, `passed`, `accepted`, `approved`, or `complete` as a status word (descriptions the test wrote must not use them either).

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test job_certificate_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Accept a caller-provided `sha256` for evidence. Case 3 must fail.
2. Hash the path string instead of the file bytes. Case 1 must fail.
3. Skip `resolve_read_path` for evidence. Case 4 must fail.
4. Allow evidence under `agents/`. Case 4 must fail.
5. Allow certifying against an unsigned contract. Case 5 must fail.
6. Skip `AuditLog::verify_chain`. Case 6 must fail.
7. Skip the `contract_sha256` check on read. Case 7(a) must fail.
8. Skip the certificate signature verification on read. Case 7(b) must fail.
9. Open evidence for writing (for example `OpenOptions::new().append(true)`). Case 8 must fail on mtime or bytes (if it does not, strengthen case 8).
10. Remove `ensure_agent_file_writable` from `add_job_certificate`. Case 9 must fail.
11. Call `load_job_certificates` from `enforcement.rs`. Case 10 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test descriptions, open items, evidence paths, job ids, human ids, and seeds and report the result (the expected answer is zero matches in files you touched). No score, grade, acceptance, price, or payment field may exist in any new type. Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-05-job-certificate` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/job_certificate_test.rs` only (plus this prompt file at `prompts/named-agents/NA-05-job-certificate.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/job_certificate.rs` (new), `src/job_contract.rs` / `src/agent_limits.rs` (only to expose helpers as `pub(crate)`; no behavior change), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-05-job-certificate, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified (`enforcement.rs` and `sandbox.rs` only called); `AuditLog`/`AuditEntry` unchanged; evidence and audit files are opened read-only; certificates are not read by enforcement, MCP, or `ToolRegistry`. State the known limits: no production code writes an audit file until NA-13; a self-report is unverified by design; evidence hashes prove what the files contained at certificate time, not that the agent produced them.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-05-job-certificate`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
