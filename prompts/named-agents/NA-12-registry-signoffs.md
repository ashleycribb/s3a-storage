# NA-12: Human sign-offs for judgment actions checked against the human key registry, bound to the exact call, single use across restarts (the human stays the decider)

Series: **named agents** (the trustworthy-agent file), prompt NA-12 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-12-registry-signoffs.md`. Branch: `feat/na-12-registry-signoffs`. Fill the reserved `prompts/LOG.md` placeholder headed `## NA-12-registry-signoffs` in place, adding the date so it reads `## NA-12-registry-signoffs, YYYY-MM-DD HH:MM`. Do not append a new log entry.

Numbering note: this series uses its own `NA-` numbers so it can never collide with Dave's global `NNN-` numbers. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-12` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was originally written against `c5528b2` and checked against `origin/main` `4ac5ee9dd2fae3394e03edaad67eb77e9cff8ee8` (PR #391) on December 29, 2026. At that commit, `crates/s3a-harness/src/enforcement.rs` still only creates and verifies `s3a-harness-signoff-v1`, keeps used nonces in memory, and has no registry loading function. Read the real code before you write anything, and adapt to any later changes. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 030 human key registry (#263).
- **NA-11 sealed write doors**.
- **Dave's MCP/tool renames and the `agent.rs` split** (prompts **042**, **044**, **045** and **046**, audit steps 5–8; **043**, audit step 9, runs between 042 and 044, so it is merged first too) merged, so this lands on final names; Dave's 038 merged. If Dave has a prompt touching `enforcement.rs` or MCP startup open, stop.

