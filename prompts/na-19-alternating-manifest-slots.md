# NA-19 — alternating manifest slots (queued Dec 17, 2026)

Numbered and queued by Ashley Dec 17, 2026, behind NA-18, as
lesson 5 of the DuckDB lessons made real
(`duckdb-lessons-for-s3a-dec17.md`). Lessons 1–4 landed in
Navigator the same day (format promise, --export, zonemap
stats, .s3atest conformance, extension governance). This one
is an s3a-storage format change, so it runs as a named-agent
prompt, not a Navigator iteration. Queued, not run — runs on
Ashley's go-ahead, in series order (NA-16, NA-17, NA-18, then
this; NA-11–13 still wait on Dave's renames).

## Where each section came from

| Prompt section | Source |
|---|---|
| Alternating slots, crash honesty | DuckDB WAL/checkpoint lesson 5 (Dec 17); Navigator torn-tail reporting (Dec 15–16) |
| Format promise constraints | `FORMAT-PROMISE.md` in s3a-navigator-shell (Dec 17): backward compat guaranteed, writer opt-in explicit |
| Series rules, fail-first, LOG, compare URL | Standing named-agents rules (`~/AGENTS.md`, NA-10 feedback) |
| Push authorization | Ashley Dec 17, 2026: Antigravity may push `feat/na-*` branches only, never main, never merge, never force-push |

---

# PROMPT (paste-ready; run on Ashley's go-ahead, after NA-18 merges)

PUSH AUTHORIZATION (Ashley, Dec 17, 2026): You may push the
`feat/na-19-alternating-manifest-slots` branch to origin so
Ashley gets a compare URL. You may NOT push to main, merge,
or force-push. Ashley merges. Report branch name, head
commit, test receipt, and compare URL when done.

You are implementing alternating manifest slots in s3a-storage:
crash honesty for append-and-seal, borrowed from DuckDB's
WAL/checkpoint shape (alternating headers, commit = one atomic
write) without importing transactions. Today a torn append
leaves a torn tail that Navigator reports diagnostically. After
this job, a torn append leaves the previous sealed state
structurally readable and named as such — recovery is a
property of the format, not a diagnostic.

## Scope (do not widen)

- Mechanism: **code**. No model calls. Token budget = 0.
- Repo: `ashleycribb/s3a-storage`, branch from `origin/main`:
  `feat/na-19-alternating-manifest-slots`. Save this prompt to
  `prompts/na-19-alternating-manifest-slots.md` in the repo.
- Stay out of Dave's files. If the manifest/seal code you must
  touch is Dave's, stop and flag it in the log instead of
  editing — do not guess around the fence.
- Zero new dependencies by default. Any new dependency is
  named in `prompts/LOG.md` and the PR description, even if
  already in the workspace.
- Explicit writer opt-in (FORMAT-PROMISE.md): alternating
  slots are a new family. Writers emit it only under a named
  opt-in flag; readers that predate it must refuse honestly
  with a named error, never misread. Existing archives
  (stride, packed-slots 0x0040, seal v1/v2) read exactly as
  before — backward compatibility is guaranteed in writing
  now, and this job is bound by it.

## Design requirements

1. Two manifest slots (A/B) in the file header region, each
   carrying: generation counter, tile count, seal-chain head
   reference, and its own CRC. Commit writes the inactive
   slot, then flips the active-slot indicator as the final
   single write. A crash at any point leaves either the old
   slot active (previous sealed state) or the new slot fully
   written and CRC-valid — never a half-committed manifest.
2. Reader rule: trust the active slot if CRC-valid; if the
   active slot is torn/CRC-invalid but the other slot is
   valid, read the other slot and report the archive as
   recovered-to-previous-generation (generation named), seal
   state stated for that generation. If both are invalid,
   refuse with a named error. Never silently pick.
3. Seal chain unchanged in meaning: hash/CRC integrity, not
   authenticity. The manifest slot commits to the seal head;
   it does not become a signature. Docs must keep saying so.
4. Packed-slots and stride layouts both supported, or the
   unsupported one refused with a stated reason in the log —
   no silent partial support.
5. Navigator-facing honesty: the descriptor listing must be
   able to report recovered generation so the shell can label
   it. If that needs a pack-crate API change, make the
   smallest one and name it in the log; shell rendering is a
   follow-up iteration, not this job.

## Tests (fail-first, unedited after the fail-first commit)

- Crash-point matrix: simulate a torn write at every stage
  (mid-slot-write, pre-flip, post-flip, mid-append before
  commit) and assert the reader returns either the previous
  sealed generation intact or the new generation intact —
  never a mix, never fabricated tiles.
- Both-slots-invalid refuses with the named error.
- Old archives (existing fixtures/vectors) read identically
  to before; conformance vectors unchanged in meaning.
- Writer without opt-in emits the old family byte-for-byte
  in structure; writer with opt-in emits alternating slots
  and an old-reader simulation refuses by name.
- Mutation checks: flipping the active indicator without CRC
  validation, and trusting a torn active slot, must each fail
  a test. Report mutations run and killed.
- Fixtures/vectors are the smallest set covering each case;
  state logical size in the log. Walk directories at runtime
  for module/constant lists; never hardcode a guessed
  filename list.

## Log and PR (NA-10 rules, non-negotiable)

- `prompts/LOG.md`: scope, test changes (every edit after the
  fail-first commit, with reason — "amended once" is not
  enough), new dependencies named, flagged deviations, push
  status and PR number kept accurate after pushing.
- PR description: scope, test changes, flagged deviations.
  Compare URL in the receipt (`gh` is unauthenticated).
- Receipt to Ashley: branch, head commit, fail-first commit,
  test counts, mutation results, compare URL, and every place
  the design above did not survive contact with the code.
