# NA-08: Marketplace hooks, part 2: install a sealed named-agent file into a harness root with an install receipt; installing never authorizes

Series: **named agents** (the trustworthy-agent file), prompt NA-08 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-08-agent-install.md`. Branch: `feat/na-08-agent-install`. Log heading: `## NA-08-agent-install, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-08` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 014 (`agent seal`), 030 human key registry (#263).
- **NA-07 agent manifest** (install requires a verified manifest in the file).
- NA-03 agent limits (so the README can say an installed agent starts with no limits, which means deny by default).

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `014`, `030`, `NA-03`, `NA-07`; `AGENTS.md` if present
- `crates/s3a-harness/src/named_agent.rs`: `agent_file_path`, `validate_agent_name`, `seal_named_agent_file`, `load_agent_registry_from_file` (read only); `s3a_engine::verify_sealed_archive` (read only)
- `crates/s3a-harness/src/agent_manifest.rs` (NA-07): `load_agent_manifest`, signature status
- `crates/s3a-harness/src/human_keys.rs`: `load_human_keys` (the **installer's** registry, not the publisher's)
- `crates/s3a-harness/src/client_identity.rs` (NA-01): the receipt records which client root it was installed into

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

A marketplace hands a client a sealed `agents/<Name>.s3a`. Installing it should (1) prove the file is intact and sealed, (2) prove its manifest matches its Tile 18 record and was signed, (3) copy it into the client's harness root without overwriting anything, and (4) leave a receipt. It must **not** authorize the agent in any way: no policy, no key registration, no limits, no contract, no change to Tile 18 flags. An installed agent with no limits is denied everything (NA-03), and its human gates still apply. The installer's own humans then decide what, if anything, it may do.

The publisher's key usually is not in the client's registry. The receipt records the publisher key and its status **in the installer's registry** (`verified`, `key_revoked`, `key_not_registered`); `key_not_registered` is not an error, it is information for the human.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| install receipts | `<root>/installs/receipts.s3a` | `s3a-harness/install/receipt/<seq>.v1.json` |

Receipt entry: `schema` `s3a.agent.install.receipt`, `version` 1, `seq`, `prev_sha256`, `agent_name`, `agent_id`, `source_file_sha256` (of the bytes copied), `installed_path` (root-relative `agents/<Name>.s3a`), `manifest_seq`, `manifest_sha256`, `profile_id`, `publisher_human_id`, `publisher_public_key_hex`, `publisher_key_status_in_this_root`, `client_identity_seq` and `client_identity_sha256` (or both `null` if this root has no client identity), `installed_by_human_id`, `public_key_hex`, `registry_key_seq`, `signature_hex`, `written_at_ms`. The installing human signs (`pub fn install_receipt_message(...)`, header `s3a.agent.install.receipt.v1`, one `field=value` line per non-signature field above except `written_at_ms`).

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Rules

