# 049: lock concurrent writers before changing files and reject stale generations

Decision D-049 (proposed default used below): `ConcurrentTileWriter::create` may still overwrite an **unlocked** existing archive, as today, but only after locking it. The same lock ordering also covers `open_append`, which currently performs torn-tail recovery before locking.

Series: S3A P0 invariant fixes, 048–054, from the Lance vs S3A gap analysis. Step 2 of 7. Waits on: 048 is merged into main. Run only one Antigravity job at a time.

## Read first
- `prompts/README.md`, `prompts/LOG.md`. If prompt number 049 is already used by another prompt, stop and report it.
- [`crates/s3a-engine/src/concurrent_writer.rs:20-62`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/concurrent_writer.rs#L20-L62): `create` truncates through `TileWriter::create` before `acquire_lock`; `open_append` also opens first.
- [`crates/s3a-engine/src/concurrent_writer.rs:64-137`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/concurrent_writer.rs#L64-L137): mutating wrappers are `enable_addon`, `write_hyper_tile`, and `write_raw_hyper_tile`.
- [`crates/s3a-engine/src/lib.rs:855-966`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L855-L966): `TileWriter::create_with_uuid` opens with `.truncate(true)`; `init_created_file` truncates via `set_len(0)`.
- [`crates/s3a-engine/src/lib.rs:967-1120`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L967-L1120): `open_append_opened` truncates torn tails and cleans orphan temps; `try_lock_exclusive` uses fs2.
- [`crates/s3a-engine/src/lib.rs:684-706`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L684-L706), [`crates/s3a-engine/src/lib.rs:1162-1248`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L1162-L1248), [`crates/s3a-engine/src/lib.rs:1304-1351`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lib.rs#L1304-L1351): header resolution, `commit_header_slot`, and `write_tile_slot`.
- [`crates/s3a-engine/src/lrs_store.rs:1966-1975`](https://github.com/ashleycribb/s3a-storage/blob/9a0664b15855c66ff1f143510779dd7629a4eeb2/crates/s3a-engine/src/lrs_store.rs#L1966-L1975): `LrsStore::open_or_create` uses both constructors.

Line references are to `ashleycribb/s3a-storage` `main` at `9a0664b15855c66ff1f143510779dd7629a4eeb2`. After earlier prompts merge, locate the same code by function name.

## Base and branch
Fetch and branch from the latest `origin/main`: `git switch -c fix/049-lock-before-create-and-generation-cas origin/main`. Record the exact base SHA. Open **one PR for this one feature**, targeting **`main`**. Never base it on another PR's branch (no stacked PRs; Ashley squash-merges). Do not start the next prompt until this PR is merged. If the cited code on your base already changed materially, stop and report the difference.

## Why
A second `ConcurrentTileWriter::create` on a locked archive destroys the live archive and only then returns `WouldBlock`.

## Goal
- `ConcurrentTileWriter::create`: open read/write with `create(true)` and **no truncation**, acquire the exclusive fs2 lock on that same handle, and only then initialize the archive on that handle. Transfer the locked handle into `TileWriter`; do not release and reacquire it.
- `ConcurrentTileWriter::open_append`: acquire the same lock on the same handle before recovering a torn tail or cleaning orphan temps.
- Release the lock automatically on any constructor error and when the last cloned writer is dropped. Preserve existing `LrsStore` behavior.
- Map `WouldBlock` to `WouldBlock`. Map raw OS error **33 (`ERROR_LOCK_VIOLATION`)** only on Windows. Propagate all other errors.
- Add a public `CommitConflict { expected: u64, actual: u64 }` implementing `Debug`, `Display`, and `std::error::Error`, wrapped in `io::Error` so callers can downcast it.
- For every mutating `ConcurrentTileWriter` method, under its mutex and **before any write** (including `ensure_writable`, which can strip a seal), read the on-disk header through the held handle with `resolve_header_and_manifest`. If its generation differs from the writer's expected generation, return `CommitConflict`. If the on-disk file UUID differs, or the header is unreadable or invalid, refuse with a typed error. Refusal must leave all archive bytes unchanged. Restore the file cursor.
- Use checked arithmetic for generation increments in this path; overflow returns an error.
- Limit CAS enforcement to `ConcurrentTileWriter`, using a small internal `TileWriter` option if needed. Do not redesign plain `TileWriter`. The comparison relies on the OS lock; it is not a lock-free cross-process protocol.
- `TileWriter::try_lock_exclusive` currently returns success on wasm32. Report this as an observation only.

## Fail-first tests (commit these first)
Before changing production code, write the tests below in `crates/s3a-engine/tests/acceptance_049.rs`.
- `second_create_preserves_locked_archive`: Create a locked writer and write records. Attempt a second `ConcurrentTileWriter::create`; assert `WouldBlock`. Compare bytes through the first writer's `read_all_bytes`, then drop both and compare the file on disk. Repeat the competing create in a child process spawned from the current test executable.
- `open_append_locks_before_recovery`: Prove `open_append` acquires the lock before torn-tail recovery. Use a child process holding the lock and a file with an appended tail; if Windows mandatory locking prevents setting that up, add a separate internal test as well. The second opener returns `WouldBlock`, and neither the tail nor orphan compaction temp files are removed.
- `reopen_and_different_inputs`: Create a new archive, release it, and reopen with another writer. Write different records to two archives and assert each reopened archive contains exactly its own records.
- `stale_generation_commit_conflict`: For legacy dual-header archives and NA-19 archives (`TileWriter::create_with_manifest_slots`), change the on-disk committed header in the test, writing valid CRCs and advancing the active generation. Call `write_hyper_tile`, `write_raw_hyper_tile`, and `enable_addon`; assert `CommitConflict` with expected and actual generations and no byte changes. Assert a matching generation still commits.
- `parallel_clones_still_commit`: Cloned writers on several threads append different records; all succeed, generations are consecutive, and no false conflict occurs.

- Run them on the unchanged base and save the output. At least the tests covering the current defect must fail for the behavioral reason, not only because of a typo. If new typed APIs prevent compilation, first commit compiling tests that use existing public APIs to show the defect, and record any separate compilation failure honestly; do not count a compile error as proof by itself.
- Commit only this prompt (copied to `prompts/049-lock-before-create-and-generation-cas.md`) and the new test files, with the fail-first counts in the commit message. Record SHA-256 of every new test file. Do not edit these tests to make the implementation pass.

## Frozen (do not change; if needed, stop and flag it)
No change to the on-disk header format. Do not add a sidecar lock file without approval.
- All `conformance/**`, frozen spec vectors, existing fixtures, and unrelated tile formats.

## Rules
- **One feature only.** Rust only; no Python storage engine. Keep S3A core database-only; domain logic stays in packs.
- **Fail closed.** No fallbacks, invented defaults, silent coercion, or ignored errors that hide a failure.
- **Existing tests and fixtures:** do not edit existing tests, fixtures, or frozen vectors without Ashley's explicit approval. If one must change, flag the exact proposed diff and stop for approval.
- **Windows-safe:** tests run on Windows, Linux, and macOS. Build paths with `std::path`; use `tempfile` only where the crate already declares it, otherwise a unique `std::env::temp_dir()` directory with cleanup. Close writers and memory-mapped readers before replacing or deleting files on Windows.
- **Different input, different output:** every test that reads a file or archive must prove that different real input produces correspondingly different output. Keep this true for any additional tests.
- **Dependencies:** add none without stopping to ask.
- **Log:** the only permitted change to `prompts/LOG.md` is Antigravity appending its own single new entry at the end when reporting this run, as `prompts/README.md` requires. Never rewrite existing entries. Dave does not edit that file.
- Windows file locks can block access through another handle. Compare snapshots through the owning writer's `read_all_bytes()`, or close all handles first. Do not assume Unix signals or `fork`.

## Mutation checks (one at a time; restore after each)
| # | Mutation | Expected failing tests |
|---|---|---|
| M1 | Restore `TileWriter::create(path)` before locking in `create` | second_create_preserves_locked_archive |
| M2 | Restore recovery before locking in `open_append` | open_append_locks_before_recovery |
| M3 | Disable the generation comparison | stale_generation_commit_conflict |
| M4 | Move the generation check to after the tile is written | stale_generation_commit_conflict |

## Exact commands
```bash
cargo test -p s3a-engine --test acceptance_049 --no-fail-fast
cargo test -p s3a-engine --no-fail-fast
cargo fmt --all -- --check
cargo clippy -p s3a-engine --no-deps --all-targets -- -D warnings
```
Run the crate suites before and after the change. Run the same acceptance tests on Windows as well; if you cannot, write "Windows: not run".

## Report, LOG and PR
Include all of the following in the report and PR description:
1. Base SHA, branch, commits, and every changed file.
2. Exact `cargo test` commands with passed / failed / ignored counts: fail-first, after the fix, and full crate suites before and after. Name any failure and say whether it also failed on the base.
3. Mutation proof for M1 onward: the exact mutation, command, counts, and names of failing tests. A surviving mutation means the work is not done.
4. Every test file added or changed, with SHA-256 before and after implementation; explicitly say "none" for changed existing tests if none changed.
5. New dependencies (expected: none), Windows result, and unresolved observations. Missing evidence is **not run**, not passed.
6. Suggested append-only `prompts/LOG.md` entry, using the template below, filled with actual results. Antigravity appends that entry; Dave never edits `prompts/LOG.md`.

```text
## 049-lock-before-create-and-generation-cas, YYYY-MM-DD HH:MM
Status: done | partial | blocked
Commit: <short sha>
Changed: <files>
Tests: <exact cargo test commands and fail-first / after-fix / suite counts; test SHA-256s>
Notes: <base SHA; mutation results; added/changed test files; new dependencies; Windows result; decisions and observations>
```

Push only the feature branch and open the PR against `main`. Put any decision Ashley still needs to make at the very top of the PR. Write "Do not merge before Ashley reviews". Never push to `main`, force-push, merge, or tag.
