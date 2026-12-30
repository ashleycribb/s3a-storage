Upgrade tiny_http to fix RUSTSEC-2026-0729 and RUSTSEC-2026-0730
Start
Work in ashleycribb/s3a-storage (local clone C:\Users\Ashley\Downloads\s3a). Read AGENTS.md first.
One Antigravity job at a time. If any other prompt, yours or Dave's, is running, do not start this one.
Check git status and preserve any local changes. Fetch origin and branch from up-to-date origin/main as fix/upgrade-tiny-http-advisories.
This prompt is based on 4ac5ee9dd2fae3394e03edaad67eb77e9cff8ee8. Re-read the current files and adapt to later changes. If main already fixes both advisories, stop and report the commit.
Problem
On 4ac5ee9, the cargo-deny advisories check on main failed because Cargo.lock pins tiny_http 0.12.0.

RUSTSEC-2026-0729: HTTP header injection because the library accepts carriage return and line feed bytes in header values.
RUSTSEC-2026-0730: HTTP request handling ignores the value of Transfer-Encoding, which can allow request smuggling behind a proxy.
CI run: https://github.com/ashleycribb/s3a-storage/actions/runs/52541816666
s3a-lrs-server uses tiny_http as a runtime dependency. s3a-cli uses it only as a development dependency. Both declare tiny_http = "0.12".
Both advisories are fixed in tiny_http 0.12.2, which is published on crates.io.
Fail-first check
Add a new integration test, crates/s3a-lrs-server/tests/tiny_http_version.rs, that reads the workspace Cargo.lock and fails if any locked tiny_http version is below 0.12.2. Do not add a new dependency just to read the lockfile. Use paths relative to CARGO_MANIFEST_DIR so the test works on Windows.
Commit this test and a copy of this prompt first. Run the test and cargo deny --locked check advisories (or the equivalent supported by your cargo-deny version), and record both failures.
Include a positive control in the same test module proving the version parser accepts 0.12.2 and later versions and rejects 0.12.0 and 0.12.1. Make sure the test fails if tiny_http is not found at all.
Fix
Update tiny_http to 0.12.2 or a later compatible 0.12 release, for example cargo update -p tiny_http --precise 0.12.2.
Change the declared dependency in crates/s3a-lrs-server/Cargo.toml and the development dependency in crates/s3a-cli/Cargo.toml to "0.12.2" so older vulnerable versions cannot be selected again.
Change only what this upgrade requires. If the upgrade needs unrelated dependency changes or changes under other crates, stop and report them before making those changes.
Do not add anything to [advisories].ignore in deny.toml. Do not edit .github/, AGENTS.md, CLAUDE.md, shared prompts/LOG.md, or existing tests and fixtures.
If the upgraded library breaks an existing test, report the failure instead of weakening or deleting the test.
Preserve the server's default binding to 127.0.0.1 and its authentication behavior.
Mutation check
Separately restore the old tiny_http 0.12.0 lockfile temporarily and confirm the new dependency test fails. Restore the upgrade afterward and confirm the test passes.
Confirm the test would fail if the lockfile contained no tiny_http entry, preferably through the parser's unit-style checks.
Record the exact tests that failed. Do not leave the old version restored.
Verification and report
cargo deny check advisories and cargo deny check bans licenses sources with current advisory data.
cargo test --locked -p s3a-lrs-server --no-fail-fast
cargo test --locked -p s3a-cli --test cli_ops --test trace_export_cli_test --test gate_cli_tests --no-fail-fast
cargo build --release --locked -p s3a-lrs-server on Windows.
cargo fmt -p s3a-lrs-server --check
cargo clippy --locked -p s3a-lrs-server --all-targets --no-deps
Search the diff for example or demo strings, and grep the repository for any remaining tiny_http references or duplicated lock entries. Report the results.
Report only what each command actually verified. Do not claim that these tests prove the server was or was not exploitable before the upgrade.
Report any pre-existing failures separately and do not fix them in this change.
Save this prompt as prompts/s3a-storage/upgrade-tiny-http-advisories.md and test results in prompts/s3a-storage/upgrade-tiny-http-advisories-results.md.

Merge current origin/main into the branch before finishing and rerun the checks. Push the branch and report the base SHA, commits, changed files, test hashes, exact test results, and a GitHub compare URL for opening a pull request against main. Do not merge, do not push to main, and do not force-push.