These dependencies are merged: 030 (#263), NA-11 (#371), 038 (#272), 042 (#340), 043 (#342), 044 (#343), 045 (#344), and 046 (#345). Work in `ashleycribb/s3a-storage` (local clone `C:\Users\Ashley\Downloads\s3a`). Check `git status` and preserve any local changes. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Allowed to modify here: `crates/s3a-harness/src/enforcement.rs`, the MCP server startup code (`mcp.rs` where `S3AMcpDispatcher::new` builds `EnforcementGate::new()`, exposed by `S3AMcpDispatcher::enforcement_gate()`, and `run_mcp_server` in `main.rs`), the `ToolRegistry` construction site (on `4ac5ee9`: `tools.rs` around line 1237, exposed by `ToolRegistry::enforcement_gate()`) only to load the registry, and a new `crates/s3a-harness/src/signoff_nonces.rs`. Still do not modify: `permissions.rs`, `profile.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, the store, `s3a-agent-registry`, `s3a-pack-scholar`, `s3a-core`, `s3a-engine`, `.github/`, `AGENTS.md`, or any existing test. Do not modify `runtime.rs`; wire runtime gates from their callers in `main.rs`. **Do not touch `gate_approval_verbs_tests`.** Before you open the PR, `git fetch origin` and `git merge origin/main` into your branch. If that merge conflicts, keep both sides; never drop Dave's lines or another NA prompt's placeholder or filled entry.

Read first:

- `prompts/LOG.md` entries `030`, `NA-11`, `049`, and Dave's MCP/agent split entries; `AGENTS.md`; `crates/s3a-harness/tests/sealed_write_doors_test.rs`
- `enforcement.rs` in full: `SignOff` (`s3a-harness-signoff-v1` message: human, agent, action, target, expiry, nonce), `verify_signoff` (checks agent/action/target, expiry, registered key, signature, then inserts `human:nonce` into an **in-memory** `used_nonces` set), `register_human` (on `c5528b2` only tests call it), `decide`, `check_with`, `call_target`
- `human_keys.rs`: `load_human_keys`, statuses
- `tests/enforcement_tests.rs` (how sign-offs are tested today; pass unedited)

- On `4ac5ee9`, `load_human_keys(root)` returns `HumanKeyRegistryView`, whose `keys` are `HumanKeyStatus` entries with `human_id`, `public_key_hex`, `add_seq`, and `status`. A missing registry returns an empty view; an unverifiable one returns `Err`.
### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

The gate already requires a signed human sign-off for human-only actions (judgments, approvals, custody, merges), but (1) the keys it trusts are only ever registered in memory by tests, so a running harness trusts nobody, or whatever code registers; (2) a sign-off binds agent, action, and target but not the call's other arguments, so the same token can approve a different payload for the same target; (3) used nonces are forgotten on restart, so a token can be replayed after a restart until it expires. This slice makes the gate trust exactly the active keys in `<root>/humans/registry.s3a`, binds each sign-off to the exact arguments, and remembers used nonces in a `.s3a` file.

A sign-off remains what it is today: one human's decision about one exact call. The registry says whose key it is; it never makes the gate approve anything on its own. Revoking a key in the registry makes that human's future sign-offs fail.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Goal

1. **Registry-backed humans.** `EnforcementGate::load_humans_from_registry(&self, root) -> Result<usize, StoreError>`: loads `load_human_keys(root)`, registers each **active** key (revoked keys are not registered), returns the count. An unverifiable registry is `Err`, and callers must then refuse to start (fail closed) rather than run with no humans silently. A missing registry is `Ok(0)` and the startup log line says `no human keys registered in <path>: human-only actions will be denied`. Call it at MCP server startup and wherever the runtime builds a gate, with the harness `--root`. In `run_mcp_server`, load the registry after building the dispatcher and before either the HTTP branch (`serve_mcp_http`) or the stdio loop, so both transports use it. In `main.rs`, `AgentRuntime::new` is called around lines 924, 1075, and 1658. Each `AgentRuntime` owns a separate gate through its public `tools` field (`runtime.tools.enforcement_gate()`). Load the same client's registry into each production runtime gate there, using that runtime's actual root, and refuse to start if loading fails. Leave constructors and in-memory behavior used by existing tests intact where they intentionally build rootless gates. Add a new test proving that the actual MCP server startup path loads the registry and refuses an unverifiable registry.

2. **Sign-off v2 bound to arguments.** New message `s3a-harness-signoff-v2` with the v1 fields plus `args_sha256`: SHA-256 of the call's arguments with the `human_signoff` key removed, serialized as canonical JSON (object keys sorted recursively, no insignificant whitespace; write `pub fn canonical_args_sha256(args: &Value) -> String` and document the rules). Add `SignOff::sign_v2(...)` and an optional `version` field (absent = 1). On `c5528b2` eight existing tests in `enforcement_tests.rs` and `protocol_and_sandbox_tests.rs` build v1 tokens with `SignOff::sign`; they must pass **unedited**. So the rule is explicit, not a fallback: a gate whose humans came from `load_humans_from_registry` (registry mode) accepts **only** v2 and refuses v1 with `sign-off version not supported in registry mode`; a gate whose humans were added only with `register_human` (no root) keeps exactly today's v1 behavior. A gate may not mix the two: `register_human` keeps its signature, and on a registry-mode gate it registers nothing and logs why; `load_humans_from_registry` on a gate that already has `register_human` keys returns `Err` and loads nothing. Flag in the PR and CHANGELOG that registry-mode harnesses need v2 tokens. Skip serializing `version` when it is absent, so v1 serialization stays unchanged. Unknown versions must be refused.

3. **Durable single use.** Used nonces are appended to `<root>/humans/signoff-nonces.s3a` (Tile 23 stream `s3a-harness/human/signoff-nonce/<seq>.v1.json` with `human_id`, `nonce`, `agent_id`, `action`, `args_sha256`, `expires_at`, `used_at`, chained like 030). `verify_signoff` checks the file (and the in-memory set) before accepting and appends before returning `Ok`; if the append fails, deny (fail closed, same as the audit-write rule). When the gate has no root (tests using `EnforcementGate::new()` directly), keep today's in-memory behavior. Follow `human_keys::add_human_key` for creating a new document file with `ConcurrentTileWriter::create` and writing with `s3a_engine::document::write_document_record_kind`. Before opening or writing an existing nonce file, call NA-11's `named_agent::ensure_s3a_writable` (PR #371); a missing file is allowed to be created. `ensure_agent_file_writable` rejects missing files, so use it only after the file exists. The NA-11 inventory test scans each source file and requires a seal guard in any file that writes documents. A sealed or unverifiable nonce file must deny the sign-off and remain byte-for-byte unchanged. The MCP dispatcher and the agent runtime have separate gates, and separate processes may use the same root. Make the durable read, replay check, and append one exclusive operation across threads and processes, using existing engine capabilities without changing `s3a-engine`. If a concurrent attempt cannot safely record the nonce, deny it. Treat a corrupt nonce file as an error, never as an empty set.

4. **Human CLI to issue a sign-off** (the human runs it; it prints a token JSON for the human to hand to the waiting call): `s3a-harness agent signoff --agent-id <id> --action <tool> --target <target> --args <args.json> --expires-in <seconds> --human <HumanId> --key <path.key> [--root <dir>]`. The human must have an active registry key matching `--key`. The nonce is random (`uuid::Uuid::now_v7` or OS randomness). Never prints the seed.
5. Nothing else in `decide` changes: core still denied, `ToolRule::Never` still wins, the attached-approver path still works, and every decision is still audited.

## Out of scope (do not build)

- Delivering tokens to agents or a UI for approvals; push notifications
- Fixing `gate_approval_verbs_tests`
- Using contracts or limits in the gate (NA-13)
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/registry_signoffs_test.rs` and commit it **before** any implementation. Use a temp root with `agent human add` for `Ashley` (and `Bob`), fixed seeds, and the gate built the way MCP startup builds it after your change (fail-first: that API does not exist yet). On your base these tests must fail. Record the failure.

Required cases:

1. **Registry keys are trusted, others are not.** After `load_humans_from_registry`, a v2 sign-off from Ashley for a human-only tool call is allowed and audited with `signed_off_by: Ashley`; a sign-off signed by an unregistered key is denied.
2. **Revocation.** Revoke Ashley's key, reload: her new sign-offs are denied (`unregistered human`).
3. **Bound to arguments.** A token issued for `{"target": "t", "body": "A"}` is denied for `{"target": "t", "body": "B"}`; key order in the args object does not matter (`canonical_args_sha256` equal for reordered keys, computed in the test independently).
4. **Single use across restarts.** Use a token once (allowed), drop the gate, build a new one on the same root, present the same token: denied `already used`; the nonce stream in `humans/signoff-nonces.s3a` has one entry whose fields match.
5. **Fail closed.** A junk `humans/registry.s3a` makes `load_humans_from_registry` `Err` and MCP startup exit non-zero with a message naming the registry. A nonce file that cannot be written (sealed in place) makes an otherwise valid sign-off denied, and the audit record says why.
6. **CLI issues a valid token.** `agent signoff …` output parses as a `SignOff` with `version` 2 that the gate accepts once; output and the nonce file contain no seed hex.
7. **v1 refused in registry mode only.** A correctly signed v1 token is denied by a registry-mode gate with `sign-off version not supported in registry mode`; the same token is still accepted by a gate built with `EnforcementGate::new()` + `register_human` (today's behavior). Mixing modes is refused.
8. **Nothing else changed.** All existing tests, including `enforcement_tests`, `gate_approval_verbs_tests`, and `sealed_write_doors_test`, pass unedited.

9. **Separate gates cannot reuse a sign-off.** Two independently loaded registry-mode gates on the same root present the same v2 token concurrently; exactly one allows it, and the nonce file remains a valid chain with one entry for that nonce.

10. **Damaged nonce storage denies.** A nonce file that cannot be parsed denies an otherwise valid sign-off and is left unchanged.

## Implementation rules

- One feature only. No stubs, no default or example data in production code, no fallbacks, no invented defaults. A missing value is an error or an explicit empty, never a placeholder.
- Use `s3a_engine::document` for every Tile 23 read and write. Do not hand-roll tile bytes or add a second document format.
- Reuse existing helpers instead of copying them: `agent_memory::{sha256_hex, now_ms, parse_seq_filename, normalize_session_uuid}`, `named_agent::{agent_file_path, load_matching_tile18_record, format_agent_id, ensure_agent_file_writable}`, `human_keys::{validate_human_id, load_signing_key_file, load_human_keys, normalize_and_validate_pubkey_hex}`. You may move shared stream-verification code into a private helper, but every existing test must still pass **unedited** and existing behavior must not change.
- Do not expose anything new through the MCP dispatcher, `ToolRegistry`, the viewer, or any agent-facing tool. The only write paths are the library API and the CLI a human runs.
- Windows-safe: paths with `Path::join`, no shell-outs, permission checks only under `#[cfg(unix)]`. Ashley runs Antigravity on Windows (`x86_64-pc-windows-gnu`).
- `cargo clippy --no-deps -p s3a-harness --lib --bins --tests -- -D warnings` clean for your files (report any pre-existing warning in files you did not touch), and `rustfmt --check` on every touched `.rs` file.
- `cargo test -p s3a-harness --no-fail-fast` passes apart from any actually observed pre-existing failures. Also run `cargo test -p s3a-core -p s3a-engine -p s3a-pack-scholar -p s3a-agent-registry` and report counts. Run `python spec/check-charter-sync.py` on Windows (`python3` on Linux). Do not mark anything `#[ignore]`.
- No new dependencies unless this prompt names one.

### Pre-existing failures (do not fix, do not hide)

Run the suite on your base before you change anything and write down exactly what fails. The NA-11 log records 372 passed and 0 failed for `cargo test -p s3a-harness --no-fail-fast`, and 0 failed for the other four crates. Current main CI at `4ac5ee9` passes formatting, clippy, and the test checks.

- At `4ac5ee9`, the `deny (advisories)` check on main fails because `Cargo.lock` pins `tiny_http` 0.12.0, which has RUSTSEC-2026-0729 and RUSTSEC-2026-0730. Do not change that dependency in this task. If a later commit has already fixed it, record the current result.
- On some Linux machines `proxy_tests::test_sandbox_env_contains_no_secrets` previously failed with "Permission denied (os error 13)"; record it only if it fails on your base.

Report the same list after your change, with counts. Anything new that fails is yours. Record SHA-256 hashes of the new test file before and after implementation.

## Mutation checks (required)

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test registry_signoffs_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Register revoked keys too. Case 2 must fail.
2. Leave `args_sha256` out of the message. Case 3 must fail.
3. Hash args without sorting keys. Case 3 (reordered keys) must fail.
4. Keep nonces in memory only. Case 4 must fail.
5. Allow when the nonce append fails. Case 5 must fail.
6. Treat an unverifiable registry as empty. Case 5 must fail.
7. Accept v1 tokens in registry mode. Case 7 must fail.
8. Refuse v1 tokens in no-root mode. Case 8 (existing tests) or case 7 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test human ids, seeds, tool names, and args and report the result (the expected answer is zero matches in files you touched). Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-12-registry-signoffs` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/registry_signoffs_test.rs` only (plus this prompt file at `prompts/named-agents/NA-12-registry-signoffs.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `src/enforcement.rs`, `src/signoff_nonces.rs` (new), the MCP/runtime gate construction sites (listed in the log), `src/main.rs` (CLI), `src/lib.rs`, `crates/s3a-harness/README.md` and `CHANGELOG.md` (breaking: sign-off v2), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Find the existing reserved placeholder entry in `prompts/LOG.md` headed `## NA-12-registry-signoffs` (or `## NA-12-registry-signoffs, …`) and fill it in in place. Add the date to the heading so it reads `## NA-12-registry-signoffs, YYYY-MM-DD HH:MM`. Do not append a new entry, do not move or rewrite other entries, and do not run `git checkout origin/main -- prompts/LOG.md` (that would wipe neighboring placeholders and filled entries). Do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- Find the existing reserved placeholder heading for this prompt in `crates/s3a-harness/README.md` (clearly marked `placeholder`) and fill that heading and its block in place. Do not append a new section and do not move the other placeholders.
- Before you open the PR, `git fetch origin` and `git merge origin/main` into your branch. If that merge conflicts, resolve them by keeping both sides; never drop Dave's lines or another NA prompt's placeholder or filled entry.
- In the log, confirm: the gate trusts only active registry keys; sign-offs are bound to exact arguments; nonces persist; sealed nonce files are never written; nothing else in `decide` changed; no existing test was edited. Flag the v1→v2 breaking change.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-12-registry-signoffs`. Do not merge; Ashley merges. Do not push to `main`, and do not tag. Do not force-push.
