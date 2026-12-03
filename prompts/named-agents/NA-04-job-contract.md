# NA-04: Start-of-job contract: scope, tools, data bounds, client, and human principal, signed by that human (a record, not an authorization)

Series: **named agents** (the trustworthy-agent file), prompt NA-04 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-04-job-contract.md`. Branch: `feat/na-04-job-contract`. Log heading: `## NA-04-job-contract, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-04` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 021 charter (#246), 030 human key registry (#263).
- **NA-01 client identity** (the contract copies and pins the current client identity).
- **NA-03 agent limits** (the contract's data bounds must sit inside the agent's current limits, and the contract pins that version).

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `021-agent-charter`, `030-signed-human-assessments`, `NA-01-client-identity`, `NA-03-agent-limits`; `AGENTS.md` if present
- `crates/s3a-harness/src/client_identity.rs` (NA-01): `load_client_identity`, `current_seq`, `current_sha256`
- `crates/s3a-harness/src/agent_limits.rs` (NA-03): `load_agent_limits`, the path and host rules, `current_sha256`
- `crates/s3a-harness/src/agent_charter.rs`: `load_agent_charter_with_manual`, `AGENT_CHARTER_KEY`, the `tools` list
- `crates/s3a-harness/src/agent_assessment.rs` `sign_agent_assessment` and the 030 signature stream (this slice uses the same entry-then-signature pattern)
- `crates/s3a-harness/src/profile.rs`: `Profile::tool_name_map` (read only)

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

Before a named agent starts a job for a client, the human principal should write down, and sign, what the job is: the scope, which tools it expects to use, which paths and hosts it expects to touch, whether it involves live changes, customer contact, or personal data, and the time window. At the end (NA-05) a certificate says what was done, and a separate checker (NA-06) compares the two against the log. The contract is the "what was agreed" record.

**A contract grants nothing.** Signing it does not install a policy, register a key, change Tile 18, widen limits, or open a human gate. The three `involves_*` flags record what the principal expects; they never waive a gate: live changes, customer contact, and personal data still need a human at the time of the action. In NA-13 an active contract may further **narrow** what the runtime allows; it can never widen it.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| contracts | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/contract/<seq>.v1.json` |
| contract signatures | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/contract-signature/<seq>.v1.json` |

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Stored formats

Contract entry (written by the harness from a small input file plus computed fields):

```json
{
  "schema": "s3a.agent.contract",
  "version": 1,
  "agent_name": "<file stem>",
  "agent_id": "0x…",
  "seq": 0,
  "prev_sha256": null,
  "job_id": "…",
  "client": {
    "client_name": "…",
    "project_number": null,
    "project_name": "…",
    "identity_seq": 0,
    "identity_sha256": "<hex of the current client identity entry's stored bytes>"
  },
  "principal_human_id": "…",
  "scope": "…",
  "tools": ["…"],
  "data_bounds": { "read_paths": [], "write_paths": [], "egress_hosts": [] },
  "involves_live_changes": false,
  "involves_customer_contact": false,
  "involves_personal_data": false,
  "starts_at_ms": 0,
  "ends_at_ms": 0,
  "charter_sha256": "<hex of the stored charter document bytes>",
  "limits_seq": 0,
  "limits_sha256": "<hex of the current limits entry's stored bytes>",
  "written_at_ms": 0
}
```

Input file for `contract add` (`deny_unknown_fields`): exactly `job_id`, `scope`, `tools`, `data_bounds`, `involves_live_changes`, `involves_customer_contact`, `involves_personal_data`, `starts_at_ms`, `ends_at_ms`. Everything else is computed by the harness. There is no flag or field for a hash, an agent id, a client value, or a signature.

