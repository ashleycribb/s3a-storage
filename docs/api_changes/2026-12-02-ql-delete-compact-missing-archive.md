# S3A-QL: `DELETE` and `COMPACT` on a Missing Archive Return `archive_not_found`

- `S3AQLEngine::execute_delete` and `S3AQLEngine::execute_compact` now open the target archive with `S3ACrudEngine::open` instead of `S3ACrudEngine::open_or_create`, mapping `NotFound` errors through `S3AQLEngine::archive_error` to `QlError::ArchiveNotFound`.
- Callers that previously sent `DELETE` or `COMPACT` for a path that does not exist received `Ok` (`Deleted { success: false }` or `Compacted { new_tile_count: 0 }`) and created a new empty archive on disk; they now receive `archive_not_found` and leave no file or parent directory behind.
- An existing zero-byte file is no longer rewritten into a fresh archive by `DELETE` or `COMPACT`: `S3ACrudEngine::open` rejects it and the executor returns `io_error`, leaving the file untouched. `INSERT` is unchanged and still uses `open_or_create`.
