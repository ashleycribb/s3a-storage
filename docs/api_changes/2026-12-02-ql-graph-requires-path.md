# S3A-QL: Graph Statements (`TRAVERSE`, `NEIGHBORS`, `PATH`) Require an Archive Path

- `S3AQLEngine::execute_traverse`, `execute_neighbors`, and `execute_path` no longer default a missing `archive_path` to `"my.s3a"` in the process working directory.
- When `archive_path` is `None`, the executor now returns `QlError::Parse { message, line: 0, col: 0 }` (`code() == "parse_error"`) with `"Missing archive path in <TRAVERSE|NEIGHBORS|PATH> statement: expected <IN|FROM> \"<archive>\""` before opening any file.
- Who is affected: callers that send `TRAVERSE`, `NEIGHBORS`, or `PATH` without `IN <archive>` / `FROM <archive>` (such as the `s3a` REPL, HTTP `POST /api/stql`, or MCP `s3a_query` with `--allow-writes`) now receive `parse_error` instead of silently reading `./my.s3a`. `s3a query` (which supplies the vault path via `first_run.rs`) and callers passing an explicit path (including `"my.s3a"`) are unaffected.
