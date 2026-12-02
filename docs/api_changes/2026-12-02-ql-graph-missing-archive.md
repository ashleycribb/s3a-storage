# S3A-QL: Graph Statements on a Missing Archive Return `archive_not_found`

- Added `QlError::ArchiveNotFound { path: String }` (`code() == "archive_not_found"`, `Display` `"Archive not found: '<path>'"`, JSON `{"ok":false,"code":"archive_not_found","message":"Archive not found: <path>","path":"<path>"}`, `source() == None`). Exhaustive matches on `QlError` outside `s3a-engine` must add an arm for `ArchiveNotFound`.
- `GraphIndex::build_from_file` now returns `Err(io::Error::new(io::ErrorKind::NotFound, format!("Archive not found: {}", path_ref.display())))` when the path does not exist, instead of `Ok(Self::new())`. An existing archive with no edges still returns `Ok` with an empty index.
- `S3AQLEngine::execute_traverse`, `execute_neighbors`, and `execute_path` map `NotFound` errors from `GraphIndex::build_from_file` to `QlError::ArchiveNotFound` via `S3AQLEngine::archive_error` instead of returning an empty graph result.
