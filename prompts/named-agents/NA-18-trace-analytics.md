# NA-18 — trace-analytics (queued Dec 14, 2026)

Numbered and queued by Ashley Dec 14, 2026, after NA-17. Origin:
DuckDB/AWS lesson Dec 14 — analytics over agent traces is
infrastructure inside the harness, not an export. Queued, not run —
runs on Ashley's go-ahead, in series order.

## PROMPT (paste-ready; run on Ashley's go-ahead)

You are implementing a read-only trace-analytics query layer in the
S3A harness: in-process exploratory queries over Tile 10 (human
decision ledger) and Tile 11 (AI step trace), so the improvement
loop's numbers can be asked of the trace directly instead of exported.

### Scope (do not widen)

- Mechanism: code. No model calls. Token budget = 0.
- New module only (e.g. `trace_analytics.rs` in `crates/s3a-harness`);
  small edits to `lib.rs`/`main.rs`/harness README permitted. Do not
  touch Dave's files (`mcp.rs`, `mcp_scholar.rs`, `tools.rs`,
  `store.rs`, `agent.rs`, `profile.rs`, `enforcement.rs`,
  `permissions.rs`, `named_agent.rs`, `viewer.rs`, `sandbox.rs`,
  `proxy.rs`, `runtime.rs`, `config.rs`, `registry`/`scholar`/`core`/`engine`
  crates) beyond reading their public APIs.
- Read-only: queries never write, seal, or mutate records. No new
  dependency without naming it in the log and PR description —
  DuckDB itself is a candidate only if justified against a
  zero-dependency implementation; default is zero-dependency.
- CLI surface: `agent trace query` (name may follow existing CLI
  conventions; state the final name in the log).

### Queries this job must answer

Per agent, per session, per task, and per time window, from Tile
10/11 records alone:

1. Rubric pass rate (assessments recorded, no verdict computed).
2. Tokens per job — median, mean, p90; measured vs estimated kept
   separate; input and output never merged.
3. Gate interventions per job (Tile 10 decisions linked by shared
   session UUID).
4. Loop iterations per job.
5. Adherence replay support: list steps matching a stated predicate
   (agent, verb, time window) with record IDs, so a policy replay
   (Dogwood-style) can be built on top later. This job does not
   implement a policy language.
6. Cost summary by agent/session where cost fields exist; where they
   do not, report absence — never estimate silently.

Every result names its denominator (records scanned, records
matched, time window) and the vault/record set it ran over. A query
over an empty or unsealed trace says so; it never reports zeros as
findings.

### Done means

- Each query above returns correct results on fixtures with known
  answers, including empty-trace and missing-field cases.
- Read-only proven: vault bytes identical before and after queries
  (hash check in tests).
- Denominators and absence reported as specified.
- Mutation check: breaking the session-UUID join, the
  measured/estimated separation, or the denominator reporting each
  fails a test.
- Plus standing series rules: branch `feat/na-18-trace-analytics` from
  latest `origin/main`; save this prompt as
  `prompts/named-agents/NA-18-trace-analytics.md`; failing tests first
  in their own commit and unedited after (any later test edit listed
  under "Test changes" in `prompts/LOG.md` with its reason); smallest
  fixture set covering each case, logical size stated in the log; name
  every new dependency; walk directories at runtime, never hardcode
  filename lists; PR description with scope, test changes, flagged
  deviations; end with the compare URL — nobody merges but Ashley.

### Improvement hook

The job certificate records: queries implemented, fixture coverage,
tokens spent (must be 0), and one worked example of each improvement-loop
metric computed from a real trace in the repo. Those numbers
feed the per-task improvement loop, and any framework revision cites
this certificate.
