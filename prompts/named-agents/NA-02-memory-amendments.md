# NA-02: Memory forget, correct, and summarize as signed, append-only amendments (never a silent delete; human-run only)

Series: **named agents** (the trustworthy-agent file), prompt NA-02 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-02-memory-amendments.md`. Branch: `feat/na-02-memory-amendments`. Log heading: `## NA-02-memory-amendments, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-02` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 022 agent memory (#247) and 030 human key registry (#263). Both merged.
- NA-01 is not required (independent), but run the series one job at a time.

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `022-agent-memory` and `030-signed-human-assessments`; `AGENTS.md` if present
- `crates/s3a-harness/src/agent_memory.rs` in full. Note `parse_memory_key`: **any key under `s3a-harness/agent/memory/` that is not `long/<seq>` or `short/<uuid>/<seq>` makes verification fail.** That is why amendments must live under a different prefix (below), not under `memory/`.
- `crates/s3a-harness/src/agent_assessment.rs`: `sign_agent_assessment`, `signed_assessment_message`, and how signature status is computed from `load_human_keys`. Amendments are signed the same way.
- `crates/s3a-harness/src/human_keys.rs`: `load_signing_key_file`, `load_human_keys`, `validate_human_id`
- `crates/s3a-harness/src/main.rs`: `run_agent_memory_cli` (`add`, `show`, `sessions`) and `run_agent_assess_cli` `sign`
- `crates/s3a-harness/tests/agent_memory_test.rs` and `signed_assessment_test.rs`: helpers and style

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

022 gave each named agent long-term and short-term memory, append-only and hash-chained. There is no way to say "this memory is wrong", "forget this", or "these ten notes are summed up by this one". Deleting or rewriting a memory document would break the chain and erase the history, which is exactly what the agent file exists to prevent. This slice adds **amendments**: signed records, written by a registered human, that change what the harness *shows* as the agent's effective memory while every original byte stays in the file.

Only a human can amend. An amendment must be signed with a key that is active in 030's `<root>/humans/registry.s3a`. There is no agent-facing path. The harness never writes a summary itself: the human writes the summary text.