Signature entry (030 shape): `schema` `s3a.agent.contract.signature`, `version` 1, `agent_name`, `agent_id`, `seq`, `prev_sha256`, `contract_seq`, `contract_sha256` (of the contract's stored bytes), `job_id`, `human_id`, `public_key_hex`, `registry_key_seq`, `signature_hex`, `written_at_ms`. Signed message (`pub fn contract_signature_message(...)`):

```
s3a.agent.contract.signature.v1
agent_name=<agent_name>
agent_id=<agent_id>
contract_seq=<decimal>
contract_sha256=<hex>
job_id=<job_id>
human_id=<human_id>
public_key_hex=<hex>
```

Rules (refuse and write nothing on any violation):

- `job_id`: 1–64 chars of `[A-Za-z0-9._-]`, not starting with `.`; unique per agent file.
- A current client identity must exist (NA-01); refuse with a message naming `client set` otherwise. The `client` object is a copy of the current entry plus its seq and hash.
- A charter must exist; refuse otherwise. `tools` may be empty (a job that uses no tools); no duplicates; every tool must appear in the charter's `tools` list (the contract can only narrow). Note: on `c5528b2` a non-scholar agent's Tile 18 tool masks are zero, so its charter can only list `tools: []`, and so can its contracts; that is expected until dynamic profiles add tools.
- Current limits must exist (NA-03); refuse otherwise. `data_bounds` lists follow NA-03's path and host syntax rules (reuse its validators), and each entry must be **inside** the current limits: every read path equal to or under (by components) a limits read path; every write path equal to or under a limits write path; every egress host covered by the limits (an exact host covered if `HostAllowlist::new(limits.egress_hosts).is_allowed(host)`; a `*.x` pattern covered only if the limits contain the same pattern or a `*.` pattern it sits under).
- `starts_at_ms < ends_at_ms`; both positive; neither is filled from the clock.
- `scope`: 1–4000 chars, no leading/trailing whitespace.
- The `--human` given is the principal. They must have an **active** registry key and `--key` must derive it. Only the principal signs. `contract add` writes the contract entry and then its signature entry in one command; if the signature write fails, report it and leave the contract unsigned (shown as `unsigned`), never pretend.
- Contracts are never edited or deleted. New terms mean a new `job_id`.

## Goal

1. **Library API** in a new `crates/s3a-harness/src/job_contract.rs`, re-exported from `lib.rs`:
   - `add_job_contract(root, name, &JobContractInput, principal_human_id, signing_key) -> Result<(JobContractEntry, ContractSignatureEntry), StoreError>`
   - `load_job_contracts(root, name) -> Result<JobContractsView, StoreError>`: each contract with its signature status (`verified`, `key_revoked`, `key_not_registered`, or `unsigned`), plus `contract_sha256`. Also report, per contract, whether the client identity, charter, and limits it pinned are still the current ones (`client_identity_current`, `charter_current`, `limits_current` booleans). A changed pin is information, not an error.
   - `find_job_contract(view, job_id)` helper.
2. **CLI** under `agent`:
   - `s3a-harness agent contract add <Name> --from <contract.json> --human <HumanId> --key <path.key> [--root <dir>]`: prints contract `seq`, `job_id`, and signature status.
   - `s3a-harness agent contract show <Name> [--job <job_id>] [--json] [--root <dir>]`: prints each contract's fields, `Principal: <id> (signed; signature verified against registered key <hex>)` or the 030-style `key_revoked` / `key_not_registered` / `(unsigned)` line, and `Pinned client identity: current|changed since signing` (same for charter and limits). With no contracts: `No contracts recorded for <Name>` exit 0.
   - The `show` output ends with: `A contract is a record of what was agreed. It grants no permission and does not replace any human gate.`
3. **Contracts grant nothing.** Tile 18, charter, memory, rubric, assessment, limits, the registry, and the client identity file are unchanged by `contract add`. Enforcement, MCP, `ToolRegistry`, and the proxy do not read contracts in this slice.

## Out of scope (do not build)

- Using contracts at runtime (NA-13), certificates (NA-05), the clearing report (NA-06)
- Prices, fees, payment terms, invoices, or any money field
- Counter-signatures by the agent or by other humans; contract amendment or voiding
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/job_contract_test.rs` and commit it **before** any implementation. Real temp dirs; agent files from `agent init` (scholar for the main cases, and case 1 repeated with a non-scholar profile id chosen from `known_profile_ids()` at runtime, whose charter and contract both use `tools: []`); `client set`, `agent charter set`, `agent human add`, `agent limits set` through the built binary. Fixed test seeds for `Ashley` and `Bob`. On current main these tests must fail. Record the failure.

Required cases:

1. **Round trip from the file.** After client, charter, keys, and limits are set, `contract add ResearchAssistant --from c.json --human Ashley --key ashley.key`. Read `contract/000000.v1.json` directly: input fields as given; `client` equals the current identity entry's values with `identity_sha256` equal to the SHA-256 of its stored bytes (computed in the test from `client/identity.s3a`); `charter_sha256` equals the SHA-256 of the stored charter document; `limits_sha256` likewise. Read `contract-signature/000000.v1.json`: `contract_sha256` matches; rebuild the message and verify `signature_hex` with Ashley's public key.
2. **Narrowing only.** Refused with the agent file SHA-256 unchanged: a tool not in the charter; a read path outside the limits; `docs-old` when limits say `docs`; a write path that is only in the limits' read paths; an egress host not covered; `*.example.net` when limits only list `a.example.net`.
3. **Prerequisites.** Refused with nothing written: no client identity (message names `client set`); no charter; no limits; principal not registered; key mismatch (`--human Ashley --key bob.key`).
4. **Input refusals** (nothing written): unknown field (for example `"price": 10`); `job_id` duplicate, empty, `../x`, 65 chars; `starts_at_ms >= ends_at_ms`; zero times; duplicate tool; empty or whitespace-padded scope; a `client` or `charter_sha256` field in the input.
5. **Pins report change, not error.** After case 1, `client set` a new project name and `agent limits set` a new version: `contract show` exits 0 and prints `Pinned client identity: changed since signing` and the same for limits; `--json` booleans false; the contract bytes are unchanged.
6. **Tampering fails closed.** (a) overwrite contract 0 changing only `scope` (the signature's `contract_sha256` no longer matches); (b) a signature entry signed by Bob's key carrying Ashley's `public_key_hex`; (c) a gap in either stream; (d) a signature whose `job_id` differs from its contract. Each makes `contract show` exit non-zero without printing the scope, and `contract add` refuse.
7. **Revocation labeled.** Revoke Ashley's key: `show` exits 0 and prints the `key_revoked` principal line.
8. **Sealed fails closed, reads work.** After `agent seal`, `contract add` refuses with bytes unchanged; `contract show` still works.
9. **Grants nothing.** Record Tile 18 bytes, every existing Tile 23 document, `humans/registry.s3a`, and `client/identity.s3a`; add a contract with all three `involves_*` true; everything recorded is unchanged. A human-only call through `EnforcementGate::new()` is still denied with the same message as before. Walk `src/` at runtime: only `job_contract.rs`, `lib.rs`, and `main.rs` may contain `job_contract` or `contract-signature`; `enforcement.rs`, `mcp.rs`, `tools.rs`, and `proxy.rs` contain none.
10. **No secrets; wording.** The agent file and all output contain no seed hex or raw seed bytes; no output contains `approved`, `authorized`, or `accepted` except inside the user's own scope text.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test job_contract_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Skip the charter-tools subset check. Case 2 must fail.
2. Compare limits paths with `str::starts_with`. Case 2 (`docs-old`) must fail.
3. Let a write path be covered by limits read paths. Case 2 must fail.
4. Fill `client` from the first identity entry instead of the current one. Case 1 must fail.
5. Hash the charter input instead of the stored charter bytes. Case 1 must fail.
6. Allow a contract when no limits exist. Case 3 must fail.
7. Treat a changed pin as an error. Case 5 must fail.
8. Skip signature verification on read. Case 6(b) must fail.
9. Leave `contract_sha256` out of the signed message. Case 1 (independent verify) must fail.
10. Skip the `job_id` match between signature and contract. Case 6(d) must fail.
11. Remove `ensure_agent_file_writable` from `add_job_contract`. Case 8 must fail.
12. Call `load_job_contracts` from `enforcement.rs`. Case 9 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test job ids, scopes, client values, tools, paths, hosts, human ids, and seeds and report the result (the expected answer is zero matches in files you touched). No price, fee, currency, or payment field may exist in any new type. Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-04-job-contract` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/job_contract_test.rs` only (plus this prompt file at `prompts/named-agents/NA-04-job-contract.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/job_contract.rs` (new), `src/agent_limits.rs` (only to expose validators or a covers-check as `pub(crate)`; no behavior change), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-04-job-contract, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified; contracts are not read by enforcement, MCP, `ToolRegistry`, or the proxy; no money field exists; the three `involves_*` flags waive nothing. State the known limits: pins detect later changes but do not prevent them; on an unsealed file the last entry of a stream can be replaced without breaking the chain (a replaced contract tail is caught by its signature's `contract_sha256`).
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-04-job-contract`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
