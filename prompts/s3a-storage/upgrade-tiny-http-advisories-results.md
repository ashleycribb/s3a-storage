# Results: Upgrade `tiny_http` to fix `RUSTSEC-2026-0729` and `RUSTSEC-2026-0730`

- **Date:** 2026-12-30 (UTC)
- **OS / toolchain:** Linux (`x86_64-unknown-linux-gnu`, Ubuntu 24.04; `RUSTUP_TOOLCHAIN=stable-x86_64-unknown-linux-gnu`, `rustc 1.100.0`, `cargo 1.100.0`, `cargo-deny 0.22.3`).
- **Base SHA (`origin/main`):** `ab11a3e7ed05bbb86d4f38e9a2dfb1fbb89d3224` (`NA-12: registry-backed v2 sign-offs, durable nonces, and agent signoff CLI (#397)`). Note: the prompt was written against `4ac5ee9dd2fae3394e03edaad67eb77e9cff8ee8`; `ab11a3e` was the up-to-date `origin/main` and still pinned `tiny_http` `0.12.0`.
- **Branch:** `fix/upgrade-tiny-http-advisories`
- **Compare URL:** https://github.com/ashleycribb/s3a-storage/compare/main...fix/upgrade-tiny-http-advisories
- **Commits:**
  - `f1b902b` `test(lrs-server): add fail-first tiny_http >= 0.12.2 lockfile test`
  - `57dfcaa` `fix(deps): upgrade tiny_http to 0.12.2 for RUSTSEC-2026-0729 and RUSTSEC-2026-0730`
  - (this commit) `docs: record tiny_http upgrade verification results`

## Changed files
- `crates/s3a-lrs-server/tests/tiny_http_version.rs` (new)
- `prompts/s3a-storage/upgrade-tiny-http-advisories.md` (new)
- `prompts/s3a-storage/upgrade-tiny-http-advisories-results.md` (new)
- `crates/s3a-lrs-server/Cargo.toml` (`tiny_http = "0.12"` -> `"0.12.2"`)
- `crates/s3a-cli/Cargo.toml` (`tiny_http = "0.12"` -> `"0.12.2"`)
- `Cargo.lock` (only `tiny_http` changed: `0.12.0` -> `0.12.2`, checksum `389915df6413a2e74fb181895f933386023c71110878cd0825588928e64cdc82` -> `22826deb6e42ee87fd85d2a0a786edcfe5038beadc483f9ad4b5c51dba37e215`)

Not modified: `deny.toml`, `.github/`, `AGENTS.md`, `CLAUDE.md`, `prompts/LOG.md`, any existing tests or fixtures, or any `.rs` source file under `src/`. Default binding (`127.0.0.1`) and authentication logic in `crates/s3a-lrs-server/src/main.rs` are untouched.

## Test file SHA-256 (`crates/s3a-lrs-server/tests/tiny_http_version.rs`)
- Before upgrade (at `f1b902b`): `eac75b09e0920d1d27312072d3576d514e43f788eb528ce5bdba22a89d4f2e41`
- After upgrade (unchanged): `eac75b09e0920d1d27312072d3576d514e43f788eb528ce5bdba22a89d4f2e41`

## Fail-first results (on `f1b902b`, with `Cargo.lock` at `tiny_http 0.12.0`)
1. `cargo test --locked -p s3a-lrs-server --test tiny_http_version --no-fail-fast`:
   - `2 passed; 1 failed; 0 ignored`
   - Failed: `workspace_cargo_lock_pins_safe_tiny_http_version` (`Cargo.lock tiny_http check failed: vulnerable tiny_http version(s) in Cargo.lock (must be >= 0.12.2): 0.12.0`)
   - Passed: `version_parser_accepts_safe_and_rejects_vulnerable_versions`, `lockfile_parser_rejects_missing_and_mixed_vulnerable_entries`
2. `cargo-deny --locked check advisories` (`cargo-deny 0.22.3`):
   - `advisories FAILED` (exit 1)
   - Reported `RUSTSEC-2026-0729` (CRLF header injection) and `RUSTSEC-2026-0730` (`Transfer-Encoding` value ignored) on `tiny_http 0.12.0` (`(dev) s3a-cli v0.2.0`, `s3a-lrs-server v0.2.0`).