Known limit to state plainly in the README and the log: **forget hides; it does not erase.** The original bytes stay in the `.s3a` file, so forget is not a legal erasure of personal data. Real erasure would need rewriting the file into a new one, which is out of scope.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| memory amendments | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/memory-amendment/<seq>.v1.json` |

Not under `s3a-harness/agent/memory/`: that prefix is 022's and its parser must stay unchanged.

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Stored format

```json
{
  "schema": "s3a.agent.memory.amendment",
  "version": 1,
  "agent_name": "<file stem>",
  "agent_id": "0x…",
  "seq": 0,
  "prev_sha256": null,
  "action": "forget",
  "targets": [
    { "scope": "long_term", "session_id": null, "seq": 3, "sha256": "<hex of the target's stored bytes>" }
  ],
  "text": null,
  "reason": "…",
  "human_id": "…",
  "public_key_hex": "<64 lowercase hex>",
  "registry_key_seq": 0,
  "signature_hex": "<128 lowercase hex>",
  "written_at_ms": 0
}
```

Signed message (one `pub fn memory_amendment_message(...) -> Vec<u8>`; tests rebuild it independently):

```
s3a.agent.memory.amendment.v1
agent_name=<agent_name>
agent_id=<agent_id>
seq=<decimal>
prev_sha256=<hex or "null">
action=<forget|correct|summarize>
targets_sha256=<hex SHA-256 of the canonical targets lines below>
text_sha256=<hex SHA-256 of the UTF-8 text, or "null">
reason_sha256=<hex SHA-256 of the UTF-8 reason>
human_id=<human_id>
public_key_hex=<hex>
```

`targets_sha256` is the SHA-256 of the targets written one per line as `<scope>|<session_id or "">|<seq>|<sha256>\n`, in the order stored. Document this in the module docs.

Rules:

- `action` is `forget`, `correct`, or `summarize`.
  - `forget`: 1 or more targets; `text` must be `null`.
  - `correct`: exactly 1 target; `text` required (non-empty after trimming, at most 65536 bytes; 022 has no length limit, so this limit applies to amendments only); the corrected text replaces the original **in the effective view only**.
  - `summarize`: 2 or more targets, all the same scope (and the same session for short-term); `text` required (the human's summary).
- `targets[].sha256` is computed by the harness from the target memory document's stored bytes. The CLI takes only `scope`, `session`, and `seq` for a target.
- A target must exist and must not already be forgotten or summarized. A corrected target can be corrected again (latest correction wins in the view) or forgotten. Duplicate targets in one amendment are refused. Amendments cannot target amendments.
- `reason`: required, 1–2000 characters, no leading/trailing whitespace.
- `human_id` must have an **active** key in the registry and the key derived from `--key` must equal it (030 rules). `registry_key_seq` is that key's `add` seq. All of `agent_id`, the target hashes, `public_key_hex`, `registry_key_seq`, and `signature_hex` are computed by the harness.
- On read, an amendment whose signature verifies but whose key is now revoked or not registered is **not** an error: it still applies, and the view labels it `key_revoked` / `key_not_registered` (the human was authorized when they signed; the label tells a later reader). A signature that does not verify, or a target whose stored bytes no longer hash to `targets[].sha256`, is `Err` (fail closed).

## Goal

1. **Library API** in a new `crates/s3a-harness/src/memory_amendment.rs`, re-exported from `lib.rs`:
   - `amend_agent_memory(root, name, &MemoryAmendmentInput, human_id, signing_key: &ed25519_dalek::SigningKey) -> Result<MemoryAmendmentEntry, StoreError>`. Order: resolve the agent path (never create it), `ensure_agent_file_writable`, verify and load all memory streams and the amendment stream, load and verify the registry, check every rule, then write.
   - `load_effective_agent_memory(root, name, session: Option<&str>) -> Result<EffectiveMemoryView, StoreError>`: each original entry with `status` `"current"`, `"corrected"`, `"forgotten"`, or `"summarized"`; the effective `text` (`None` for forgotten and summarized; the latest correction for corrected); the amendment `seq` that changed it, `human_id`, `reason`, and signature status; plus the summaries as their own items. A forgotten entry's original text is **not** in this view at all.
   - `load_agent_memory` (022) keeps its signature, return type, and behavior: it is the raw view.
   - Add a doc comment on `load_effective_agent_memory` stating that any future code that hands memory to an agent must use the effective view.
2. **CLI** under `agent memory`:
   - `s3a-harness agent memory forget <Name> --target <t> [--target <t>]... --reason <text> --human <HumanId> --key <path.key> [--root <dir>]`
   - `s3a-harness agent memory correct <Name> --target <t> (--text <text> | --from <file>) --reason <text> --human <HumanId> --key <path.key> [--root <dir>]`
   - `s3a-harness agent memory summarize <Name> --target <t> --target <t> [--target <t>]... (--text <text> | --from <file>) --reason <text> --human <HumanId> --key <path.key> [--root <dir>]`
   - Target syntax: `long:<seq>` or `short:<session-uuid>:<seq>`.
   - `agent memory show` prints the **effective** view. With no amendments its output (plain and `--json`) must be byte-identical to today's, so `agent_memory_test` passes unedited. With amendments: a forgotten entry prints `[forgotten: amendment <n> by <human_id> (<status>): <reason>]` in place of its text; a corrected entry prints the corrected text and `(corrected: amendment <n> by <human_id> (<status>); original kept in file)`; summarized entries print `[summarized in amendment <n>]` and the summary prints once after them with `(summary by <human_id> (<status>))`.
   - `agent memory show --raw` prints the 022 raw view unchanged, preceded by one line: `Raw view: includes forgotten and replaced text kept in the file.`
   - Update usage and unknown-subcommand messages.
3. **Amendments change nothing else.** All 022 memory documents stay byte-identical; `list_all_documents` only ever grows; Tile 18, charter, rubric, assessment, signature documents, and the registry are unchanged.

## Out of scope (do not build)

- Rewriting or compacting the file to erase forgotten bytes; any "hard delete"
- Generating summaries (no model call, no concatenation of texts as a fallback)
- Amending charters, rubrics, assessments, or signatures
- Any agent-facing or MCP path to read or write amendments
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/memory_amendments_test.rs` and commit it **before** any implementation. Use real temp dirs, agents made with `agent init <Name> --root <dir> --profile <id>`, and the built binary. Run the main cases with a scholar agent and repeat case 1 with a non-scholar profile id taken from `known_profile_ids()` at runtime (not hardcoded). Test keys: `ed25519_dalek::SigningKey::from_bytes` on fixed, distinct seeds for `Ashley` and `Bob`, written as `.key`/`.pub` hex files (`0o600` on Unix under `#[cfg(unix)]`), registered with `agent human add`. On current main these tests must fail. Record the failure.

Required cases:

