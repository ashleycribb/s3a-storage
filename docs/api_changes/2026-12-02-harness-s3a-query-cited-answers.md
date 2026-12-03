# Harness `s3a_query`: Cited Answers or `cannot_answer`

- `S3aQueryTool` (`s3a_query` in `crates/s3a-harness/src/tools.rs`) no longer returns hard-coded sample papers when no archive is mounted, and no longer returns an `"archive_count"` / `"mounted"` summary when `.s3a` files are present.
- Instead, `s3a_query` scans `.s3a` files in the sandbox root and `exports/`, parses `s3a_write` log entries, recomputes and verifies each matching entry's SHA-256 content hash, and returns:
  - `{"status":"answered","query":...,"count":N,"results":[...]}` where every item has `source_record_id` (`<archive>@<byte_offset>`), `content_hash`, `pointer` (`archive`, `byte_offset`, `byte_length`), `target`, and `text` (plus `"unapplied_filters"` when `min_year` or `max_year` is passed).
  - `{"status":"cannot_answer","reason":...,"detail":...,"query":...,"count":0,"results":[]}` with reason `no_archive_mounted`, `no_citable_records`, `no_matching_records`, or `hash_mismatch`.
- Passing `limit: 0` now returns `Err(ToolError::InvalidArguments)`.
- Callers that previously relied on hard-coded sample papers in an empty sandbox or the `"mounted"` summary item now receive `cannot_answer` or cited `s3a_write` records.
