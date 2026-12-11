# NA-15 — Agent file conformance v2: bad_seal fail-closed, minimal vectors

You are working in `ashleycribb/s3a-storage`. NA-10 (agent file conformance)
merged as PR #309, squash commit `e229886`. This prompt is the follow-up from
the NA-10 review. Read `docs/named-agent-file-v1.md`,
`conformance/named-agent-v1/README.md`, and the NA-10 entry in
`prompts/LOG.md` before starting.

## Series rules (unchanged)

- Save this prompt as `prompts/named-agents/NA-15-conformance-v2-bad-seal.md`.
- Branch `feat/na-15-conformance-v2-bad-seal` from latest `origin/main`.
- Failing tests first, in their own commit. Then implementation. Then
  clippy/fmt. Then the LOG entry.
- Mutation checks before the LOG entry; record each one and its result.
- `gh` is not authenticated: end with the compare URL, not a PR. Nobody
  merges but Ashley.
- Stay out of Dave's files (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`,
  `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`, `permissions.rs`,
  `named_agent.rs`, `viewer.rs`, `sandbox.rs`, `proxy.rs`, `runtime.rs`,
  `config.rs`, registry/scholar/core/engine crates). This job touches the
  verifier crate, `conformance/`, `docs/`, the harness conformance test, and
  `prompts/LOG.md`. Harness source changes only if a test proves the harness
  disagrees with the verifier on the same bytes — and then flag it in the
  log, do not fix silently.

## The problem

The verifier is fail-open on seals. In `crates/s3a-agentfile-verify/src/lib.rs`
(the `sealed` fact, ~line 2326):

```rust
let sealed = verify_sealed_archive(&agent_path, None)
    .map(|r| r.is_sealed)
    .unwrap_or(false);
```

If seal verification errors, the verifier reports `sealed=false` and still
produces a report. The harness (`agent_summary.rs`, ~line 142) treats the
same error as a failure and propagates it. So the two implementations
disagree on the same bytes, and "never sealed" is indistinguishable from
"seal corrupt" — which is the tamper signal. No vector covers a corrupt or
unverifiable seal; only `good_sealed` exists.

Separately, the v1 vectors are 89.2 MB logical (88.5 MB of it agent files)
because every error case was derived from the fully populated agent. A
minimal agent is ~263 KB; `err_charter_bad_schema` is 2.62 MB carrying
streams it never exercises.

## Scope

1. **Fail closed on seals.** The verifier propagates a
   `verify_sealed_archive` error as a new error class, `bad_seal` — the
   ninth class, alongside `chain_broken`, `seq_gap`, `bad_schema`,
   `wrong_agent`, `bad_signature`, `pin_mismatch`, `tile18_mismatch`,
   `bad_key_shape`. It is archive-level, not a record signature; do not fold
   it into `bad_signature`. Update `docs/named-agent-file-v1.md`: add
   `bad_seal` to the class list and state the fail-closed seal rule (a seal
   that cannot be verified is an error, never `sealed=false`). The on-disk
   format does not change; note the amendment and its date in the spec.
2. **New vector set, v1 untouched.** Create `conformance/named-agent-v2/`
   with the full case set regenerated as minimal roots — each error case
   built from the smallest agent that still triggers its error, only the
   streams it exercises — plus one new case, `err_seal_corrupt` (sealed
   agent with a flipped byte in the sealed footer, so
   `verify_sealed_archive` errors). Keep one fully populated good case and
   `good_sealed` as the integration cases. Same manifest discipline as v1:
   SHA-256 + size per file, `expects.json` facts, generation steps in the
   v2 README a human could repeat. Target ≤ ~20 MB logical for the whole
   set; state the actual logical size in the log. **`conformance/named-agent-v1/`
   is frozen: zero changes, verified by `git diff` in the log.**
3. **Agreement test.** Both test suites (verifier + harness) run the v2 set
   and must agree on every case, including `err_seal_corrupt`: verifier
   reports `bad_seal`, harness errors. The v1 set keeps passing unchanged in
   both suites.
4. **LOG correction.** The NA-10 entry in `prompts/LOG.md` still says
   "local commits only (not pushed)". Correct it: pushed, PR #309,
   squash-merged as `e229886`. Then add the NA-15 entry per the rules below.

## Fail-first requirements (from the NA-10 review — all mandatory)

- **The `bad_seal` tests are written first and fail on the current code.**
  At the fail-first commit, the verifier test for `err_seal_corrupt` must
  fail because the current verifier returns an ok report with
  `sealed=false` instead of a `bad_seal` error. Log the actual failure.
- **Mutation check:** put the old `.unwrap_or(false)` back and a test has to
  fail. Restore the fix and show green again. This mutation is required in
  addition to the usual set (skip a chain check, skip a signature check,
  flip a vector byte, delete a schema string from the spec).
- **The spec-coverage test walks the module directory at runtime** instead
  of using a hardcoded filename list. No guessed module names anywhere in
  the tests.
- **Any classifier edit the fix forces gets listed under "Test changes"** in
  the LOG entry — every edit to a fail-first test after the fail-first
  commit, with its reason. (Expected example: the harness classifier
  learning the "sealed verification failed" message. List it; do not bury
  it.) "Amended once" is not enough.
- **v1 stays untouched** — see scope item 2. The log shows the empty diff.

## Process rules (from the NA-10 review)

- The PR description (or the paste-ready text handed to Ashley with the
  compare URL) summarizes scope, test changes, and flagged deviations.
- Name every new dependency, even ones already in the workspace. Expect
  none for this job; if one appears, it is named in the log and the PR text.
- Keep `prompts/LOG.md` accurate after pushing: update the NA-15 entry with
  push status and PR number once they exist.
- Smallest vector set that still covers each case; logical size stated.

## Done means

- Fail-first commit fails for the stated reason; final state green in both
  suites on v1 and v2.
- `err_seal_corrupt` rejected by both implementations, in agreement.
- Mutation checks all killed, including the `unwrap_or(false)` restore.
- `git diff` shows zero changes under `conformance/named-agent-v1/`.
- clippy `-D warnings` and rustfmt clean; no existing tests, fixtures, or
  frozen vectors changed except the test changes listed in the log.
- LOG entry complete: test changes with reasons, deviations flagged,
  dependencies named, v2 logical size, compare URL.
