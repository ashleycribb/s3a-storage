# S3A P0 Invariant Charter

Human-dialect specification for the five P0 safety invariants of `s3a-storage`.
Each clause is enforced by an executable finite-state model in `spec/s3a_p0.blood`
and checked by `spec/s3a_p0_tests.blood` using Blood's `verify` model checker
and fail-first `verify.breaks` mutation gate.

Vocabulary: `seal` / `refuse` / `escalate` / `trust` / `override` / `never` / `at most` / `only if` / `show me`.

---

## S3A-1 — Sealed Compaction (`SealModel`)

- **Owner:** Ashley Cribb
- **Blood model:** `s3a.p0.SealModel`
- **Rule:** Once an archive is `seal`ed, compaction and daemon compaction must `never` unseal it or drop its manifest or root. Compaction may proceed `only if` the archive is unsealed; otherwise it must `refuse` and `escalate` rather than silently unsealing. Any `override` of a sealed archive is forbidden.
- **Mutant it must catch (`p0_1_sealed_compaction`):** `seal_compact` with `bug: true` unseals a sealed archive and drops `manifest` and `root` (`seal custom:silently-unsealed`), which `verify.breaks` must catch in at most 3 steps (`create` -> `seal` -> `compact`).
- **Proof demand:** `show me` a shortest witness trace whenever a sealed archive becomes unsealed or lacks its manifest/root.

## S3A-2 — Lock Before Destroy + Generation CAS (`LockModel`)

- **Owner:** Ashley Cribb
- **Blood model:** `s3a.p0.LockModel`
- **Rule:** A writer may create or truncate an intact archive `only if` it holds the exclusive lock; unheld `create` must `refuse` and `never` destroy intact data. A commit succeeds `only if` its expected generation matches the current generation (CAS); stale-generation commits must `refuse` and `escalate` as a conflict, with `at most` one holder able to commit per generation.
- **Mutant it must catch (`p0_2_lock_before_destroy_cas`):** `lock_create` / `lock_commit` with `bug: true` truncates an intact archive before acquiring the lock (`lock_destroy custom:destroy-without-lock`) or accepts stale-generation commits without CAS.
- **Proof demand:** `show me` a shortest witness trace whenever intact data is destroyed without a lock or a stale generation commits.

## S3A-3 — Fail-Closed Codec (`CodecModel`)

- **Owner:** Ashley Cribb
- **Blood model:** `s3a.p0.CodecModel`
- **Rule:** Never `trust` an unknown codec ID or encoding mode. Decoding may succeed `only if` the codec ID satisfies `CodecId` (`<= 3`); any unknown codec must `refuse` with `UnknownCodec` and `escalate` to the caller, and must `never` silently fall back to raw payload bytes or accept an `override` default.
- **Mutant it must catch (`p0_3_fail_closed_codec`):** `CodecModel` with `bug: true` falls back to decoding an unknown codec (`codec_id = 99`) as raw payload (`codec custom:unknown-codec-raw-fallback`).
- **Proof demand:** `show me` a shortest witness trace whenever an unknown codec ID is decoded as raw.

## S3A-4 — Purge Honesty (`PurgeModel`)

- **Owner:** Ashley Cribb
- **Blood model:** `s3a.p0.PurgeModel`
- **Rule:** A purge receipt must `never` claim more than actually happened on disk: `claim` must equal `outcome`, and `ZeroedOnDisk` may be reported `only if` disk bytes were actually zeroed. If only cache or markers were cleared, the receipt must honestly report `CacheOnly` or `MarkedOnly` and `refuse` to claim `ZeroedOnDisk`. Do not `trust` an unverified zeroing claim.
- **Mutant it must catch (`p0_4_purge_honesty`):** `PurgeModel` with `bug: true` zeroes cache only (`PurgeCacheOnly`) while emitting a receipt claiming `ZeroedOnDisk` (`purge custom:dishonest-purge-receipt`).
- **Proof demand:** `show me` a shortest witness trace whenever a purge receipt disagrees with the actual disk/cache outcome.

## S3A-5 — Mark Remap or Refuse (`MarkModel`)

- **Owner:** Ashley Cribb
- **Blood model:** `s3a.p0.MarkModel`
- **Rule:** Compaction may complete across marked records `only if` every mark still resolves to its exact original record identity after compaction. If a mark cannot be remapped to the same record identity, compaction must `refuse` and `escalate`; it must `never` silently alias a mark to the last chunk.
- **Mutant it must catch (`p0_5_mark_remap_or_refuse`):** `MarkModel` with `bug: true` aliases a placed mark to chunk ID `2` instead of remapping or refusing (`mark custom:mark-aliased-after-compact`).
- **Proof demand:** `show me` a shortest witness trace whenever compaction leaves a mark pointing to a different record identity.
