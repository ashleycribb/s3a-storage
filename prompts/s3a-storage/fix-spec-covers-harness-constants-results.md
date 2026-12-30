# Results: Document the sign-off nonce constants in `docs/named-agent-file-v1.md`

- **Date:** 2026-12-30 (UTC)
- **OS / toolchain:** Linux (`x86_64-unknown-linux-gnu`, Ubuntu 24.04; `RUSTUP_TOOLCHAIN=stable-x86_64-unknown-linux-gnu`, `rustc 1.100.0`, `cargo 1.100.0`).
- **Base SHA (`origin/main`):** `9f8c4757770c60dec62948f667d7a869da0d308b` (`Add POST /v1/seals/match endpoint to s3a-gate for Brakets (#399)`). Note: the prompt was written against `89673940c19acfb9da3e391c9dd473ddc1a5bee4`; `9f8c475` was up-to-date `origin/main` and still failed on the same two undocumented constants (no additional undocumented constants found).
- **Branch:** `fix/spec-covers-harness-constants`
- **Compare URL:** https://github.com/ashleycribb/s3a-storage/compare/main...fix/spec-covers-harness-constants
- **Commits:**
  - `560c28e` `docs: save prompt for documenting sign-off nonce constants`
  - `a36c1ee` `docs: document NA-12 sign-off nonce log and constants in named-agent-file-v1`
  - (this commit) `docs: record spec_covers_harness_constants verification results`

## Changed files
- `docs/named-agent-file-v1.md` (added `signoff_nonces` to opening module list, added NA-12 amendment note after NA-15 note, noted `humans/signoff-nonces.s3a` and `humans/.signoff-nonces.lock` in §1, added `s3a.human.signoff-nonce` sentence in §3.1, added `## 25. Sign-off nonce log` before `## Appendix: constants`, and added `s3a.human.signoff-nonce` and `s3a-harness/human/signoff-nonce/` to the Appendix; preserved `Every record in a named agent file grants no permission.`)
- `prompts/s3a-storage/fix-spec-covers-harness-constants.md` (new)
- `prompts/s3a-storage/fix-spec-covers-harness-constants-results.md` (new)

Untouched: all Rust code, `Cargo.toml`, `Cargo.lock`, tests, fixtures, `conformance/`, `spec/`, `.github/`, `AGENTS.md`, `CLAUDE.md`, `prompts/LOG.md`, root `LOG.md`.

## Hashes
- `crates/s3a-agentfile-verify/tests/named_agent_v1_vectors.rs`:
  - Before: `2c3f48793071d2113ab2beeb01f04f44a14cf16fb964a5ed084f07f1413dc0e7`
  - After:  `2c3f48793071d2113ab2beeb01f04f44a14cf16fb964a5ed084f07f1413dc0e7` (unchanged)
- `docs/named-agent-file-v1.md` (committed fix `a36c1ee`, and after mutation restoration):
  - `526352abfd5b90d6a414d22a71c849b322378195cd3ad9082e7fe8d4048b2138`

## Fail-first check (on `9f8c475`, before any doc edit)
- Command: `cargo test --locked -p s3a-agentfile-verify --test named_agent_v1_vectors spec_covers_harness_constants --no-fail-fast` (Linux)
- Result: `0 passed; 1 failed; 0 ignored; 4 filtered out`
- Exact failure: `spec doc is missing constants: ["s3a-harness/human/signoff-nonce/", "s3a.human.signoff-nonce"] (found 37 constants)`

## Mutation checks (on `a36c1ee`, Linux)
1. Replace all 4 occurrences of `s3a.human.signoff-nonce` with `s3a.human.MUTATED-nonce`:
   - Exit 101; `0 passed; 1 failed; 0 ignored; 4 filtered out`
   - `spec doc is missing constants: ["s3a.human.signoff-nonce"] (found 37 constants)`
   - Restored cleanly.
2. Replace all 2 occurrences of `s3a-harness/human/signoff-nonce/` with `s3a-harness/human/MUTATED-nonce/`:
   - Exit 101; `0 passed; 1 failed; 0 ignored; 4 filtered out`
   - `spec doc is missing constants: ["s3a-harness/human/signoff-nonce/"] (found 37 constants)`
   - Restored cleanly.
