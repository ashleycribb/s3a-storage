# NA-16 — Agent certification: pre-flight logic test long before use

You are working in ashleycribb/s3a-storage. NA-01–NA-10 and NA-15 are
merged (main head at drafting: 23284e1). NA-11–NA-13 wait on Dave's
renames; NA-14 is the grobid-agent init. This prompt's queue position is
Ashley's call — it touches none of Dave's files, so it can run ahead like
NA-15 did. Read the NA-04 (contract), NA-05 (certificate), NA-06 (clearing
report), NA-03 (signed limits), 021 (charter / job manual), and 023
(rubrics / assessments) prompts and code before starting.

## Why — the ISO 9001 framing (Ashley, Dec 13, 2026)

A company under ISO 9001 has to have its job manuals out: documented
procedures, document control, process validation before production,
records of conformity, internal audit, corrective action, management
review. Say what you do, do what you say, prove it. The named-agent
system is the same shape:

- Job manual in the signed charter (021) = documented procedure under
  document control.
- Signed limits (NA-03) = the scope the procedure is approved for.
- Contract (NA-04) = work order issued under the quality system.
- Certificate (NA-05) = record of conformity for the job.
- Rubric assessment (023) = internal audit, no verdict.
- Clearing report + human decision (NA-06) = management review.

The missing piece is process validation — and Ashley's Dec 13 timing
correction: it happens long before a researcher uses the agent, the
way ISO certification happens long before any specific job. Two layers:

### Layer 1 — Certification (long before use)

The agent is built, its manual written and signed, internal checks run,
trial jobs assessed against the rubric, and the independent verifier
(NA-10's `s3a-agentfile-verify`, no shared code with the harness — the
registrar role) audits the agent file against the written spec. A human
then certifies the agent for a stated scope: these task types, these
verbs and tools, these limits. The logic test of manual against task
class lives here, at full strength:

1. **The standard.** Certification checks against a versioned task map
   supplied as data, not hardcoded into the harness (the harness stays
   domain-neutral; the map is the standard for one domain). First
   instance: the Research Task Map v0.1 (Dec 13, 2026; 43 tasks, 8
   agents mapped, candidate content for tiles 16–17 — nothing sealed
   without Ashley's yes). A scope statement names **task IDs from the
   map and the map version**. A task ID not on that version of the map
   is a certification failure, never improvised at job time.
2. **Coverage.** Every verb and tool the certified scope requires is
   defined in the job manual and permitted by the signed limits and the
   Tile 18 masks. A scope step the manual does not define is a gap,
   named in the result.
3. **Rubric traceability.** Every rubric criterion traces to a section
   of the manual and to a task on the map. Grading an agent on an
   expectation the manual never stated is a certification failure.
4. **Consistency.** Within the certified scope, the manual's rules do
   not contradict each other, and required inputs/outputs are declared
   and match the map's `has_input` / `has_output` for those tasks.
5. **Cheapest sufficient mechanism (token economy, Ashley Dec 13).**
   Every task on the map carries its cheapest sufficient mechanism —
   `code` (zero tokens), `judgment` (input tokens only, the Litmus /
   Decisions API pattern), `generation` (full text production), or
   `human` (no agent mechanism at any price). Across the 43-task map:
   15 code, 9 judgment, 3 generation, 16 human. The scope statement
   carries a token budget, and the logic test checks the manual's
   mechanism per task against the map: an agent that generates where
   judgment suffices, or judges where code suffices, fails certification
   on cost, the same way unstated rubric criteria fail it on
   traceability. A human-mechanism task inside an agent's certified
   scope fails outright. Token use is logged per step in the trace as
   cost provenance, so inspection can compare budgeted against spent.
6. **Fail closed.** A failed certification check means the agent is not
   certified. The failure is recorded — what was missing or
   contradictory — the manual is fixed, and the check re-runs. The
   failed attempt stays on the record: corrective action trail,
   ISO-style. No silent retry.
7. **Certification record.** Pass or fail, the check produces a record:
   checks run, gaps found, manual version / hash tested, map version,
   certified scope (task IDs), token budget, certifying human.
   Surveillance: manual or limits changes, a new map version, or
   assessment drift trigger re-certification — the certificate is not
   forever.

### Layer 2 — Job-time scope check (at use)

When a researcher brings a task, contract signing (NA-04) runs the light
check: does this task resolve to a task ID inside the agent's certified
scope, against the map version it was certified under? Inside → contract
signs, job runs, certificate (NA-05) and rubric inspection follow,
clearing report (NA-06) compares contract, certificate, and trace, human
decides. Outside scope → no contract; the task goes back through Layer 1
(manual extension + re-certification), never handled by quietly
stretching the manual at job time.

Methodological misalignment is therefore caught where ISO catches it:
in certification, before deployment — not discovered in the certificate
after a researcher's job. (Whether Methodological Misalignment also
leaves the hallucination taxonomy for a separate error class is
Ashley's open call, Dec 13 — a human's bug is arguably not a
hallucination but an error the process catches and repairs; this
design works either way, since detection, recording, and the human
gate are unchanged.) This is also Baek's freeze rule in quality-system
form: Phase 1 builds and certifies the tool; Phase 2 researchers use the
frozen, certified version.

