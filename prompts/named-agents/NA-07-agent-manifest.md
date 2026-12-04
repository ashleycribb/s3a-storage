# NA-07: Marketplace hooks, part 1: a signed manifest in the agent file with the profile id and the full OWL ontology and xAPI profile IRIs, checked against Tile 18

Series: **named agents** (the trustworthy-agent file), prompt NA-07 of NA-01…NA-13. Save this file in the repo as `prompts/named-agents/NA-07-agent-manifest.md`. Branch: `feat/na-07-agent-manifest`. Log heading: `## NA-07-agent-manifest, YYYY-MM-DD HH:MM`.

Numbering note: this series uses its own `NA-` numbers so it can never collide with the global `NNN-` numbers. Dave owns the global numbers: 025–029 and 031 are merged, 032–039 are written or queued, and his next global number is 040 or higher. Before you start, look in `prompts/named-agents/` and `prompts/LOG.md` on `origin/main`, and in Ashley's local `prompts/` and `prompts/named-agents/` folders. If `NA-07` is already used for something else, take the next free `NA-` number and use it in the file name, the branch, and the log. Never reuse a number, and never edit a prompt file after it has been run (add a new one instead).

**Re-read main first.** This prompt was written against `origin/main` `c5528b2` (PR #264, 031 viewer sandbox confinement). Earlier NA prompts and Dave's prompts may have changed the code since then. Read the real code before you write anything. If a function, file, key, or CLI shape named here has moved or been renamed, use the real one and say so in the log. If something this prompt asks for already exists on main, stop and report it instead of building it twice. If an earlier NA prompt was renumbered, follow the real number.

Depends on (all must be merged on `origin/main`):

- 014 named agent file (#245), 021 charter (#246), 025–028 profile trait / required `--profile` / Tile 18 core / agent-registry crate (#250–#253), 030 human key registry (#263).
- No NA prompt is required, but run the series in order, one job at a time.

If every item above is on `origin/main`, this prompt is ready to run. One Antigravity job at a time: if any other prompt (yours or Dave's) is running, do not start this one.

## Coordination with Dave's work (read before anything else)

Dave is generalizing `s3a-harness` into a domain-neutral core for the standalone harnessrack service. As of 2026-12-02: 025–029 and 031 are merged; 032/033 (S3A-QL executor in `s3a-engine`), 034/035 (graph archive errors), 036 (`AGENTS.md` + `engine-lint` CI job), 037 (QL doc-drift tests), 038 (`s3a_query` cited answers in `tools.rs`/`mcp_scholar.rs`), and 039 (rustfmt of two test files) are written or queued. Still planned and not yet written: the store rename (`list_verbs` / `get_actor_timeline`), moving literature tools behind the scholar profile, splitting `agent.rs`, a profile-selected validator in `store.rs`, the docs/CLI identity rename, and moving viewer/`srs.rs`/VCS pieces into the scholar pack.

Unless a section below explicitly allows it, **do not modify** any of these: `crates/s3a-harness/src/mcp.rs`, `mcp_scholar.rs`, `tools.rs`, `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`, `config.rs`, `srs.rs`, `vcs.rs`; anything in `crates/s3a-agent-registry`, `crates/s3a-pack-scholar`, `crates/s3a-core`, `crates/s3a-engine`; `.github/`; `AGENTS.md`; `CLAUDE.md`; any existing test, fixture, or frozen vector. Calling public functions from those files is fine; changing them is not. If you find you need to change one, **stop** and explain why in the report instead.

- If `AGENTS.md` exists on main (Dave's 036), read it first and follow it.
- If `git merge origin/main` into your branch conflicts in `lib.rs`, `main.rs`, `README.md`, or `prompts/LOG.md` at PR time, keep both sides; never drop Dave's lines.

Read first:

- `prompts/LOG.md` entries `014`, `021`, `030`; Dave's 025–028 prompts in `prompts/` if present; `AGENTS.md` if present
- `crates/s3a-harness/src/named_agent.rs` `init_named_agent_file`: it stores only **hashes** of the IRIs in Tile 18 (`xapi_profile_iri_hash`, `owl_ontology_iri_hash`, computed with `s3a_pack_scholar::xapi::hash_iri`), from `--xapi-profile-iri` / `--ontology` or the profile's defaults; a profile with no IRI stores 0. The profile id itself is **not** stored anywhere in the file.
- `crates/s3a-agent-registry/src/lib.rs` `AgentRegistryRecord` (read only; frozen 64-byte layout)
- `crates/s3a-harness/src/profile.rs`: `parse_profile_id`, `profile_for`, `Profile::{id, addon_mask, default_xapi_profile_iri, default_owl_ontology_iri, declared_capabilities, records_financial_data}` (read only)
- `/workspace/designs/harness-generalize-audit.md` "Frozen formats" if you have it; otherwise the 025–028 LOG entries: the hashed scholar IRIs in existing files are frozen.

### Fit with the standalone harness (harnessrack) plan

Keep this slice domain-neutral: no scholar tools, no `ADDON_EDU`, no xAPI-only assumptions in new records, and no hardcoded profile ids in new code (read them from the profile trait: `known_profile_ids`, `parse_profile_id`, `profile_for`). The charter never grants permission. Deny by default. Live changes, customer contact, and personal data always need a human gate. `records_financial_data` stays false, and S3A holds no money or crypto. Human keys are plain Ed25519 keys in the hex format S3A already uses (030), so a later prompt can link them to S3A Vault or `gate://` identities; do not add vault or `gate://` fields now. Ashley decided (2026-12-01) that a harness built for a business is specific to that client: it is named for the client and carries a project number or project name, so one harness root = one client.

## Why this exists

To list a named agent in a marketplace (harnessrack), a reader must be able to tell what kind of agent the file is without trusting a side channel: which profile it was built for, and which OWL ontology and xAPI profile it is bound to. Tile 18 holds only 64-bit hashes of the two IRIs, and the profile id is not recorded at all. This slice adds a **manifest** document that states the full IRIs and the profile id, signed by a registered human publisher, and checks it against Tile 18: the IRIs must hash to exactly the values Tile 18 already holds.

A manifest grants nothing. Publishing one does not install, authorize, or activate anything.

Design rules (already decided; do not reopen them):

- Code is not a legal custodian. The human or company is the principal. The agent is an authorized user, a control system. The agent asks and the human decides.
- Every record in this series is **only a record**. It grants no permission, is never an approval, and never stands in for a human gate.
- No verdict: no `overall`, `total`, `average`, `pass`, `passed`, `verdict`, `approved`, `accepted`, `settled`, or `decision` field or word in stored data, view types, or CLI output (023 rule). Counts are fine; scores are never combined.
- Never store or print a private key or seed. The harness reads a human's private key file only to sign, from the CLI the human runs on their own machine (030 `load_signing_key_file`).
- Records live in `.s3a` files in Tile 23 `document_store` via `s3a_engine::document` with `DOC_KIND_JSON`. No sidecar JSON as the store of record. No new tile type. No change to `AgentRegistryRecord`, `DocumentRecordHeader`, any record layout, or any stored format from 014/021/022/023/030 or earlier NA prompts.

## Where it is stored (no new tile)

| Stream | File | Key for entry `seq` |
|---|---|---|
| manifest versions | `<root>/agents/<Name>.s3a` | `s3a-harness/agent/manifest/<seq>.v1.json` |

### Stream conventions (same as 022/023/030)

Every new stream: contiguous `seq` from 0, zero-padded to 6 digits in the key, refuse past `999999`; `prev_sha256` = SHA-256 of the previous entry's **stored bytes**, computed by the harness (`null` for seq 0); entries are written once and never overwritten or deleted; the latest record per key wins in the engine, so verification must check `seq` is exactly `0..n`. Put prefixes, schema strings, versions, and key builders in one place as `pub const` / `pub fn`. Verify on every read and before every write, and fail closed: bad key shape, a `seq` gap, bad JSON/schema/version, `seq`/key mismatch, `agent_name`/`agent_id` not this file's, or a `prev_sha256` mismatch is an `Err` (CLI: non-zero exit, and print none of the stored text). Every write calls `ensure_agent_file_writable(<path>)` first (also for non-agent `.s3a` files, as 030 does for `humans/registry.s3a`; do not change that function). A file the stream needs is created with the engine's existing file-creation API the way `human_keys.rs` `add_human_key` does; never hand-roll tile bytes. Single writer is assumed, as in 021–030; no locking. Signatures follow 030: a plain-text message built by one `pub fn …_message(...) -> Vec<u8>` (UTF-8, `\n` line endings, trailing `\n`), verified with the entry's own `public_key_hex`, key status from `load_human_keys` (`verified` / `key_revoked` / `key_not_registered`), and no CLI flag that accepts a hash or a signature.

## Stored format

```json
{
  "schema": "s3a.agent.manifest",
  "version": 1,
  "agent_name": "<file stem>",
  "agent_id": "0x…",
  "seq": 0,
  "prev_sha256": null,
  "profile_id": "<one of known_profile_ids()>",
  "xapi_profile_iri": null,
  "owl_ontology_iri": null,
  "declared_capabilities": ["…"],
  "records_financial_data": false,
  "charter_sha256": "<hex of the stored charter bytes, or null when no charter>",
  "publisher_human_id": "…",
  "public_key_hex": "<64 lowercase hex>",
  "registry_key_seq": 0,
  "signature_hex": "<128 lowercase hex>",
  "written_at_ms": 0
}
```

Signed message (`pub fn agent_manifest_message(...)`): header `s3a.agent.manifest.v1`, then `agent_name=`, `agent_id=`, `seq=`, `prev_sha256=`, `profile_id=`, `xapi_profile_iri=` (the IRI or `null`), `owl_ontology_iri=`, `declared_capabilities_sha256=` (SHA-256 of the list one per line with trailing `\n`), `records_financial_data=`, `charter_sha256=`, `publisher_human_id=`, `public_key_hex=`.

Rules (refuse and write nothing on any violation):

- `profile_id` comes from `--profile <id>` and must parse with `parse_profile_id` (no default, no alias). `declared_capabilities` and `records_financial_data` are **copied from `profile_for(id)`** at write time, never from input. If `records_financial_data()` is true for the chosen profile, refuse (S3A records nothing financial).
- `xapi_profile_iri` / `owl_ontology_iri` come from `--xapi-profile-iri` / `--ontology`, or, when omitted, from the profile's defaults. Each must satisfy: `hash_iri(iri) == ` the Tile 18 field, or the IRI is `null` exactly when the Tile 18 field is 0. A mismatch is refused with a message that shows both hashes. This is how a manifest proves it matches the file it is in.
- The file header's add-on mask must equal `profile.addon_mask()` if the engine exposes a public read for it (look for one in `s3a_engine`; do not add one). If none exists, skip this check and say so in the log.
- IRIs: 1–2048 chars, absolute (`scheme:`), no whitespace or control characters.
- Publisher: active registry key, `--key` must derive it (030 rules).
- A `set` identical to the current version (all fields except `seq`, `prev_sha256`, signature fields, and `written_at_ms`) is refused.

## Goal

1. **Library API** in a new `crates/s3a-harness/src/agent_manifest.rs`, re-exported from `lib.rs`: `set_agent_manifest(root, name, profile_id, xapi_iri: Option<&str>, owl_iri: Option<&str>, publisher_human_id, signing_key) -> Result<AgentManifestEntry, StoreError>` and `load_agent_manifest(root, name) -> Result<AgentManifestView, StoreError>` (current + history + signature status + `matches_tile18: bool` recomputed on read + `charter_current: bool`). On read, a manifest whose IRIs no longer match Tile 18 is `Err` (Tile 18 is never rewritten, so a mismatch means tampering).
2. **CLI** under `agent`: `s3a-harness agent manifest set <Name> --profile <id> [--xapi-profile-iri <iri>] [--ontology <iri>] --human <HumanId> --key <path.key> [--root <dir>]` and `s3a-harness agent manifest show <Name> [--json] [--root <dir>]`. `show` with no manifest: `No manifest recorded for <Name>` exit 0. `show` ends with `A manifest describes the agent. Installing or listing it grants no permission.`
3. **Grants nothing.** Tile 18 bytes and every other document unchanged.

## Out of scope (do not build)

- Installing an agent from a file (NA-08); a marketplace server, listing API, or network call
- Storing the profile id in Tile 18 or changing `init_named_agent_file`
- Resolving or fetching the IRIs; validating ontology content
- Prices, licenses, payment, ratings
- Any file under "Coordination with Dave's work" unless allowed above; any change to `s3a-core` or `s3a-engine` source, `AgentRegistryRecord`, `DocumentRecordHeader`, or an earlier stored format
- Any new tile type; sidecar files as the store of record; demo or example data in production code
- Fixing the pre-existing failures
- Installing Harness CI, Cargo GTM, ReadMe, or any other plugin. "Harness" here means the `s3a-harness` crate.

## Fail-first tests (commit these first)

Add `crates/s3a-harness/tests/agent_manifest_test.rs` and commit it **before** any implementation. Real temp dirs and agent files from `agent init` with: (A) `--profile scholar` (defaults); (B) `--profile scholar --xapi-profile-iri <test iri> --ontology <test iri>`; (C) a non-scholar id chosen from `known_profile_ids()` at runtime (Tile 18 hashes 0). Fixed seeds for `Ashley` and `Bob`. On current main these tests must fail. Record the failure.

Required cases:

1. **Round trip, defaults.** For (A), `manifest set --profile scholar` stores the profile's default IRIs; the test checks `hash_iri(stored iri)` equals the Tile 18 field it reads with `QuerySieve::query_agent_registry`; `declared_capabilities` equals `profile_for(parse_profile_id(Some("scholar")))…declared_capabilities()` (computed in the test through the public API, not a literal list); signature verifies against a message rebuilt in the test.
2. **Overrides.** For (B), `manifest set` without IRI flags is refused (the defaults do not hash to Tile 18); with the same override IRIs used at init it succeeds.
3. **Non-scholar.** For (C), IRIs are `null` and stored as JSON `null`; passing any IRI is refused because Tile 18 holds 0.
4. **Refusals write nothing:** unknown or missing `--profile`; a profile id differing from the one whose IRIs match (for example `--profile scholar` on (C) fails on the IRI check); an IRI with a space, a relative IRI, 2049 chars; unregistered publisher; key mismatch; an identical repeat.
5. **Tampering fails closed.** (a) overwrite manifest 0 changing only `owl_ontology_iri` to another valid IRI (Tile 18 mismatch and signature failure); (b) Bob's signature with Ashley's `public_key_hex`; (c) a gap. `manifest show` exits non-zero.
6. **Sealed fails closed, reads work.**
7. **Grants nothing.** Tile 18 bytes and all other documents unchanged; walk `src/`: only `agent_manifest.rs`, `lib.rs`, `main.rs` contain `agent_manifest`; `enforcement.rs`, `mcp.rs`, `tools.rs` none.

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

After all new tests pass, make each change below on its own, run `cargo test -p s3a-harness --test agent_manifest_test`, record pass/fail counts and the failing test names, then restore. Each mutation must be killed by **the case named here**, not only by some catch-all case; if only an unrelated case fails, strengthen the named case in a new commit. Do not edit the fail-first commit, and do not weaken a mutation. Do not commit mutation scripts or their output.

1. Skip the Tile 18 hash comparison. Case 2 must fail.
2. Store IRIs as `""` instead of `null` for zero hashes. Case 3 must fail.
3. Take `declared_capabilities` from input or a literal list. Case 1 must fail.
4. Default the profile to scholar when `--profile` is missing. Case 4 must fail.
5. Leave `owl_ontology_iri` out of the signed message. Case 5(a) or case 1 must fail.
6. Skip signature verification on read. Case 5(b) must fail.
7. Remove `ensure_agent_file_writable`. Case 6 must fail.
8. Call `load_agent_manifest` from `mcp.rs`. Case 7 must fail.

## Anti-fabrication (prompt 007 lesson)

Green CI can hide fabricated data. Every value the new CLI prints must come from the `.s3a` files (or files the human named) at those paths, with hashes computed from stored bytes. No example strings from this prompt, the README, or the tests may appear in production code: grep `crates/s3a-harness/src/` for the test IRIs, human ids, and seeds and report the result (the expected answer is zero matches in files you touched). The scholar default IRIs may appear only where they already are (`profile.rs` or the scholar pack), never copied into `agent_manifest.rs`. Do not claim in code, output, docs, or the log anything the tests do not show.

## Git and report

- `git fetch origin` and branch from the latest `origin/main`: `feat/na-07-agent-manifest` (use your final number if it changed). List the base SHA in the log.
- First commit: `crates/s3a-harness/tests/agent_manifest_test.rs` only (plus this prompt file at `prompts/named-agents/NA-07-agent-manifest.md`), with the fail-first output in the commit message or the log.
- Then the implementation commit(s). Allowed files: `crates/s3a-harness/src/agent_manifest.rs` (new), `src/lib.rs`, `src/main.rs`, `crates/s3a-harness/README.md` (short CLI section), and `prompts/LOG.md`. Anything else: stop and explain. Do not amend or rebase commits that were already pushed.
- Append a `prompts/LOG.md` entry at the bottom under `## NA-07-agent-manifest, YYYY-MM-DD HH:MM`. **Start from the `origin/main` copy** (`git checkout origin/main -- prompts/LOG.md` before you append) so you do not drop anyone's entries, and do not add or rewrite entries for Dave's prompts. Include: status, OS, base SHA, branch, commit SHAs, files changed, the fail-first result, each test command with pass/fail counts (pre-existing failures before and after), clippy and rustfmt results, each mutation with counts and failing test names, the anti-fabrication grep result, and **test changes: every existing test, fixture, or frozen vector you touched — the expected answer is none**.
- In the log, confirm: none of the files under "Coordination with Dave's work" were modified (`profile.rs` and `named_agent.rs` only called); Tile 18 and `init_named_agent_file` unchanged; whether the add-on mask check ran or was skipped and why.
- Push only the feature branch and open a PR against `main`. If `gh` is not authenticated (it is not on Ashley's machine), give the compare URL instead: `https://github.com/ashleycribb/s3a-storage/compare/main...feat/na-07-agent-manifest`. Do not merge; Ashley merges. Do not push to `main`, and do not tag.