- Source: a path to a `.s3a` file (anywhere the human points; this is the human's CLI). It must be sealed and verify (`verify_sealed_archive` → `is_sealed` and no error). Unsealed or unverifiable → refuse.
- The agent name is the source file stem; it must pass `validate_agent_name`; the file must hold a Tile 18 record matching `hash_iri(name)` (use `load_matching_tile18_record`).
- The file must hold a current manifest that loads and verifies with NA-07's rules (IRIs match Tile 18, signature verifies with the key in the entry). A file with no manifest is refused.
- Destination `<root>/agents/<Name>.s3a` must not exist (never overwrite). Copy to a sibling temp file, check its SHA-256 equals the source's, then rename into place (same Windows caveat as `seal_named_agent_file`: no still-open mmap on the target).
- The installing human (`--human --key`) must have an active key in **this root's** registry.
- After copying, the installed file's bytes equal the source bytes exactly. Install never writes into the agent file (it is sealed anyway).
- If writing the receipt fails after the copy, remove the copied file and report the failure (no installed agent without a receipt).

## Goal

1. **Library API** in a new `crates/s3a-harness/src/agent_install.rs`: `install_agent_file(root, source: &Path, installer_human_id, signing_key) -> Result<InstallReceiptEntry, StoreError>` and `load_install_receipts(root) -> Result<InstallReceiptsView, StoreError>` (missing file = empty; each receipt with its signature status and whether `agents/<Name>.s3a` still has `source_file_sha256`).
2. **CLI**: `s3a-harness agent install <path/to/Name.s3a> --human <HumanId> --key <path.key> [--root <dir>]` (prints the installed path, the publisher line `Publisher: <id> (key <status> in this harness's registry)`, and: `Installed. This grants no permission: the agent has no limits, no contract, and no policy in this harness until a human adds them.`) and `s3a-harness agent installs [--json] [--root <dir>]`.
3. **Grants nothing.** After install: Tile 18 bytes equal the source's; no limits, contract, policy, key, or charter document is created; `humans/registry.s3a` and `client/identity.s3a` are unchanged; `agent limits check <Name> --read <anything>` says `no limits recorded`.

## Out of scope (do not build)

- Downloading from a marketplace, any network call, a listing format, payment, licensing
- Registering the publisher's key in the installer's registry
- Uninstall, upgrade, or replacing an installed agent
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/agent_install_test.rs` and commit it **before** any implementation. Build a publisher root (agent init, charter, publisher key `Pat`, `manifest set`, `agent seal`) and a separate installer root (installer key `Ashley`, optional `client set`). Fixed seeds. On current main these tests must fail. Record the failure.

Required cases:

1. **Install round trip.** Install the sealed file into the installer root: `agents/<Name>.s3a` bytes equal the source bytes; `installs/receipts.s3a` entry 0 read directly has `source_file_sha256` equal to the test's hash, `publisher_key_status_in_this_root` `key_not_registered`, the client identity seq/hash of the installer root, and a signature that verifies against a message rebuilt in the test.
2. **Publisher key status is information.** Register `Pat`'s public key in the installer root first: status `verified`. Revoked: `key_revoked`. Install still succeeds in all three.
3. **Refusals leave both roots unchanged** (no `agents/<Name>.s3a`, receipts SHA-256 unchanged): unsealed source; source with one byte flipped after sealing; source without a manifest; manifest whose IRIs were tampered before sealing (build it with `write_document_record_kind`, then seal); a source whose stem is `../x` or has a space; destination already exists (bytes of the existing file unchanged); installer not registered; installer key mismatch.
4. **Grants nothing.** After install: no limits/contract/charter key added to the file (it is byte-identical to the source); `agent limits check <Name> --read x` exits 1 with `no limits recorded`; registry and client identity bytes unchanged; `EnforcementGate::new()` still denies a write-class call for the agent. Walk `src/`: only `agent_install.rs`, `lib.rs`, `main.rs` contain `install_agent_file`; `enforcement.rs`, `mcp.rs`, `tools.rs` none.
5. **Receipts verify and fail closed.** Tamper receipt 0 (chain or signature) → `agent installs` exits non-zero. A later byte change to the installed agent file shows `installed file changed since install` in `agent installs` (exit 0).
6. **No temp files left.** After success and after each refusal, the installer `agents/` folder holds only expected files.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test agent_install_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Skip the sealed check. Case 3 (unsealed) must fail.
2. Skip `verify_sealed_archive` errors (accept a flipped byte). Case 3 must fail.
3. Skip manifest verification. Case 3 (tampered manifest) must fail.
4. Overwrite an existing destination. Case 3 must fail.
5. Register the publisher key into the installer registry during install. Case 4 must fail.
6. Treat `key_not_registered` as an error. Case 1 must fail.
7. Leave the copied file in place when the receipt write fails (simulate by making `installs/` a file). Case 6 must fail.
8. Call `install_agent_file` from `mcp.rs`. Case 4 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test agent names, human ids (`Pat`, `Ashley`), and seeds and report the result (the expected answer is zero matches in files you touched). Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-08-agent-install` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/agent_install_test.rs` only (plus this prompt file at `prompts/named-agents/NA-08-agent-install.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/agent_install.rs` (new), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-08-agent-install, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified (`named_agent.rs` only called); install never writes into the agent file, never registers keys, never creates limits, contracts, or policy. State the known limit: a receipt proves which bytes were installed and who installed them, not that the publisher is trustworthy.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-08-agent-install`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
