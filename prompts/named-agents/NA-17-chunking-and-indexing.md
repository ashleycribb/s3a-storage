# NA-17 — chunking-and-indexing (queued Dec 14, 2026)

Numbered and queued by Ashley Dec 14, 2026, after NA-16. Compiled from
the research stack (framework entry + agent template + rubric) instead of
written from memory.

## PROMPT

You are implementing one task from the research task map:
**`chunking-and-indexing`** — chunking and indexing of normalized text
with provenance preserved. Map version: as recorded in
`research-task-map.md` at run time (Version 0.1 draft — Dec 13, 2026);
state it in your report.

### Scope (from the framework entry — do not widen)

- Mechanism: **code**. No model calls, no prompt template. Adding one
  later requires re-certification.
- Inputs: `normalized-text`, `extraction-record`
- Outputs: `chunk-index`
- Tools: `provenance-store` only; deny by default
- Human gate: no — but output is a suggestion-grade record until sealed
  through the normal gate; this job seals nothing.
- Script: `scripts/chunk.py`, provenance-preserving; every chunk carries
  its source ID.

### Agent template fields this job must satisfy

- Phase boundary: MUST NOT summarize, judge relevance, extract claims,
  or continue into screening/synthesis. Chunk and index only.
- Context engineering: chunking rule = segmentation that never severs a
  chunk from its source record; compaction rule = any later compaction
  must preserve chunk→source links (compaction destroying provenance is
  the known failure mode).
- Looping: none. Deterministic single pass; token budget = 0.
- xAPI verbs: emit `chunked`/`indexed` steps on Tile 11 with the shared
  session UUID; human decisions, if any, on Tile 10.
- Ontology: `chunk` and `chunk-index` classes as defined in the map;
  nothing sealed into tiles 16–17 by this job.
- Failure paths: unparseable input is flagged with its source ID and
  skipped, never silently dropped or repaired by guessing.
- Anti-patterns (Bad/Good): Bad — fixed-size chunks that cut a claim
  from its citation. Good — boundary-aware chunks carrying source ID,
  offsets, and parser version.

### Done means (framework rubric, verbatim)

1. No chunk severed from source.
2. Compaction preserves links.

Plus standing series rules: branch from latest `origin/main`; failing
tests first in their own commit and unedited after (any later test edit
listed under "Test changes" in `prompts/LOG.md` with its reason);
mutation check on the provenance link; smallest fixture set covering
each case, logical size stated in the log; name every new dependency;
walk directories at runtime, never hardcode filename lists; PR
description with scope, test changes, flagged deviations; end with the
compare URL — nobody merges but Ashley.

### Improvement hook

The job certificate records: chunks produced, chunks flagged, fixture
coverage, tokens spent (must be 0). Those numbers feed the per-task
improvement loop — rubric pass rate, tokens per job, gate interventions
— and any framework revision cites this certificate.