3. Post-restore verification:
   - `git diff --exit-code docs/named-agent-file-v1.md`: exit 0
   - SHA-256 matched committed fix: `526352abfd5b90d6a414d22a71c849b322378195cd3ad9082e7fe8d4048b2138`
   - Rerun `spec_covers_harness_constants`: `1 passed; 0 failed; 0 ignored; 4 filtered out`

## Verification results (Linux `x86_64-unknown-linux-gnu`)
- `cargo test --locked -p s3a-agentfile-verify --test named_agent_v1_vectors --no-fail-fast`: **`5 passed; 0 failed; 0 ignored`**
- `cargo test --locked -p s3a-agentfile-verify --no-fail-fast`: **`5 passed; 0 failed; 0 ignored`** (lib 0, bin 0, `named_agent_v1_vectors` 5, doc-tests 0)
- `cargo test --locked -p s3a-harness --test harness_identity_047_no_alias_test --test mcp_tool_rename_044_no_alias_test --test registry_signoffs_test --no-fail-fast`:
  - `harness_identity_047_no_alias_test`: `1 passed; 0 failed; 0 ignored`
  - `mcp_tool_rename_044_no_alias_test`: `1 passed; 0 failed; 0 ignored`
  - `registry_signoffs_test`: `9 passed; 0 failed; 0 ignored`
- `cargo build --locked -p s3a-lrs-server -p s3a-sandbox -p s3a-cli -p s3a-harness`: exit 0
- `cargo test --workspace --no-fail-fast`:
  - Twice exited **137** while inside `s3a-cli/tests/stack_cli_tests.rs::test_stack_cli_up_records_pids_and_down_stops_them` (pre-existing behavior in this Linux container, unrelated to this docs-only change; not modified).
- `cargo test --workspace --exclude s3a-cli --no-fail-fast`: **`217 suites, 1280 passed, 1 failed, 4 ignored`**
  - Pre-existing/unrelated failure: `s3a-engine::crash_harness_kill::kill_child_at_random_points_keeps_committed_tiles` (same failure observed earlier on `4ac5ee9`; not modified).
- Additional `s3a-cli` integration tests run individually (Linux, all passed):
  - `tour_usability_tests`: `7 passed; 0 failed`
  - `trace_export_cli_test`: `1 passed; 0 failed`
  - `vault_key_seal_signing`: `11 passed; 0 failed`
  - `tdp_cli_test`: `1 passed; 0 failed`
  - `tour_html`: `4 passed; 0 failed`
  - `tour_tests`: `8 passed; 0 failed`
  - `verify_algorithms`: `3 passed; 0 failed`
  - `verify_exit`: `2 passed; 0 failed`
  - `verify_zero_crc_cli`: `2 passed; 0 failed`
- Windows check (`cargo test --workspace --exclude s3a-ledger --exclude s3a-trace --exclude s3a-runledger --exclude s3a-harness --exclude s3a-cli --no-fail-fast`): **not run** (this remote environment is Linux; `rust-ci` Windows job must confirm it).
- `cargo fmt --all --check`: clean (exit 0)
- `cargo clippy --workspace --all-targets`: exit 0 (pre-existing warnings only; 0 errors)
- `cargo clippy -p s3a-engine --lib --no-deps`: exit 0 (33 pre-existing warnings)
- `cargo test -p s3a-spec-vectors`:
  - lib: `32 passed; 0 failed`
  - `algorithm_registry`: `3 passed; 0 failed`
  - `conformance_suite`: `4 passed; 0 failed`
  - `display_layouts`: `7 passed; 0 failed`
  - `open_from_bytes`: `3 passed; 0 failed`
  - `seal_and_edge_accessors`: `5 passed; 0 failed`
  - `spec_fields_check`: `1 passed; 0 failed`
- `python3 spec/check-charter-sync.py` (read-only): `ok: charter-manifest.json is in sync with CHARTER.md, Blood specs, and fixtures`
- `git diff --check`: clean (exit 0)

## Notes
- `s3a-agentfile-verify` does **not** read `humans/signoff-nonces.s3a`, and §22 of `docs/named-agent-file-v1.md` is unchanged.
- No existing tests, fixtures, or constants were modified.
