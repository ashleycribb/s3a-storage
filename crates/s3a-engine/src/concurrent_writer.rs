use bytemuck::Pod;
use s3a_core::{HyperTileHeader, SimplexHull};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::TileWriter;

/// Error returned when a `ConcurrentTileWriter` mutation observes a stale on-disk
/// header generation compared to the writer's expected committed generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitConflict {
    pub expected: u64,
    pub actual: u64,
}

impl std::fmt::Display for CommitConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Commit conflict: expected generation {}, found {}",
            self.expected, self.actual
        )
    }
}

impl std::error::Error for CommitConflict {}

/// Thread-safe concurrent writer for S3A archives.
///
/// Wraps `TileWriter` with a synchronization layer, enabling multiple producer threads
/// or parallel AI agents to append hyper-tiles and records concurrently without file corruption,
/// torn writes, or header generation collisions.
#[derive(Clone)]
pub struct ConcurrentTileWriter {
    writer: Arc<Mutex<TileWriter>>,
}

impl ConcurrentTileWriter {
    /// Returns the unique `[u64; 2]` file UUID of the underlying archive.
    pub fn file_uuid(&self) -> [u64; 2] {
        self.writer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .file_uuid()
    }

    /// Helper to acquire an exclusive OS advisory lock on an open archive file handle.
    fn acquire_lock_on_file(file: &std::fs::File) -> io::Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use fs2::FileExt;
            file.try_lock_exclusive().map_err(|e| {
                #[cfg(windows)]
                let is_locked =
                    e.raw_os_error() == Some(33) || e.kind() == io::ErrorKind::WouldBlock;
                #[cfg(not(windows))]
                let is_locked = e.kind() == io::ErrorKind::WouldBlock;
                if is_locked {
                    io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "Archive file is already locked by another process",
                    )
                } else {
                    e
                }
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = file;
            Ok(())
        }
    }

    /// Creates a new S3A storage archive at `path` managed by a concurrent writer,
    /// acquiring an exclusive OS file lock on the handle before initializing/truncating.
    pub fn create<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Intentionally omit `.truncate(true)` so an existing locked archive is not
            // truncated before we acquire the exclusive OS lock on this handle.
            #[allow(clippy::suspicious_open_options)]
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .open(path.as_ref())?;
            Self::acquire_lock_on_file(&file)?;
            let writer = TileWriter::create_from_file(file)?;
            Ok(Self {
                writer: Arc::new(Mutex::new(writer)),
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let writer = TileWriter::create(path)?;
            Ok(Self {
                writer: Arc::new(Mutex::new(writer)),
            })
        }
    }

    /// Opens an existing S3A archive for appending, acquiring an exclusive OS file lock
    /// on the handle before torn-tail recovery or orphan temp cleanup.
    pub fn open_append<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path_ref = path.as_ref();
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(path_ref)?;
            Self::acquire_lock_on_file(&file)?;
            let writer = TileWriter::open_append_from_file_with_orphan_clean(file, path_ref)?;
            Ok(Self {
                writer: Arc::new(Mutex::new(writer)),
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let writer = TileWriter::open_append(path)?;
            Ok(Self {
                writer: Arc::new(Mutex::new(writer)),
            })
        }
    }

    /// Enables an addon capability bitmask (e.g. `ADDON_EDU`) across all concurrent writers.
    pub fn enable_addon(&self, mask: u32) -> io::Result<()> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.enable_addon(mask)
    }

    /// Returns the currently committed tile count, reporting an error if lock acquisition fails.
    pub fn tile_count(&self) -> io::Result<u32> {
        let writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        Ok(writer.tile_count())
    }

    /// Reads all committed archive bytes safely under the write lock.
    pub fn read_all_bytes(&self) -> io::Result<Vec<u8>> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.read_all_bytes()
    }

    /// Returns the current header generation counter, reporting an error if lock acquisition fails.
    pub fn generation(&self) -> io::Result<u64> {
        let writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        Ok(writer.generation())
    }

    /// Returns the active addon mask, reporting an error if lock acquisition fails.
    pub fn addon_mask(&self) -> io::Result<u32> {
        let writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        Ok(writer.addon_mask())
    }

    /// Atomically appends a complete 128 KB Hyper-Tile to disk, advancing the header generation.
    ///
    /// Thread-safe: serializes multiple concurrent callers and guarantees monotonic generation slots.
    pub fn write_hyper_tile<T: Pod>(
        &self,
        tile_type: u32,
        records: &[T],
        timestamps: Option<&[u64]>,
        hull: Option<SimplexHull>,
    ) -> io::Result<u64> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.write_hyper_tile(tile_type, records, timestamps, hull)
    }

    /// Atomically appends a raw variable-length payload Hyper-Tile to disk, advancing the header generation.
    pub fn write_raw_hyper_tile(
        &self,
        header: &HyperTileHeader,
        payload: &[u8],
    ) -> io::Result<u64> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.write_raw_hyper_tile(header, payload)
    }

    /// Atomically appends a batch of raw variable-length Hyper-Tiles to disk in a single
    /// generation commit.
    pub fn write_raw_hyper_tile_batch(
        &self,
        tiles: &[(&HyperTileHeader, &[u8])],
    ) -> io::Result<Vec<u64>> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.write_raw_hyper_tile_batch(tiles)
    }

    /// Writes `data` across one or more Tile 68 (`TileType::BLOB`) chunks in a single
    /// atomic generation commit and returns a fixed-size `BlobDescriptor`.
    pub fn write_blob(&self, data: &[u8], media_tag: u16) -> io::Result<s3a_core::BlobDescriptor> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.write_blob(data, media_tag)
    }

    /// Writes a compact per-tile deletion bitmap (`TileType::DELETION_BITMAP`, Tile 88).
    pub fn write_deletion_bitmap(&self, bitmap: &s3a_core::DeletionBitmap) -> io::Result<u64> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.write_deletion_bitmap(bitmap)
    }

    /// Writes a disjoint auxiliary index segment (`TileType::AUX_INDEX_SEGMENT`, Tile 89).
    pub fn write_aux_index_segment(&self, segment: &s3a_core::AuxIndexSegment) -> io::Result<u64> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.verify_expected_header_cas()?;
        writer.write_aux_index_segment(segment)
    }

    /// Internal test helper: advances the on-disk header generation through the held handle
    /// without updating the writer's in-memory expected generation.
    #[doc(hidden)]
    pub fn bump_on_disk_generation_for_test(&self) -> io::Result<u64> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| io::Error::other("Failed to acquire TileWriter lock"))?;
        writer.bump_on_disk_generation_for_test()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MmapReader;
    use s3a_core::TelemetryRecord;
    use std::sync::Barrier;
    use std::thread;

    #[test]
    fn test_concurrent_tile_writer_parallel_threads() {
        let temp_dir = std::env::temp_dir();
        let path = temp_dir.join(format!(
            "s3a_concurrent_test_{}.s3a",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let writer = ConcurrentTileWriter::create(&path).expect("create concurrent writer");

        let thread_count = 8;
        let tiles_per_thread = 4;
        let barrier = Arc::new(Barrier::new(thread_count));

        let mut handles = Vec::new();
        for t_idx in 0..thread_count {
            let w = writer.clone();
            let b = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                b.wait();
                for i in 0..tiles_per_thread {
                    let records = vec![
                        TelemetryRecord::new(
                            (t_idx * 1000 + i) as u64,
                            t_idx as u32,
                            1,
                            (t_idx * 10 + i) as f64
                        );
                        16
                    ];
                    w.write_hyper_tile(0, &records, None, None)
                        .expect("write hyper tile");
                }
            }));
        }

        for h in handles {
            h.join().expect("thread failed");
        }

        assert_eq!(
            writer.tile_count().unwrap(),
            (thread_count * tiles_per_thread) as u32
        );
        assert_eq!(
            writer.generation().unwrap(),
            (thread_count * tiles_per_thread + 1) as u64
        );

        // Verify with MmapReader
        let reader = MmapReader::open(&path).expect("open reader");
        assert_eq!(
            reader.tile_count(),
            (thread_count * tiles_per_thread) as u32
        );
        for i in 0..reader.tile_count() as usize {
            let (hdr, payload) = reader.get_tile(i).expect("get tile");
            assert_eq!(hdr.tile_type, 0);
            assert_eq!(hdr.record_count, 16);
            assert_eq!(hdr.data_crc32, crc32c::crc32c(payload));
        }

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn test_concurrent_tile_writer_second_open_fails_with_would_block() {
        let temp_dir = std::env::temp_dir();
        let path = temp_dir.join(format!(
            "s3a_lock_test_{}.s3a",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let writer1 = ConcurrentTileWriter::create(&path).expect("create first writer");
        assert_eq!(writer1.tile_count().unwrap(), 0);

        // A second concurrent writer attempting to open the same file must fail fast with WouldBlock
        let res = ConcurrentTileWriter::open_append(&path);
        assert!(res.is_err(), "Second open must fail when lock is held");
        let err = res.err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);

        // Dropping first writer releases lock
        drop(writer1);

        let writer2 = ConcurrentTileWriter::open_append(&path).expect("open after release");
        assert_eq!(writer2.tile_count().unwrap(), 0);

        let _ = std::fs::remove_file(path);
    }
}
