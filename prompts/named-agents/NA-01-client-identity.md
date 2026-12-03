# NA-01: Client identity on a harness: client name plus project number or project name (a record that grants nothing)

Series: **named agents** (the trustworthy-agent file), prompt NA-01 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-01-client-identity.md`. Branch: `feat/na-01-client-identity`. Log heading: `## NA-01-client-identity, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-01` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 014 named agent file (#245), 021 charter (#246), 022 memory (#247), 023 assessment (#248), 030 signed human assessments + human key registry (#263). All merged.

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/README.md`, `prompts/LOG.md` (entries `014-named-agent-file`, `021-agent-charter`, `022-agent-memory`, `023-agent-assessment`, `030-signed-human-assessments`), and `AGENTS.md` if present
- `crates/s3a-harness/src/human_keys.rs`: the closest model for this slice. A root-level `.s3a` file (`<root>/humans/registry.s3a`) holding one append-only Tile 23 stream; `human_registry_path`, `verify_and_load_registry`, `add_human_key` (how it creates the file and calls `ensure_agent_file_writable`), `load_human_keys` (a missing file is an empty view, a present but unverifiable file is `Err`)
- `crates/s3a-harness/src/agent_memory.rs` (`sha256_hex`, `now_ms`, `parse_seq_filename`): reuse
- `crates/s3a-harness/src/main.rs`: `main()` dispatch, `print_usage`, `run_agent_human_cli` (flag parsing style, `--root` defaults to `.`, `--json`)
- `crates/s3a-harness/tests/signed_assessment_test.rs` and `agent_assessment_test.rs` (temp dirs, `CARGO_BIN_EXE_s3a-harness`, `read_document_record`, `write_document_record_kind`, `list_all_documents`, sealing a copy with `s3a_engine::seal_archive_v2`)
- `crates/s3a-engine/src/document.rs`: read only

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

Ashley decided on 2026-12-01: "if the harness is created for a business then it would have a project number or project name for that business," and the harness "would be given the client's name since it's specific to that client." Today a harness root has no record of which client it belongs to. 030's `<root>/humans/registry.s3a` is described as "the list of people who can sign for this harness's client", but nothing in the root says who the client is. Later prompts (NA-04 job contract) will copy the client identity into each contract, so it must be a verifiable record with a hash to pin.

This slice records the client identity of one harness root. It does **not** rename folders, create tenants, change where agents live, or gate anything.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| client identity | `<root>/client/identity.s3a` | `s3a-harness/client/identity/<seq>.v1.json` |

The file is created by the first `client set` if it does not exist. The latest entry is the current identity; earlier entries are kept as history (a renamed client or a new project number is a new entry, never an overwrite).

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Stored format

```json
{
  "schema": "s3a.harness.client",
  "version": 1,
  "seq": 0,
  "prev_sha256": null,
  "client_name": "…",
  "project_number": "…",
  "project_name": null,
  "written_at_ms": 0
}
```

Rules:

- `client_name`: required, 1–200 characters, no control characters, no leading or trailing whitespace (refuse; do not trim silently). Stored exactly as given.
- `project_number`: optional; when present 1–64 characters of `[A-Za-z0-9._/-]`, not starting with `.` or `/`.
- `project_name`: optional; when present 1–200 characters, no control characters, no leading/trailing whitespace.
- **At least one of `project_number` and `project_name` is required** (Ashley: "a project number or project name"). Absent values are stored as JSON `null`, never as `""` or a placeholder.
- A `set` whose three values equal the current entry's is refused ("no change"), so history only holds real changes.
- No other fields: no email, phone, address, contact person, tax id, or anything personal. The input struct uses `#[serde(deny_unknown_fields)]` if you parse JSON anywhere.
- The client name is never used to build a path, folder, or file name.

## Goal

