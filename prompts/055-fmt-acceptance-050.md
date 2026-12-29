# 055 — Format `acceptance_050.rs` so workspace `cargo fmt --all -- --check` passes

## Rules
- Branch from latest `origin/main` (`git fetch origin && git checkout -b chore/055-fmt-acceptance-050 origin/main`).
- Do **not** merge, do **not** push to `main`, do **not** force-push.
- Whitespace-only formatting change via `cargo fmt` on `crates/s3a-core/tests/acceptance_050.rs` (approved by Ashley). Do **not** change any test logic, assertions, fixtures, or frozen vectors, and do **not** touch any other code file.
- Save a copy of this prompt at `prompts/055-fmt-acceptance-050.md` and append one entry to `prompts/LOG.md`.

## Steps
1. Verify `origin/main` includes `#381` (`054`), then create branch `chore/055-fmt-acceptance-050` from `origin/main`.
2. Run `cargo fmt --all -- --check` first and record the exact files reported as unformatted.
3. Run `cargo fmt -p s3a-core -- tests/acceptance_050.rs` (or `rustfmt crates/s3a-core/tests/acceptance_050.rs`) and confirm `git diff -w` is completely empty (whitespace-only diff).
4. Run:
   - `cargo fmt --all -- --check` (must exit 0)
   - `cargo test -p s3a-core --test acceptance_050 --no-fail-fast` (must pass all tests)
5. Commit the prompt file, formatted `crates/s3a-core/tests/acceptance_050.rs`, and `prompts/LOG.md` entry, push `chore/055-fmt-acceptance-050`, and report:
   - base SHA, commit SHAs, changed files, `git diff -w` result (must be empty), `cargo fmt --all -- --check` exit code, `acceptance_050` test counts, and the PR creation link.