1. **Forget round trip from the file.** Add long-term entries 0–2. `memory forget ResearchAssistant --target long:1 --reason "stale" --human Ashley --key ashley.key`. Read `s3a-harness/agent/memory-amendment/000000.v1.json` directly: `action` `forget`, one target with `seq` 1 and `sha256` equal to the SHA-256 of the stored bytes of `memory/long/000001.v1.json` (computed in the test), `text` null, `prev_sha256` null. Rebuild the signed message in the test from the documented format and verify `signature_hex` with Ashley's public key.
2. **Nothing is deleted.** After a forget, a correct, and a summarize, every 022 memory document is byte-identical to before, and `list_all_documents` contains every key it had before plus exactly the three amendment keys.
3. **Effective view hides forgotten text.** Plain `memory show` and `--json` do not contain entry 1's text anywhere; they contain the exact forgotten line; `--raw` does contain it, after the raw-view line.
4. **Correct and summarize.** `correct --target long:2 --text "<new>"` makes `show` print the new text and the corrected line; correcting it again makes the latest win. `summarize --target short:<S1>:0 --target short:<S1>:1 --text "<summary>"` hides both originals in the effective view and prints the summary once.
5. **Refusals write nothing** (agent file SHA-256 unchanged): unregistered human; revoked key; `--key` of Bob with `--human Ashley`; target that does not exist; forget an already forgotten target; correct a forgotten target; summarize one target; summarize across long and short; summarize across two sessions; duplicate target; empty reason; `correct` with no text; `forget` with `--text`; missing `--key`/`--human`/`--reason`; malformed target strings (`long:`, `long:x`, `short:not-a-uuid:0`, `mid:0`).
6. **Tampering fails closed.** Each makes `load_effective_agent_memory` `Err`, `memory show` exit non-zero without printing any memory text, and further amendments refuse: (a) overwrite amendment 0 changing only `reason`; (b) overwrite the **target** memory tail entry so its bytes no longer match `targets[].sha256`; (c) a well-formed next amendment signed by Bob's key but carrying Ashley's `public_key_hex`; (d) a gap (`000003` when only `000000` exists).
7. **Revocation is labeled, not hidden.** After case 1, revoke Ashley's key: `show` exits 0, the entry stays forgotten, and the line shows `(key_revoked)`.
8. **022 behavior unchanged without amendments.** For an agent with memory but no amendments, plain and `--json` `memory show` output is byte-identical to the output captured from the same commands before any amendment command ran; `agent_memory_test` passes unedited.
9. **Sealed fails closed, reads work.** After `agent seal`, `memory forget` refuses with a sealed message and bytes unchanged; `memory show` still prints the effective view.
10. **Grants nothing; no agent path.** Tile 18 bytes, charter, rubric, assessment, and signature documents unchanged after amendments. Walk every `.rs` file under `env!("CARGO_MANIFEST_DIR")/src` at runtime: only `memory_amendment.rs`, `lib.rs`, and `main.rs` may contain `memory_amendment`, `amend_agent_memory`, or `load_effective_agent_memory`; `mcp.rs`, `tools.rs`, and `enforcement.rs` contain none of them.
11. **No secrets.** The agent file bytes and all command output contain neither Ashley's seed hex (lower or upper) nor the raw seed bytes.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test memory_amendments_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Store amendments under `s3a-harness/agent/memory/amendment/` instead. Case 8 (022 verification now fails) must fail.
2. Implement forget by overwriting the target document with empty text. Case 2 must fail.
3. Skip signature verification on read. Case 6(c) must fail.
4. Skip the target hash pin check on read. Case 6(b) must fail.
5. Leave `targets_sha256` out of the signed message (keep the stored targets). Case 1 (independent verify) must fail.
6. Print the original text of forgotten entries in the default view. Case 3 must fail.
7. Allow `correct` on a forgotten target. Case 5 must fail.
8. When `summarize` has no text, store the joined original texts. Case 5 must fail.
9. Treat a revoked key as an error on read. Case 7 must fail.
10. Remove `ensure_agent_file_writable` from `amend_agent_memory`. Case 9 must fail.
11. Change the no-amendment `show` output (for example add a header line). Case 8 must fail.
12. Call `load_effective_agent_memory` from `mcp.rs`. Case 10 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test human ids (`Ashley`, `Bob`), seeds, memory texts, reasons, and summaries and report the result (the expected answer is zero matches in files you touched). Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-02-memory-amendments` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/memory_amendments_test.rs` only (plus this prompt file at `prompts/named-agents/NA-02-memory-amendments.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/memory_amendment.rs` (new), `src/agent_memory.rs` (only to expose a private helper as `pub(crate)`; no behavior change), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section plus the forget-hides-not-erases limit), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-02-memory-amendments, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified; the 022 memory key scheme, parser, and stored format were not changed; no 022 memory document was rewritten; no summary text is generated by code; no MCP or agent-facing tool reads or writes amendments. State the known limits: forget hides but does not erase (original bytes remain in the file); on an unsealed file the last entry of any stream can be replaced without breaking the chain; a replaced memory tail is caught when an amendment pins it.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-02-memory-amendments`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
