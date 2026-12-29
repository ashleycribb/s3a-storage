Isolate the retention test's crash injection from parallel S3A tests
Start
Work in ashleycribb/s3a-storage (local clone C:\Users\Ashley\Downloads\s3a). Read AGENTS.md first.
One Antigravity job at a time. If any other prompt, yours or Dave's, is running, do not start this one.
Check git status and preserve any local changes. Fetch origin and branch from up-to-date origin/main as fix/isolate-retention-crash-injection.
This analysis is based on 4241e6b53a49280cc7d4373ef09cd96f26320ac1. Re-read the current files and adapt to later changes. If main already fixes this, stop and report the commit.
Problem
Parallel tests on main fail intermittently on both Windows and Linux. At 4241e6b, the Windows job failed:

concurrent_writer::tests::test_concurrent_tile_writer_parallel_threads
lrs_store::tests::test_document_store_crud_and_concurrency
Both received Interrupted: Crash simulated between tile write and header commit switch. The concurrent writer test also received After-gate output tile header CRC mismatch on disk. The same Windows job passed on the two preceding main commits. Source: https://github.com/ashleycribb/s3a-storage/actions/runs/52468260342

In crates/s3a-engine/src/lrs_store_retention_tests_051.rs, retention_mark_failure_emits_no_receipt sets the process-wide crate::compactor_gates::fault_injection::INJECT_CRASH_BEFORE_COMMIT. Its FAULT_TEST_LOCK only coordinates tests within that retention test module. Any concurrent writer in the same test process can consume the condition. TileWriter::write_tile_slot (crates/s3a-engine/src/lib.rs, around line 1545) and the batch writer (around line 1939) both read this flag. The entry for PR 385 in prompts/LOG.md already notes parallel --lib failures from this race.

The CRC mismatch is likely a consequence of that injected error, and this should be verified. write_tile_slot writes at the current file cursor, then verifies the tile at self.data_end(). Verification seeks to the end of the file. The injected error returns without committing, so data_end() does not advance. The next write on the same writer can then append at the end and read back the earlier, uncommitted tile during verification.

Goal
Limit the crash injection used by retention_mark_failure_emits_no_receipt to the archive or execution under that test, so concurrent writes by other tests to separate archives are unaffected.

Prefer a test-only scoped hook tied to the target archive's identity. If you use a thread-local hook, verify that every affected retention write happens on the same thread.
Search the whole repository for users of INJECT_CRASH_BEFORE_COMMIT. Preserve the behavior of the existing integration tests, including crates/s3a-engine/tests/checkpoint_compaction_gates.rs and any use in crates/s3a-engine/tests/acceptance_056.rs.
Keep the retention test's assertions: the retention operation returns an error, the statement is not marked expired, its content is unchanged, and no purge receipt is emitted.
Clear the scoped injection on success, error, and panic using a drop guard.
Keep the injection compiled only under cfg(test) or the fault-injection feature.
Changing crates/s3a-engine/src/lrs_store_retention_tests_051.rs to use the scoped hook is allowed only as needed to switch the injection mechanism. Flag that edit in the PR with the reason and before/after SHA-256 hashes. Do not edit any other existing tests or fixtures.
Do not make CI or the test suite serial, ignore or retry tests, weaken assertions, or disable CRC verification.
Keep this pull request to isolating the test injection. Write a deterministic check of the suspected CRC consequence and report the result. Also report whether any real (non-test) write error can leave the same file-cursor state. Do not change production write or recovery behavior in this PR; if you find such a production issue, describe it separately.
Fail-first tests
Add a new internal test module. Commit the new tests and a copy of this prompt before the fix, and verify the tests fail on the current behavior.
Make the regression deterministic with barriers or channels. Run any phase that uses the legacy process-wide flag inside a subprocess of the test binary, so the new test cannot interfere with other parallel tests. Use timeouts only to fail a hung test, not to create the timing.
Prove that, while crash injection for the retention scenario is active, a different thread writing to a separate archive succeeds and its archive reads back correctly, while the targeted retention operation still fails with Interrupted. Cover both single-tile and batch writes if the hook affects both.
Prove the scoped injection is cleared after a panic.
Because the current code has no scoped hook, the fail-first test may first demonstrate the interference through the existing global flag in an isolated subprocess. If the final test must call a new scoped API, design the first commit so the same test still applies after the fix where possible, for example by having the test and the retention test share the injection setup. If you must revise the new test, flag every revision with before/after SHA-256 hashes and explain why.
Use unique temporary paths built with std::path. Keep everything Windows-safe.
Mutation check
Temporarily restore the retention test to the process-wide flag and confirm the new isolation test fails. Restore the fix afterward and record the exact failing test.

Verification and report
cargo test -p s3a-engine --lib --no-fail-fast, repeated 20 times with default parallel test execution.
cargo test --workspace --exclude s3a-ledger --exclude s3a-trace --exclude s3a-runledger --exclude s3a-harness --exclude s3a-cli --no-fail-fast on Windows.
cargo test -p s3a-engine --no-fail-fast
cargo fmt -p s3a-engine --check
cargo clippy -p s3a-engine --lib --no-deps
Save this prompt as prompts/s3a-storage/isolate-retention-crash-injection.md. Record test results in prompts/s3a-storage/isolate-retention-crash-injection-results.md, avoiding edits to the shared prompts/LOG.md.

Merge current origin/main into the branch before finishing. Push the branch and report the base SHA, commits, changed files, test hashes, exact test results, and a GitHub compare URL for opening a pull request against main. Do not merge, do not push to main, and do not force-push.
