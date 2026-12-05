//! Local cold-tier storage for sealed Hyper-Tiles.
//!
//! `archive_cold_tiles` copies tiles at or above a stratum tier through a
//! `TileStorageAdapter`. `LocalStorageAdapter` stores those tiles as files.

use bytemuck::bytes_of;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use s3a_core::{HyperTileHeader, FILE_HEADER_SIZE, HYPER_TILE_HEADER_SIZE, HYPER_TILE_SIZE};

/// Computes the expected CRC32C of a HyperTileHeader excluding the header_crc32 field itself.
pub fn compute_tile_header_crc32(header: &HyperTileHeader) -> u32 {
    let header_bytes = bytes_of(header);
    let crc_offset = std::mem::offset_of!(HyperTileHeader, header_crc32);
    let mut crc = crc32c::crc32c(&header_bytes[..crc_offset]);
    crc = crc32c::crc32c_append(crc, &header_bytes[crc_offset + 4..]);
    crc
}

/// Error types for Cold Tiering operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TieringError {
    TileNotFound(String),
    CorruptedHeader(String),
    NetworkError(String),
    InvalidRange { start: u64, end: u64 },
    Io(String),
}

impl fmt::Display for TieringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TieringError::TileNotFound(key) => write!(f, "Tile object not found: {}", key),
            TieringError::CorruptedHeader(msg) => write!(f, "Corrupted HyperTileHeader: {}", msg),
            TieringError::NetworkError(msg) => write!(f, "Network/S3 error: {}", msg),
            TieringError::InvalidRange { start, end } => {
                write!(f, "Invalid byte range: {}-{}", start, end)
            }
            TieringError::Io(msg) => write!(f, "Tiering IO error: {}", msg),
        }
    }
}

impl std::error::Error for TieringError {}

impl From<io::Error> for TieringError {
    fn from(err: io::Error) -> Self {
        TieringError::Io(err.to_string())
    }
}

/// Stores and reads Hyper-Tiles.
pub trait TileStorageAdapter: Send + Sync {
    /// Writes one tile under `tile_key`.
    fn put_tile(&self, tile_key: &str, tile_data: &[u8]) -> Result<(), TieringError>;

    /// Reads one stored tile.
    fn get_tile(&self, tile_key: &str) -> Result<Vec<u8>, TieringError>;

    /// Reads the stored tile header.
    fn get_tile_header(&self, tile_key: &str) -> Result<HyperTileHeader, TieringError>;

    /// Lists all archived tile keys in the bucket/prefix.
    fn list_tiles(&self) -> Result<Vec<String>, TieringError>;
}

/// Local Filesystem Bucket Adapter (emulates cloud object store bucket locally).
pub struct LocalStorageAdapter {
    root_dir: PathBuf,
}

impl LocalStorageAdapter {
    pub fn new<P: AsRef<Path>>(root_dir: P) -> Result<Self, TieringError> {
        let path = root_dir.as_ref().to_path_buf();
        fs::create_dir_all(&path)?;
        Ok(Self { root_dir: path })
    }
}

impl TileStorageAdapter for LocalStorageAdapter {
    fn put_tile(&self, tile_key: &str, tile_data: &[u8]) -> Result<(), TieringError> {
        let dest = self.root_dir.join(tile_key);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = File::create(&dest)?;
        file.write_all(tile_data)?;
        Ok(())
    }

    fn get_tile(&self, tile_key: &str) -> Result<Vec<u8>, TieringError> {
        let path = self.root_dir.join(tile_key);
        if !path.exists() {
            return Err(TieringError::TileNotFound(tile_key.to_string()));
        }
        let data = fs::read(&path)?;
        Ok(data)
    }

    fn get_tile_header(&self, tile_key: &str) -> Result<HyperTileHeader, TieringError> {
        let path = self.root_dir.join(tile_key);
        if !path.exists() {
            return Err(TieringError::TileNotFound(tile_key.to_string()));
        }
        let mut file = File::open(&path)?;
        let mut header_buf = [0u8; HYPER_TILE_HEADER_SIZE];
        file.read_exact(&mut header_buf)?;

        let header: &HyperTileHeader =
            &bytemuck::pod_read_unaligned::<HyperTileHeader>(&header_buf);
        if header.header_crc32 != 0 {
            let expected = compute_tile_header_crc32(header);
            if header.header_crc32 != expected {
                return Err(TieringError::CorruptedHeader(format!(
                    "Header CRC32C mismatch: expected 0x{:08x}, got 0x{:08x}",
                    expected, header.header_crc32
                )));
            }
        }
        Ok(*header)
    }

