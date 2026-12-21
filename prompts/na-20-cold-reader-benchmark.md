# NA-20 — cold-reader point-lookup benchmark (queued Dec 17, 2026)

Numbered and queued by Ashley Dec 17, 2026, behind NA-19.
Origin: a CIO article (probably a vendor/ad piece — treat its
numbers as a thesis to test, not as facts) arguing ephemeral
agents cannot rely on a warm buffer cache, so storage itself
must let a fresh node read any block directly, sub-millisecond,
attach to live data without copying, and scale back to zero.
Ashley's read: with Edge tiles and slabs, S3A may already be
that shape — "we might be better." This job turns that claim
into a number. Success is honest numbers, not hitting
sub-millisecond. Queued, not run — runs on Ashley's go-ahead,
in series order (NA-16, NA-17, NA-18, NA-19, then this;
NA-11–13 still wait on Dave's renames).

## Where each section came from

| Prompt section | Source |
|---|---|
| Cold reader, no warm cache, attach without copying, scale to zero | CIO article excerpt Ashley pasted Dec 17, 2026 (vendor thesis, unverified) |
| Claim audit: no Bloom filters, no latency receipt yet | Muse audit Dec 17: Navigator has descriptor zonemap stats (DuckDB lessons, same day), selective slab extract, integrity chain — no benchmark exists |
| Descriptor/zonemap skip, selective extract, seal verify | Navigator Dec 15–17: `--json` descriptors + stats, QIC-style `--extract key:`, packed-seal verification |
| Series rules, fail-first, LOG, compare URL | Standing named-agents rules (`~/AGENTS.md`, NA-10 feedback) |
| Push authorization | Ashley Dec 17, 2026: Antigravity may push `feat/na-*` branches only, never main, never merge, never force-push |

---

# PROMPT (paste-ready; run on Ashley's go-ahead, after NA-19 merges)

PUSH AUTHORIZATION (Ashley, Dec 17, 2026): You may push the
`feat/na-20-cold-reader-benchmark` branch to origin so Ashley
gets a compare URL. You may NOT push to main, merge, or
force-push. Ashley merges. Report branch name, head commit,
test receipt, and compare URL when done.

You are building a cold-reader point-lookup benchmark for S3A:
how long does a brand-new process take to open an archive,
skip slabs by descriptor/zonemap, extract only the slab(s) it
needs, verify integrity, and return one record by key/DOI —
with no warm cache, no replica, no copy? The benchmark harness
and its receipts are the deliverable. The number is whatever
it is: report it, do not tune the harness to flatter it, and
make no pitch claim in code or docs beyond what was measured,
on the stated machine, by the stated method.

## Scope (do not widen)

- Mechanism: **code**. No model calls. Token budget = 0.
- Repo: `ashleycribb/s3a-storage`, branch from `origin/main`:
  `feat/na-20-cold-reader-benchmark`. Save this prompt to
  `prompts/na-20-cold-reader-benchmark.md` in the repo. If
  the reader APIs you need live in the Navigator/pack crates
  instead, stop and flag where the harness belongs rather
  than duplicating a reader — do not guess around the fence.
- Stay out of Dave's files. Benchmark code is new-module
  only; if measuring honestly requires touching Dave's
  manifest/seal/reader code, stop and flag it in the log.
- Zero new dependencies by default — timing, percentiles,
  and archive generation are stdlib work. Any new dependency
  (including a SQLite baseline binding, below) is named in
  `prompts/LOG.md` and the PR description, even if already
  in the workspace, with the reason zero-dep could not do it.
- No format changes. This job measures the format as it
  stands (stride, packed-slots 0x0040, seal v1/v2, and
  alternating manifest slots if NA-19 has landed). If the
  numbers expose a format weakness, name it in the log as a
  finding — fixing it is a later prompt, not this job.
- Consent-withheld records stay withheld under benchmark:
  a lookup for a withheld key returns withheld/not-found
  exactly as the reader does today, and timing output never
  leaks withheld content or counts beyond what descriptors
  already state.

## What to measure

Each trial is a **cold process**: spawn fresh, then time each
stage separately and end-to-end:

1. Process start → archive open (header/magic validated).
2. Descriptor/zonemap read → candidate slabs selected
   (slabs skipped vs slabs touched, both counted).
3. Selective slab extract for the target record.
4. Integrity verification (seal chain / payload hash) —
   timed as its own stage, and also reported end-to-end
   with verification included; a no-verify variant may be
   reported only if labeled as such, never as the headline.
5. Record returned by key and by DOI (both lookup paths).

Report per configuration: **median, p90, p99**, min/max,
trial count (the denominator, always), bytes read from the
archive vs archive size (the attach-without-copying number),
and slabs touched vs total slabs. No averages alone; no
percentile without its denominator.

Vary, one axis at a time:

- **Archive size**: at least three scales (e.g. ~10², ~10⁴,
  ~10⁵ records or the largest fixture generation allows —
  state what was actually generated, logical size in the
  log). Generated fixtures are the smallest set covering
  each scale; do not commit large archives — generate at
  runtime from a seed, deterministically.
- **Lookup position**: first / middle / last record, plus a
  miss (key absent) — the miss is where zonemap skipping
  earns or loses its keep.
- **Layout**: stride vs packed-slots, sealed vs unsealed,
  where the writer supports both.
- **Access path**: (a) local file; (b) range-read
  simulation — a reader wrapper that serves only requested
  byte ranges and counts requests + bytes, standing in for
  object storage. Label it simulation in every output; it
  measures request count and bytes, not network latency,
  and docs must say so. No real cloud calls.

## Cache-state honesty (the whole point — do not fudge)

- "Cold process" and "cold OS page cache" are different
  claims. State which one each number is.
- Dropping the OS cache (`drop_caches`, purge, etc.) may
  not be permitted in the run environment. If it is not,
  say so, use the strongest method available (fresh process
  per trial, archive generated/written then read after
  other work, direct I/O if the platform allows), and label
  results "cold process, warm-or-unknown OS cache." Never
  label a number cold-cache that was not.
- Warm numbers may be reported as a separate, labeled
  configuration (same process, repeated lookup) — that is
  the buffer-cache world the article says agents don't get,
  and the contrast is the finding.
- Record machine, OS, filesystem, storage type if known,
  build profile (release required for headline numbers;
  debug numbers, if shown, labeled), and toolchain version
  in every receipt. Numbers without a machine are anecdotes.

## Baselines (same data, same machine, same honesty)

1. **Full unpack**: read/extract the whole archive, then
   find the record — the copying world.
2. **JSONL scan**: same records as JSON lines, linear scan
   for the key — the no-format world.
3. **SQLite point lookup** on an indexed table of the same
   records — the incumbent. Only if it can be done without
   a new dependency, or with one named-and-justified
   exception per the scope rule; if neither, state in the
   log that SQLite was skipped and why. A skipped baseline
   stated honestly beats a smuggled dependency.

Baselines get the same percentile/denominator/cache-state
treatment. If a baseline beats S3A on a configuration, the
receipt says so in the same size type.

## Tests (fail-first, unedited after the fail-first commit)

- Harness correctness before speed: lookup returns the exact
  record seeded (key and DOI paths), miss returns not-found,
  withheld key returns withheld, tampered archive fails
  verification in the timed path (a fast wrong answer is a
  failed trial, counted and reported, never dropped).
- Percentile math tested on known distributions; denominator
  present in every emitted summary (assert it).
- Range-read wrapper tested: requests/bytes counted match
  the ranges actually served; a full-file read through it
  is detectable and fails the selective-read assertion.
- Deterministic fixture generation: same seed, same archive
  bytes (hash asserted), so receipts are reproducible.
- Mutation checks: skipping integrity verification, and
  reading all slabs instead of zonemap-selected ones, must
  each fail a test or visibly change a reported counter
  (bytes read / slabs touched). Report mutations run and
  killed.
- Fixtures/vectors are the smallest set covering each case;
  state logical size in the log. Walk directories at runtime
  for module/constant lists; never hardcode a guessed
  filename list.

## Output

- A versioned machine-readable receipt (JSON) per run:
  schema name + version, machine/OS/toolchain, cache-state
  method, configurations, percentiles with denominators,
  bytes/slabs counters, baseline results, failed-trial
  counts. Plus a human-readable summary table generated
  from the same data — never hand-edited numbers.
- Docs state the method and the limits next to the numbers:
  simulation ≠ object storage, cold process ≠ cold cache,
  one machine ≠ every machine, sub-millisecond is the
  article's bar, not a claim S3A makes until a receipt on
  stated hardware earns it.

## Log and PR (NA-10 rules, non-negotiable)

- `prompts/LOG.md`: scope, test changes (every edit after
  the fail-first commit, with reason — "amended once" is not
  enough), new dependencies named, flagged deviations, push
  status and PR number kept accurate after pushing.
- PR description: scope, test changes, flagged deviations,
  and the headline table with denominators and cache-state
  method. Compare URL in the receipt (`gh` is
  unauthenticated).
- Receipt to Ashley: branch, head commit, fail-first commit,
  test counts, mutation results, compare URL, the headline
  numbers with their method, and every place the design
  above did not survive contact with the code — including
  if the honest number is nowhere near sub-millisecond.