## Mutation check
1. Temporarily restored `Cargo.lock` from `origin/main` (`tiny_http 0.12.0`) and ran the compiled `tiny_http_version` test binary (`target/debug/build/s3a-lrs-server/39768940a2bee43c/out/tiny_http_version-39768940a2bee43c`):
   - `2 passed; 1 failed; 0 ignored`
   - Failed: `workspace_cargo_lock_pins_safe_tiny_http_version` (`vulnerable tiny_http version(s) in Cargo.lock (must be >= 0.12.2): 0.12.0`)
2. Restored `Cargo.lock` (`tiny_http 0.12.2`) via `git checkout -- Cargo.lock` and re-ran `cargo test --locked -p s3a-lrs-server --test tiny_http_version --no-fail-fast`:
   - `3 passed; 0 failed; 0 ignored`
3. Missing `tiny_http` entry check is covered by `lockfile_parser_rejects_missing_and_mixed_vulnerable_entries` (also covers mixed `0.12.2` + `0.12.0` and missing `version` field).

## Post-fix verification results
- `cargo-deny --locked check advisories`: **`advisories ok`** (exit 0). Note pre-existing warning: `warning[patched]` on ignored `RUSTSEC-2026-0620` (`curve25519-dalek v4.1.3` — not touched in this PR).
- `cargo-deny --locked check bans licenses sources`: **`bans ok, licenses ok, sources ok`** (exit 0).
- `cargo test --locked -p s3a-lrs-server --no-fail-fast`:
  - `unittests src/main.rs`: `25 passed; 0 failed; 0 ignored`
  - `tests/tiny_http_version.rs`: `3 passed; 0 failed; 0 ignored`
- `cargo test --locked -p s3a-cli --test cli_ops --test trace_export_cli_test --test gate_cli_tests --no-fail-fast`:
  - `cli_ops`: `6 passed; 0 failed; 0 ignored`
  - `gate_cli_tests`: `1 passed; 0 failed; 0 ignored`
  - `trace_export_cli_test`: `1 passed; 0 failed; 0 ignored`
- `cargo build --release --locked -p s3a-lrs-server`: succeeded (`tiny_http v0.12.2` compiled; **ran on Linux `x86_64-unknown-linux-gnu`**, not Windows — Windows was not available in this remote environment).
- `cargo fmt -p s3a-lrs-server --check`: clean (exit 0).
- `cargo clippy --locked -p s3a-lrs-server --all-targets --no-deps`: exit 0; **0 warnings** in `tests/tiny_http_version.rs`; pre-existing warnings in `s3a-lrs-server` (`src/main.rs` and other existing files): 8 warnings in bin target, 21 warnings (8 duplicates) in bin test target (not touched in this PR).

## Repository / diff checks
- `Cargo.lock` `name = "tiny_http"` entries: **1** entry (`version = "0.12.2"`, line 2893; no duplicate entries).
- Remaining `tiny_http` references:
  - `Cargo.lock` lines 2134, 2277 (deps of `s3a-cli`, `s3a-lrs-server`), 2893 (package entry `0.12.2`)
  - `crates/s3a-cli/Cargo.toml:63` (`tiny_http = "0.12.2"`)
  - `crates/s3a-lrs-server/Cargo.toml:23` (`tiny_http = "0.12.2"`)
  - `crates/s3a-cli/tests/{cli_ops,gate_cli_tests,trace_export_cli_test}.rs`
  - `crates/s3a-lrs-server/src/{batch_sync,gate_directory,learner_api,main}.rs`
  - `crates/s3a-lrs-server/tests/tiny_http_version.rs`
  - Historical prompt files under `prompts/`
- Example/demo/placeholder/todo/fixme grep over diff (`Cargo.lock`, both `Cargo.toml`, `tiny_http_version.rs`): `0 matches`.

## Scope of verification
These checks verify the locked dependency version (`0.12.2`), `cargo-deny` status (`advisories`, `bans`, `licenses`, `sources`), formatting, clippy exit status, release compilation on Linux, and existing `s3a-lrs-server` / `s3a-cli` tests. They do **not** claim to prove whether the server was or was not exploitable before the upgrade.