    fn list_tiles(&self) -> Result<Vec<String>, TieringError> {
        let mut result = Vec::new();
        if !self.root_dir.exists() {
            return Ok(result);
        }
        for entry in fs::read_dir(&self.root_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_file() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    result.push(name.to_string());
                }
            }
        }
        result.sort();
        Ok(result)
    }
}

/// Statistics returned after archiving sealed stratum tiles to cold storage.
#[derive(Debug, Clone, Default)]
pub struct ArchivalReport {
    pub tiles_scanned: usize,
    pub tiles_archived: usize,
    pub bytes_offloaded: u64,
}

/// Scans an S3A archive, identifies sealed Hyper-Tiles with `lifecycle.stratum_tier >= min_stratum`,
/// and offloads them to the remote/cold object store adapter.
pub fn archive_cold_tiles<P: AsRef<Path>>(
    archive_path: P,
    adapter: &dyn TileStorageAdapter,
    min_stratum_tier: u8,
) -> Result<ArchivalReport, TieringError> {
    let mut file = File::open(archive_path.as_ref())?;
    let file_len = file.metadata()?.len();

    let mut report = ArchivalReport::default();

    if file_len < FILE_HEADER_SIZE as u64 {
        return Ok(report);
    }

    // Skip the 4096-byte file header
    let mut offset = FILE_HEADER_SIZE as u64;
    let mut tile_idx = 0usize;

    while offset + (HYPER_TILE_SIZE as u64) <= file_len {
        report.tiles_scanned += 1;

        file.seek(SeekFrom::Start(offset))?;
        let mut header_bytes = [0u8; HYPER_TILE_HEADER_SIZE];
        file.read_exact(&mut header_bytes)?;

        let header: &HyperTileHeader =
            &bytemuck::pod_read_unaligned::<HyperTileHeader>(&header_bytes);
        if header.lifecycle.stratum_tier >= min_stratum_tier {
            // Read the full 128 KB tile
            file.seek(SeekFrom::Start(offset))?;
            let mut tile_buffer = vec![0u8; HYPER_TILE_SIZE];
            file.read_exact(&mut tile_buffer)?;

            let key = format!("tile_{:06}.s3at", tile_idx);
            adapter.put_tile(&key, &tile_buffer)?;

            report.tiles_archived += 1;
            report.bytes_offloaded += HYPER_TILE_SIZE as u64;
        }

        offset += HYPER_TILE_SIZE as u64;
        tile_idx += 1;
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn test_temp_dir() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let mut path = std::env::temp_dir();
        path.push(format!(
            "s3a_tier_test_{}_{}_{}",
            std::process::id(),
            ts,
            id
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn test_local_storage_adapter_range_read() {
        let dir = test_temp_dir();
        let adapter = LocalStorageAdapter::new(&dir).unwrap();

        // Create a fake 128 KB tile with a valid header
        let mut tile_data = vec![0u8; HYPER_TILE_SIZE];
        let mut header = HyperTileHeader::new(42, 1);
        header.min_timestamp = 1000;
        header.max_timestamp = 2000;
        header.lifecycle.stratum_tier = 2; // stratum 2
        header.header_crc32 = compute_tile_header_crc32(&header);
        tile_data[..HYPER_TILE_HEADER_SIZE].copy_from_slice(bytes_of(&header));

        adapter.put_tile("cold_tile_001.s3at", &tile_data).unwrap();

        // Test 1: Fetch only the 512-byte header via Range GET
        let fetched_header = adapter.get_tile_header("cold_tile_001.s3at").unwrap();
        assert_eq!(fetched_header.tile_id, 42);
        assert_eq!(fetched_header.lifecycle.stratum_tier, 2);
        assert_eq!(fetched_header.min_timestamp, 1000);
        assert_eq!(fetched_header.max_timestamp, 2000);

        // Test 2: Fetch full tile
        let full_tile = adapter.get_tile("cold_tile_001.s3at").unwrap();
        assert_eq!(full_tile.len(), HYPER_TILE_SIZE);
        assert_eq!(full_tile, tile_data);

        // Test 3: List tiles
        let list = adapter.list_tiles().unwrap();
        assert_eq!(list, vec!["cold_tile_001.s3at".to_string()]);

        let _ = fs::remove_dir_all(dir);
    }
}