Every record still grants no permission; certification authorizes
nothing by itself — the human signatures do.

## Series rules (unchanged)

- Save this prompt as `prompts/named-agents/NA-16-preflight-logic-test.md`.
- Branch `feat/na-16-preflight-logic-test` from latest `origin/main`.
- Failing tests first, in their own commit. Then implementation. Then
  clippy/fmt. Then the LOG entry.
- Mutation checks before the LOG entry; record each one and its result.
  Required mutations: make the pre-flight always pass — a test with a
  manual missing a required verb must fail; and disable the mechanism
  check — a test with generation declared for a judgment task must fail.
- `gh` is not authenticated: end with the compare URL, not a PR. Nobody
  merges but Ashley. Local commits only until Ashley says push.
- Stay out of Dave's files (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`,
  `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`,
  `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`,
  `proxy.rs`, `runtime.rs`, `config.rs`, `registry`/`scholar`/`core`/`engine`
  crates). New module plus small `lib.rs` / `main.rs` / `README` edits,
  the NA-08/NA-09 pattern.
- Conformance vectors are frozen: zero changes under
  `conformance/named-agent-v1/` and `conformance/named-agent-v2/`,
  verified by `git diff` in the log. Pre-flight is harness behavior, not
  file format; test fixtures are unit fixtures, smallest set that covers
  each check.

## Process rules (Ashley's Dec 11 feedback — all mandatory)

- Fail-first tests stay unedited. Any edit after the fail-first commit is
  listed in `prompts/LOG.md` under "Test changes" — every edit, with its
  reason.
- Keep `prompts/LOG.md` accurate after pushing: update push status and
  PR number once they exist.
- PR description (or paste-ready text with the compare URL): scope, test
  changes, flagged deviations.
- Name every new dependency, even ones already in the workspace.
- Watch repo size: smallest fixture set that covers each case; state
  logical size in the log if fixtures are added.
- Walk directories at runtime for module/constant lists in tests; never
  hardcode a guessed filename list.

## Done means

- Fail-first commit fails for the stated reasons (no certification check
  exists; an agent whose manual is missing a required verb currently
  reaches contract signing cleanly).
- Final state green: certification check catches missing verb/tool,
  unpermitted tool, untraceable rubric criterion, contradictory
  rules, a task ID absent from the stated map version, a
  human-mechanism task in agent scope, and a mechanism more expensive
  than the map's cheapest sufficient one (generation for a judgment
  task, judgment for a code task); a fitting manual certifies for its
  stated scope with its token budget on the record; failed
  certification blocks deployment and leaves a record; fixed manual
  re-tests and certifies, with the failed attempt still on record;
  job-time scope check refuses an out-of-scope task at contract signing
  and routes it back to certification.
- Mutation checks all killed, including always-pass.
- `git diff` shows zero changes under both conformance directories.
- `clippy -D warnings` and `rustfmt` clean; no existing tests changed
  except the test changes listed in the log.
- LOG entry complete: test changes with reasons, deviations flagged,
  dependencies named, compare URL.
