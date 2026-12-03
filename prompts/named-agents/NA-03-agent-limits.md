# NA-03: Read, write, and egress limits declared per agent, checked deny-by-default (limits only narrow; they never grant)

Series: **named agents** (the trustworthy-agent file), prompt NA-03 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-03-agent-limits.md`. Branch: `feat/na-03-agent-limits`. Log heading: `## NA-03-agent-limits, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-03` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 021 charter (#246) and 030 human key registry (#263); 031 viewer sandbox confinement (#264, adds `Sandbox::resolve_read_path`). All merged.
- NA-01 and NA-02 are not required (independent), but run the series one job at a time.

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `021-agent-charter`, `030-signed-human-assessments`, and Dave's 031 commit message (`git show c5528b2`); `AGENTS.md` if present
- `crates/s3a-harness/src/sandbox.rs`: `Sandbox::new`, **`resolve_read_path`** (031: NUL, drive/UNC strings, `..`, root-relative join, canonicalize + component-wise `starts_with`, deepest-existing-ancestor for missing paths). Call it; do not copy or change it.
- `crates/s3a-harness/src/proxy.rs`: `HostAllowlist::new` / `is_allowed` and `extract_host_from_str`. Read only. Note two behaviors you must guard against at **set** time, without changing `proxy.rs`: the pattern `*` allows every host, and a pattern like `*example.com` (no dot) also matches `badexample.com`.
- `crates/s3a-harness/src/config.rs` `NetworkConfig` (the run-config allowlist; unrelated to this slice, read only)
- `crates/s3a-harness/src/agent_assessment.rs` `sign_agent_assessment` (the signing pattern to follow), `human_keys.rs`
- `crates/s3a-harness/src/enforcement.rs`: read only. This slice does not wire limits into the gate (NA-13 does, after Dave's renames).

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

A named agent's charter lists tools, but nothing in the agent file says **which files it may read or write or which hosts it may reach**. Ashley's rule is deny by default. This slice lets a registered human record those limits in the agent's own file, signed, and gives the harness one library function per kind of access that answers "inside the declared limits or not". No limits recorded means everything is denied.

Limits only **narrow**. "Inside the limits" never means allowed: the call still needs the permission policy and, for live changes, customer contact, or personal data, a human gate. This slice does not enforce anything at runtime yet; NA-13 wires these checks into `run`/`mcp`/the credential proxy after Dave's store and MCP renames land. Say so in the README.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| limits versions | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/limits/<seq>.v1.json` |

The latest entry is in force for checks; earlier entries are history.

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Stored format

```json
{
  "schema": "s3a.agent.limits",
  "version": 1,
  "agent_name": "<file stem>",
  "agent_id": "0x…",
  "seq": 0,
  "prev_sha256": null,
  "read_paths": ["docs", "inbox/2026"],
  "write_paths": ["drafts"],
  "egress_hosts": ["api.example.org", "*.example.net"],
  "human_id": "…",
  "public_key_hex": "<64 lowercase hex>",
  "registry_key_seq": 0,
  "signature_hex": "<128 lowercase hex>",
  "written_at_ms": 0
}
```

(The paths and hosts above illustrate shape only; none may appear in production code.)

Signed message (`pub fn agent_limits_message(...) -> Vec<u8>`): header `s3a.agent.limits.v1`, then `agent_name=`, `agent_id=`, `seq=`, `prev_sha256=` (hex or `null`), `read_paths_sha256=`, `write_paths_sha256=`, `egress_hosts_sha256=` (each the SHA-256 of the list written one item per line with `\n` after each, in stored order), `human_id=`, `public_key_hex=`.

Rules (checked at `set` time; refuse and write nothing on any violation):

- Paths are root-relative, `/`-separated, 1–512 characters, no empty component, no `.` or `..` component, no leading `/`, no `\`, no `:`, no NUL, no control characters. Stored as given; duplicates refused. An empty list is allowed and means "none of this kind".
- Hosts are lowercase; each is either an exact host name (letters, digits, `-`, `.`; no scheme, port, path, or `@`) or `*.` followed by such a host name. `*` alone, `*foo.com` (no dot after `*`), IP-literal wildcards, and anything with a scheme or port are refused. Duplicates refused.
- At most 256 entries per list.
- Signed by a human with an **active** registry key (030 rules: `--key` must derive the active key for `--human`).
- A `set` identical to the current version is refused ("no change").

## Goal

1. **Library API** in a new `crates/s3a-harness/src/agent_limits.rs`, re-exported from `lib.rs`:
   - `set_agent_limits(root, name, &AgentLimitsInput, human_id, signing_key) -> Result<AgentLimitsEntry, StoreError>`
   - `load_agent_limits(root, name) -> Result<AgentLimitsView, StoreError>`: `current: Option<…>`, `current_seq`, `current_sha256` (of stored bytes; NA-04 pins it), signature status per entry, and history.
   - Pure checks that take the view (so NA-13 can call them without re-reading the file per call):
     - `check_read(view, sandbox: &Sandbox, requested: &str) -> Result<PathBuf, LimitDenied>`
     - `check_write(view, sandbox: &Sandbox, requested: &str) -> Result<PathBuf, LimitDenied>`
     - `check_egress(view, host_or_url: &str) -> Result<(), LimitDenied>`
   - Semantics: no current limits → `Err(LimitDenied::NoLimitsRecorded)` for every check. Paths: first `sandbox.resolve_read_path(requested)` (any sandbox error is a denial), then the resolved path must equal or lie under `root.join(declared)` for some declared path, compared **by path components** (`docs` must not cover `docs-old` or `docsx`). For `check_write` use the same confinement against `write_paths` only (read paths never allow writes). Egress: `HostAllowlist::new(egress_hosts).is_allowed(host_or_url)`; the set-time rules above keep its `*` and no-dot behaviors out.
   - `LimitDenied` is an enum with a `Display` naming the reason (`no limits recorded`, `outside declared read paths`, `outside declared write paths`, `host not in declared egress hosts`, `sandbox violation: …`).
2. **CLI** under `agent`:
   - `s3a-harness agent limits set <Name> --from <limits.json> --human <HumanId> --key <path.key> [--root <dir>]` (input JSON has exactly `read_paths`, `write_paths`, `egress_hosts`; `deny_unknown_fields`)
   - `s3a-harness agent limits show <Name> [--json] [--root <dir>]` (no limits: `No limits recorded for <Name>: every read, write, and egress check is denied.` exit 0)
   - `s3a-harness agent limits check <Name> (--read <path> | --write <path> | --egress <host-or-url>) [--json] [--root <dir>]`: inside → exit 0 and print `inside declared limits (still subject to the permission policy and human gates)`; outside → exit 1 and print `denied: <reason>`. Never print `allowed` or `approved`.
3. **Limits grant nothing.** Setting limits leaves Tile 18 (including `allowed_tool_mask`), the charter, memory, rubric, assessment, signature documents, and the registry unchanged. `EnforcementGate` does not read limits in this slice.

## Out of scope (do not build)

- Wiring limits into `run`, `mcp`, `ToolRegistry`, `EnforcementGate`, or `CredentialProxy` (NA-13, after Dave)
- Changing `HostAllowlist`, `Sandbox`, `NetworkConfig`, or their behavior
- Rate limits, byte quotas, token budgets, time windows
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/agent_limits_test.rs` and commit it **before** any implementation. Real temp dirs, real agent files (`agent init`), the built binary for CLI cases, test keys made from fixed seeds as in 030's test. Use a non-scholar profile id from `known_profile_ids()` at runtime for at least cases 1 and 3. Create real files and folders in the temp root for path checks (`docs/a.txt`, `docs-old/b.txt`, `drafts/`, and a file outside the root). On current main these tests must fail. Record the failure.

Required cases:

1. **Round trip from the file.** `limits set` writes `s3a-harness/agent/limits/000000.v1.json`; read it directly: lists exactly as given, `prev_sha256` null; rebuild the message from the documented format and verify `signature_hex` with the human's public key. `limits show --json` reports `current_sha256` equal to the SHA-256 of the stored bytes.
2. **Deny by default.** With no limits recorded, `limits check --read docs/a.txt`, `--write drafts/x`, and `--egress api.example.org` all exit 1 with `no limits recorded`; the library returns `LimitDenied::NoLimitsRecorded` for each.
3. **Path semantics.** With `read_paths ["docs"]`, `write_paths ["drafts"]`: `--read docs/a.txt` inside; `--read docs-old/b.txt` denied; `--read docs/../docs-old/b.txt` denied; `--read ../outside.txt` denied; an absolute path to a file outside the root denied; `--read C:\x` and `--read \\server\share` denied; `--write docs/a.txt` denied (read paths never allow writes); `--write drafts/new.txt` (missing file) inside. On Unix only (`#[cfg(unix)]`), a symlink inside `docs/` pointing outside the root is denied.
4. **Egress semantics.** With `["api.example.org", "*.example.net"]`: `api.example.org` inside; `https://api.example.org:443/v1` inside; `www.example.org` denied; `a.example.net` inside; `example.net` follows `HostAllowlist` (assert whatever it actually does, read from the code, and say which in a test comment); `badexample.net` denied.
5. **Set-time refusals write nothing** (file SHA-256 unchanged): `*`; `*example.net`; `http://x.org`; `x.org:443`; path `../x`; `/abs`; `a\b`; `a//b`; `./a`; `C:/x`; duplicate entries; 257 entries; an unknown JSON field; unregistered human; key mismatch; an identical repeat of the current version.
6. **Versions.** A second `set` writes `000001` chained to `000000`; checks use the latest only (a path in v0 but not v1 is now denied).
7. **Tampering fails closed.** (a) overwrite entry 0 changing one path → chain breaks at entry 1; (b) a next entry signed by another human's key carrying the first human's `public_key_hex`; (c) a gap. Each makes `limits show` and `limits check` exit non-zero (check prints no `inside` line) and `limits set` refuse.
8. **Sealed fails closed, reads work.** After `agent seal`, `limits set` refuses with bytes unchanged; `limits show` and `limits check` still work.
9. **Limits grant nothing.** Record Tile 18 bytes and every Tile 23 document's bytes; set limits; all unchanged except the new limits key. Build `EnforcementGate::new()` with no policy: a write-class call on a path inside `write_paths` is still denied with the same message as before. Walk every `.rs` file under `env!("CARGO_MANIFEST_DIR")/src` at runtime: only `agent_limits.rs`, `lib.rs`, and `main.rs` may contain `agent_limits` or `check_egress`; `enforcement.rs`, `mcp.rs`, `tools.rs`, and `proxy.rs` contain none of them.
10. **Wording.** No output of any `limits` command contains the words `allowed` or `approved` (case-insensitive), except inside echoed user paths.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test agent_limits_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Return `Ok` when no limits are recorded. Case 2 must fail.
2. Compare paths with `str::starts_with` instead of path components. Case 3 (`docs-old`) must fail.
3. Skip `resolve_read_path` and join the requested path to the root directly. Case 3 (`..` or absolute) must fail.
4. Let `check_write` also accept `read_paths`. Case 3 (`--write docs/a.txt`) must fail.
5. Accept `*` as a host pattern. Case 5 must fail.
6. Accept `*example.net`. Case 5 must fail.
7. Use the first version instead of the latest. Case 6 must fail.
8. Skip signature verification on read. Case 7(b) must fail.
9. Skip the `prev_sha256` check. Case 7(a) must fail.
10. Remove `ensure_agent_file_writable` from `set_agent_limits`. Case 8 must fail.
11. Call `load_agent_limits` from `enforcement.rs`. Case 9 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test paths and hosts (`docs`, `drafts`, `api.example.org`, `example.net`), human ids, and seeds and report the result (the expected answer is zero matches in files you touched). Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-03-agent-limits` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/agent_limits_test.rs` only (plus this prompt file at `prompts/named-agents/NA-03-agent-limits.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/agent_limits.rs` (new), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section, plus: not yet enforced at runtime; NA-13 wires it), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-03-agent-limits, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified (`sandbox.rs` and `proxy.rs` were only called); limits are not read by enforcement, MCP, `ToolRegistry`, or the proxy; Tile 18 is unchanged. State the known limits: not enforced at runtime until NA-13; on an unsealed file the last limits entry can be replaced without breaking the chain; `HostAllowlist` behaviors that the set-time rules exclude.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-03-agent-limits`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