1. **Library API** in a new `crates/s3a-harness/src/client_identity.rs`, re-exported from `lib.rs`:
   - `client_identity_path(root) -> PathBuf` (`<root>/client/identity.s3a`)
   - `set_client_identity(root, &ClientIdentityInput) -> Result<ClientIdentityEntry, StoreError>`
   - `load_client_identity(root) -> Result<ClientIdentityView, StoreError>` where the view holds `current: Option<ClientIdentityEntry>`, `current_seq`, `current_sha256` (SHA-256 of the current entry's stored bytes; NA-04 pins this), and `history: Vec<ClientIdentityEntry>` in `seq` order. A missing file is an empty view (`current: None`, empty history), not an error. A present but unverifiable file is `Err`.
2. **CLI**, a new top-level command (one new arm in `main()` plus usage lines; keep both sides if Dave's identity rename touches `print_usage`):
   - `s3a-harness client set --name <client name> [--project-number <n>] [--project-name <name>] [--root <dir>]`: prints the entry `seq` and the file path.
   - `s3a-harness client show [--json] [--root <dir>]`: prints `Client: <name>`, `Project number: <n>` or `Project number: (none recorded)`, the same for project name, `Identity entry: seq <n>, sha256 <hex>`, and `History: <count> entries`. With no file: `No client identity recorded in <path>` and exit 0; `--json` prints `{"current": null, "current_seq": null, "current_sha256": null, "history": []}`.
   - Unknown flags, a flag given twice, or a flag with no value: exit non-zero, write nothing.
3. **Grants nothing, touches nothing else.** `client set` does not read or write `agents/`, `humans/`, any Tile 18 record, or any charter/memory/rubric/assessment/signature document. No profile is needed (`client` takes no `--profile`). Enforcement, MCP, `ToolRegistry`, and the viewer do not read the client identity.
4. Existing commands and outputs are unchanged. All existing tests pass unedited.

## Out of scope (do not build)

- Tenants, multi-client roots, renaming or moving the root folder, per-client subfolders
- Copying the client identity into agent files, contracts, or Tile 18 (NA-04 does contracts)
- Any contact or personal data about the client; any billing, price, or money field
- Signing the client identity (a later prompt may add it; do not now)
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/client_identity_test.rs` and commit it **before** any implementation. Do not edit that file after the commit (strengthen in a new commit if a mutation survives). Use real temp directories and the built binary for CLI cases. On current main these tests must fail (no `client` command, no API). Record the failure. Use obviously fictional test values, for example client `Fixture Roofing Co`, project number `P-0001`, project name `Fixture Spring Build`; none of them may appear in `src/`.

Required cases:

1. **Round trip from the file itself.** `client set --name "Fixture Roofing Co" --project-number P-0001` creates `<root>/client/identity.s3a`. Read `s3a-harness/client/identity/000000.v1.json` directly with `read_document_record`: schema, version 1, `seq` 0, `prev_sha256` null, the exact name and number, `project_name` JSON `null`. `list_all_documents` lists that one key and nothing else. `client show --json` returns the same values and a `current_sha256` equal to the SHA-256 of the stored bytes (computed in the test).
2. **History, not overwrite.** A second `set` with a new project name writes `000001` whose `prev_sha256` equals the SHA-256 of entry 0's stored bytes; entry 0's bytes are unchanged; `show` prints the new values, `current_seq` 1, and `History: 2 entries`.
3. **Refusals write nothing.** Each fails and leaves the file SHA-256 unchanged (or creates no file in a fresh root): missing `--name`; empty name; name with a leading or trailing space; name with a newline or tab; 201-character name; neither project field; project number `../x`, `.hidden`, `has space`, 65 characters; project name with a control character; an exact repeat of the current values; an unknown flag (for example `--email x@y`); `--name` given twice.
4. **Tampering fails closed.** Each makes `load_client_identity` return `Err`, `client show` exit non-zero without printing the stored name, and `client set` refuse with bytes unchanged: (a) with two entries, overwrite entry 0 changing only `client_name` (chain breaks at entry 1); (b) write an entry under `000003` when only `000000` exists (gap); (c) a well-formed next entry with the wrong `schema`; (d) `client/identity.s3a` filled with junk bytes.
5. **Sealed file fails closed, reads still work.** Seal a copy of the identity file in place with `s3a_engine::seal_archive_v2` and the same `SealOptionsV2` values `seal_named_agent_file` uses: `client set` refuses with a message saying the file is sealed and bytes unchanged; `client show` still prints the identity.
6. **Grants nothing.** In a root with an agent made by `agent init ResearchAssistant --profile <id>` (use a non-scholar id from `known_profile_ids()`, not hardcoded in the test either: pick the first id whose `profile_for(id).tool_name_map()` is empty) plus a 030 human key: record the agent file SHA-256 and `humans/registry.s3a` SHA-256, run two `client set`s, and both are unchanged; `agent list` output is unchanged. Then walk every `.rs` file under `env!("CARGO_MANIFEST_DIR")/src` at runtime (do not `include_str!` named files; Dave may move files): only `client_identity.rs`, `lib.rs`, and `main.rs` may contain `client_identity` or `client/identity.s3a`.
7. **No profile needed, nothing outside `client/`.** `client set` succeeds with no `--profile`, and afterwards the root contains only `client/identity.s3a` (plus whatever the test created itself).
8. **Absent values are null, not invented.** With only `--project-name`, the stored `project_number` is JSON `null`, `show` prints `Project number: (none recorded)`, and the stored bytes contain no `""` value for it.

A test that only checks exit codes or help text is not enough. Each case must check bytes or values read back from the `.s3a` file.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test client_identity_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Store the identity in a sidecar `client/identity.json` and read it from there. Case 1 must fail.
2. Overwrite `000000` on every `set` instead of appending. Case 2 must fail.
3. Skip the `prev_sha256` check on read. Case 4(a) must fail.
4. Skip the `seq` contiguity check. Case 4(b) must fail.
5. Accept a `set` with neither project field. Case 3 must fail.
6. Trim surrounding whitespace silently instead of refusing. Case 3 must fail.
7. Make `show` print the first entry instead of the latest. Case 2 must fail.
8. Remove the `ensure_agent_file_writable` call from `set_client_identity`. Case 5 must fail.
9. Store an absent project field as `""`. Case 8 must fail.
10. Add a call to `load_client_identity` from `enforcement.rs` (or any file other than the three allowed). Case 6 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test values (`Fixture Roofing Co`, `P-0001`, `Fixture Spring Build`, `ResearchAssistant`) and report the result (the expected answer is zero matches in files you touched). Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-01-client-identity` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/client_identity_test.rs` only (plus this prompt file at `prompts/named-agents/NA-01-client-identity.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/client_identity.rs` (new), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (a short `client` CLI section only), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-01-client-identity, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified; no new tile type; no MCP or agent-facing tool reads or writes the client identity; enforcement does not read it; no field beyond the three named values was stored. State the known limit: the identity is only as trustworthy as write access to `<root>/client/`, and on an unsealed file the last entry can be replaced without breaking the chain because the engine keeps only the latest record per key.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-01-client-identity`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
