# NA-10: Portability: a written spec for the named-agent file and conformance vectors that a second, independent implementation must pass

Series: **named agents** (the trustworthy-agent file), prompt NA-10 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-10-agent-file-conformance.md`. Branch: `feat/na-10-agent-file-conformance`. Fill the reserved `prompts/LOG.md` placeholder headed `## NA-10-agent-file-conformance` in place, adding the date so it reads `## NA-10-agent-file-conformance, YYYY-MM-DD HH:MM`. Do not append a new log entry.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-10` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 014/021/022/023/030 (merged).
- **NA-01 through NA-09** (the spec covers every stream they define).

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector.

This prompt adds one new crate and edits the workspace `Cargo.toml` `members` list (one added line). That is allowed here and must be flagged in the PR. Nothing else at the root changes. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- Before you open the PR, `git fetch origin` and `git merge origin/main` into your branch. If that merge conflicts in `lib.rs`, `main.rs`, `README.md`, `prompts/LOG.md`, or any other file, keep both sides; never drop Dave's lines or another NA prompt's placeholder or filled entry.

Read first:

- `prompts/LOG.md` entries `014` to `030` and `NA-01` to `NA-09`; `AGENTS.md` if present (note the rule "Do not write a second S3A engine in Python": the second implementation here is **Rust**, and it reuses `s3a-engine` to read tiles; what it re-implements is only the named-agent record rules)
- `conformance/README.md` and `conformance/vectors-1.6/manifest.json`: the existing vector layout (`files/`, `manifest.json` with `id`, `description`, `file`, `sha256`, `size`, `expect`), the freezing rule (a version directory is never edited; new cases go in a new version)
- `crates/s3a-spec-vectors` (how the Rust reference is checked against the suite in CI): read only
- every NA module and 021/022/023/030 module: keys, schemas, field lists, signed message formats, chain rules
- `crates/s3a-pack-scholar/src/xapi.rs` `hash_iri` (64-bit FNV-1a over the IRI's UTF-8 bytes) and `crates/s3a-agent-registry` (Tile 18 layout): read only

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

harnessrack is meant to be a standalone service, and later there may be other harness implementations (another language, another vendor). The named-agent file is only portable if its rules are written down precisely enough that someone else can verify a file **without** using `s3a-harness` code, and if there are shared test vectors both must agree on. Today the rules exist only in Rust source.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Goal

1. **Spec**: `docs/named-agent-file-v1.md`. For every stream (charter, job manual, long/short memory, memory amendments, rubric, assessment, assessment signature, human key registry, client identity, limits, contract, contract signature, certificate, certificate signature, manifest, install receipt): the file it lives in, the key pattern, `schema`/`version`, every field with type and rule, how `prev_sha256` and `seq` work, which values the harness computes, the exact signed message format, status rules (`verified` / `key_revoked` / `key_not_registered`), and what makes a load fail closed. Also the Tile 18 checks (`agent_id = FNV-1a64(agent_name)` written as `0x%016X`, the two IRI hashes) and the sealed-file write rule. State plainly: every record is a record and grants nothing. Derive everything from the code on main; where code and an NA prompt disagree, the code wins and you list the difference in the log.
2. **Vectors**: `conformance/named-agent-v1/` with `manifest.json` and `files/`. Each case: an `.s3a` file (agent file, `humans/registry.s3a`, or `client/identity.s3a`; cases that need several files use a small folder), and `expect`: `{"outcome": "ok"}` plus, for ok cases, the derived facts a verifier must report (`agent_id`, per-stream entry counts, each signature's status), or `{"outcome": "error", "error_class": "<class>"}` with classes from a short fixed list you define in the spec (`chain_broken`, `seq_gap`, `bad_schema`, `wrong_agent`, `bad_signature`, `pin_mismatch`, `tile18_mismatch`, `bad_key_shape`). At least: one fully populated good agent; one per error class per stream family; a revoked-key case (ok, status `key_revoked`); a missing-registry case (ok, status `key_not_registered`); a non-scholar agent. Generate them once with the real harness CLI and fixed test seeds, then tamper copies with `write_document_record_kind`; write the generation steps in `conformance/named-agent-v1/README.md` so a human could repeat them. Record each file's SHA-256 and size in the manifest. Once merged, this version directory is frozen.
3. **Independent verifier crate**: `crates/s3a-agentfile-verify` (new workspace member). Dependencies: `s3a-engine`, `s3a-core`, `s3a-agent-registry`, `sha2`, `ed25519-dalek`, `hex`, `serde`, `serde_json` (all already in the workspace). It must **not** depend on `s3a-harness` or `s3a-pack-scholar` (it implements FNV-1a itself from the spec). It exposes `verify_agent_root(path) -> Result<Report, ErrorClass>` and a small binary `s3a-agentfile-verify <dir> --json`. It is written from the spec doc, not by copying harness code.
4. **Tests**:
   - in the new crate: `tests/named_agent_v1_vectors.rs` runs every manifest case (checks file SHA-256 first, then `expect`).
   - in the harness: `crates/s3a-harness/tests/agent_file_conformance_harness_test.rs` runs the same cases through the harness load functions and asserts the same ok/error outcome and the same derived facts.
   - Both must pass. A case where the two disagree is a bug in one of them or in the spec; fix the code (not the vector) and say which in the log.

## Out of scope (do not build)

- A Python or other non-Rust verifier (AGENTS.md rule); changes to the core `conformance/vectors-*` suites
- Changing any stored format to make it easier to specify (record the awkward parts instead)
- Publishing the spec anywhere outside the repo
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Commit `crates/s3a-harness/tests/agent_file_conformance_harness_test.rs` and `crates/s3a-agentfile-verify/tests/named_agent_v1_vectors.rs` (with a minimal crate skeleton containing no verification logic, so the test compiles and fails) **before** the vectors' verifier logic. The vectors themselves are generated from the merged code, so commit them together with the tests; on the skeleton, the verifier tests must fail. Record the failure.

Required cases (in both test files where they apply):

1. **Every manifest case** passes in the new crate and in the harness, with identical outcomes and derived facts.
2. **Vector integrity**: each file's SHA-256 and size equal the manifest's before it is used.
3. **Independence**: read the new crate's `Cargo.toml` at test time and assert it has no dependency on `s3a-harness` or `s3a-pack-scholar`; walk its `src/` and assert no `use s3a_harness` / `s3a_pack_scholar`.
4. **Spec coverage**: every `pub const …_SCHEMA` string and every key prefix constant in `crates/s3a-harness/src/` (found by walking the files at runtime) appears in `docs/named-agent-file-v1.md`.
5. **Grants nothing**: the spec doc contains the sentence that every record grants no permission; the verifier report has no verdict keys (`pass`, `approved`, `overall`).

## Mutation checks (required)

Make each change on its own, run both vector tests, record counts, restore. Each must be killed by the named case.

1. In the verifier, skip `prev_sha256` checks. Case 1 (a `chain_broken` vector) must fail.
2. In the verifier, skip signature verification. Case 1 (a `bad_signature` vector) must fail.
3. In the verifier, use a different 64-bit hash for `agent_id`. Case 1 (`tile18_mismatch` or every ok case) must fail.
4. Change one byte of a vector file. Case 2 must fail.
5. Add `s3a-harness` as a dependency of the verifier. Case 3 must fail.
6. Delete one schema string from the spec doc. Case 4 must fail.
7. In the harness, make one load function accept a `seq` gap. The harness side of case 1 must fail.

## Implementation rules

- One feature only. No stubs, no default or example data in production code, no fallbacks, no invented defaults. A missing value is an error or an explicit empty, never a placeholder.
- Use `s3a_engine::document` for every Tile 23 read and write. Do not hand-roll tile bytes or add a second document format.
- Reuse existing helpers instead of copying them: `agent_memory::{sha256_hex, now_ms, parse_seq_filename, normalize_session_uuid}`, `named_agent::{agent_file_path, load_matching_tile18_record, format_agent_id, ensure_agent_file_writable}`, `human_keys::{validate_human_id, load_signing_key_file, load_human_keys, normalize_and_validate_pubkey_hex}`. You may move shared stream-verification code into a private helper, but every existing test must still pass **unedited** and existing behavior must not change.
- Do not expose anything new through the MCP dispatcher, `ToolRegistry`, the viewer, or any agent-facing tool. The only write paths are the library API and the CLI a human runs.
- Windows-safe: paths with `Path::join`, no shell-outs, permission checks only under `#[cfg(unix)]`. Ashley runs Antigravity on Windows (`x86_64-pc-windows-gnu`).
- `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings` clean for your files (report any pre-existing warning in files you did not touch), and `rustfmt --check` on every touched `.rs` file.
- `cargo test -p s3a-harness --no-fail-fast` passes apart from the pre-existing failures. Also run `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry` and report counts. Do not mark anything `#[ignore]`.
- No new dependencies unless this prompt names one.
- The new crate is justified: a second implementation must not share the first one's code. Say so in the PR.

### Pre-existing failures (do not fix, do not hide)

Run the suite on your base before you change anything and write down exactly what fails. Expected, and not yours to fix:

- `cargo test -p s3a-harness`: 2 failures in `gate_approval_verbs_tests` (`gate_not_approved_by_high_score_without_verb`, `gate_rejected_by_reject_verb_high_score`).
- `cargo test -p s3a-spec-vectors`: `spec_fields_check::structured_spec_fields_match_code_bidirectionally` has failed since 029.
- `cargo fmt --all --check`: diffs in `crates/s3a-cli/tests/folder_pack_extract.rs` and `crates/s3a-pack-scholar/tests/scholar_schema_contract.rs` (Dave's 039 fixes these; if 039 has merged, they are gone).
- The dependency-advisory CI check (cargo audit / deny) is red on main for reasons outside this crate.
- On some Linux machines `proxy_tests::test_sandbox_env_contains_no_secrets` fails with "Permission denied (os error 13)"; it is machine-specific.

Report the same list after your change, with counts. Anything new that fails is yours.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test human ids, seeds, agent names, and texts and report the result (the expected answer is zero matches in files you touched). Vector files are test data and live only under `conformance/named-agent-v1/`. Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-10-agent-file-conformance` (use your final number if it changed). List the base SHA in the log.
- First commit: the two test files, the verifier crate skeleton, the workspace `members` line, the vectors and their README, and this prompt file at `prompts/named-agents/NA-10-agent-file-conformance.md`, with the fail-first output in the message or log.
- Then the implementation commit(s). Allowed files: `docs/named-agent-file-v1.md` (new), `conformance/named-agent-v1/**` (new), `crates/s3a-agentfile-verify/**` (new), the root `Cargo.toml` `members` list (one line), `Cargo.lock` (only the new crate's entry), `crates/s3a-harness/tests/agent_file_conformance_harness_test.rs`, `prompts/LOG.md`. Harness source changes only to fix a bug the vectors expose (flag each one). Anything else: stop and explain.
- Find the existing reserved placeholder entry in `prompts/LOG.md` headed `## NA-10-agent-file-conformance` (or `## NA-10-agent-file-conformance, …`) and fill it in in place. Add the date to the heading so it reads `## NA-10-agent-file-conformance, YYYY-MM-DD HH:MM`. Do not append a new entry, do not move or rewrite other entries, and do not run `git checkout origin/main -- prompts/LOG.md` (that would wipe neighboring placeholders and filled entries). Include status, OS, base SHA, branch, commits, files, fail-first result, test counts (including pre-existing failures), clippy/rustfmt, each mutation with counts, the anti-fabrication grep, every harness bug the vectors found, every place code and NA prompts disagreed, and **test changes: none expected**.
- Before you open the PR, `git fetch origin` and `git merge origin/main` into your branch. If that merge conflicts, resolve them by keeping both sides; never drop Dave's lines or another NA prompt's placeholder or filled entry.
- Push only the feature branch and open a PR against `main`; if `gh` is not authenticated, give `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-10-agent-file-conformance`. Do not merge, push to `main`, or tag.
