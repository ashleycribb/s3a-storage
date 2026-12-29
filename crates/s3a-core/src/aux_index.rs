//! On-demand, disjoint-segment auxiliary indexes (`TileType::AUX_INDEX_SEGMENT`, Tile 89).
//!
//! A segment covers an explicit inclusive tile-ID range and carries sorted
//! `key -> (tile_id, row_ordinal)` postings. Segments are auxiliary: readers
//! discover segment headers on demand, verify CRC32C + decode before use, and
//! scan only unindexed gap/tail tiles. Corrupt, overlapping, or unknown-flag
//! segments fail closed; there is no silent full-scan fallback.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use bytemuck::{bytes_of, pod_read_unaligned, Pod, Zeroable};
use core::fmt;

pub const AUX_INDEX_MAGIC: [u8; 4] = *b"S3AI";
pub const AUX_INDEX_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuxIndexError(pub String);

impl fmt::Display for AuxIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for AuxIndexError {}

/// Fixed 48-byte header preceding sorted postings in Tile 89 (`AUX_INDEX_SEGMENT`).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
pub struct AuxIndexSegmentHeader {
    pub magic: [u8; 4],
    pub version: u16,
    pub flags: u16,
    pub start_tile_id: u64,
    pub end_tile_id: u64,
    pub entry_count: u32,
    pub _reserved: u32,
    pub min_key: u64,
    pub max_key: u64,
}

impl AuxIndexSegmentHeader {
    pub const SIZE: usize = 48;

    pub fn covers(&self, tile_id: u64) -> bool {
        tile_id >= self.start_tile_id && tile_id <= self.end_tile_id
    }

    pub fn overlaps_range(&self, start_tile_id: u64, end_tile_id: u64) -> bool {
        start_tile_id <= self.end_tile_id && self.start_tile_id <= end_tile_id
    }

    /// Parses and validates only the fixed header, without decoding postings.
    pub fn decode_header(payload: &[u8]) -> Result<Self, AuxIndexError> {
        if payload.len() < Self::SIZE {
            return Err(AuxIndexError(format!(
                "truncated aux index segment header: {} bytes",
                payload.len()
            )));
        }
        let hdr = pod_read_unaligned::<Self>(&payload[..Self::SIZE]);
        hdr.validate()?;
        Ok(hdr)
    }

    fn validate(&self) -> Result<(), AuxIndexError> {
        if self.magic != AUX_INDEX_MAGIC {
            return Err(AuxIndexError("bad aux index segment magic".into()));
        }
        if self.version != AUX_INDEX_VERSION {
            return Err(AuxIndexError(format!(
                "unsupported aux index segment version {}",
                self.version
            )));
        }
        if self.flags != 0 {
            return Err(AuxIndexError(format!(
                "unsupported aux index segment flags 0x{:04x}",
                self.flags
            )));
        }
        if self._reserved != 0 {
            return Err(AuxIndexError(
                "aux index segment reserved field must be zero".into(),
            ));
        }
        if self.start_tile_id > self.end_tile_id {
            return Err(AuxIndexError(format!(
                "aux index segment range start {} > end {}",
                self.start_tile_id, self.end_tile_id
            )));
        }
        if self.entry_count == 0 && (self.min_key != 0 || self.max_key != 0) {
            return Err(AuxIndexError(
                "empty aux index segment must carry zero key bounds".into(),
            ));
        }
        if self.entry_count > 0 && self.min_key > self.max_key {
            return Err(AuxIndexError("aux index segment min_key > max_key".into()));
        }
        Ok(())
    }
}

/// One sorted posting: `key -> (tile_id, row_ordinal)` (24 bytes).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq, PartialOrd, Ord)]
pub struct AuxIndexEntry {
    pub key: u64,
    pub tile_id: u64,
    pub row_ordinal: u32,
    pub _reserved: u32,
}

/// A disjoint auxiliary index segment over `[start_tile_id, end_tile_id]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuxIndexSegment {
    pub start_tile_id: u64,
    pub end_tile_id: u64,
    pub flags: u16,
    pub entries: Vec<AuxIndexEntry>,
}

impl AuxIndexSegment {
    pub fn new(
        start_tile_id: u64,
        end_tile_id: u64,
        entries: Vec<AuxIndexEntry>,
    ) -> Result<Self, AuxIndexError> {
        let seg = Self {
            start_tile_id,
            end_tile_id,
            flags: 0,
            entries,
        };
        seg.validate()?;
        Ok(seg)
    }

    pub fn covers(&self, tile_id: u64) -> bool {
        tile_id >= self.start_tile_id && tile_id <= self.end_tile_id
    }

    pub fn overlaps_range(&self, start_tile_id: u64, end_tile_id: u64) -> bool {
        start_tile_id <= self.end_tile_id && self.start_tile_id <= end_tile_id
    }

    pub fn header(&self) -> AuxIndexSegmentHeader {
        AuxIndexSegmentHeader {
            magic: AUX_INDEX_MAGIC,
            version: AUX_INDEX_VERSION,
            flags: self.flags,
            start_tile_id: self.start_tile_id,
            end_tile_id: self.end_tile_id,
            entry_count: self.entries.len() as u32,
            _reserved: 0,
            min_key: self.entries.first().map(|e| e.key).unwrap_or(0),
            max_key: self.entries.last().map(|e| e.key).unwrap_or(0),
        }
    }

    fn validate(&self) -> Result<(), AuxIndexError> {
        if self.flags != 0 {
            return Err(AuxIndexError(format!(
                "unsupported aux index segment flags 0x{:04x}",
                self.flags
            )));
        }
        if self.start_tile_id > self.end_tile_id {
            return Err(AuxIndexError(format!(
                "aux index segment range start {} > end {}",
                self.start_tile_id, self.end_tile_id
            )));
        }
        if self.entries.len() > u32::MAX as usize {
            return Err(AuxIndexError("aux index entry count overflows u32".into()));
        }
        for (i, e) in self.entries.iter().enumerate() {
            if e._reserved != 0 {
                return Err(AuxIndexError(
                    "aux index entry reserved field must be zero".into(),
                ));
            }
            if !self.covers(e.tile_id) {
                return Err(AuxIndexError(format!(
                    "aux index posting tile_id {} outside segment range [{}, {}]",
                    e.tile_id, self.start_tile_id, self.end_tile_id
                )));
            }
            if i > 0 && self.entries[i - 1] >= *e {
                return Err(AuxIndexError(
                    "aux index postings must be strictly sorted by (key, tile_id, row_ordinal)"
                        .into(),
                ));
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, AuxIndexError> {
        self.validate()?;
        let mut out = Vec::with_capacity(AuxIndexSegmentHeader::SIZE + self.entries.len() * 24);
        out.extend_from_slice(bytes_of(&self.header()));
        for e in &self.entries {
            out.extend_from_slice(bytes_of(e));
        }
        Ok(out)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, AuxIndexError> {
        let hdr = AuxIndexSegmentHeader::decode_header(payload)?;
        let expected = AuxIndexSegmentHeader::SIZE
            .checked_add(
                (hdr.entry_count as usize)
                    .checked_mul(24)
                    .ok_or_else(|| AuxIndexError("aux index segment length overflow".into()))?,
            )
            .ok_or_else(|| AuxIndexError("aux index segment length overflow".into()))?;
        if payload.len() != expected {
            return Err(AuxIndexError(format!(
                "aux index segment length mismatch: expected {}, got {}",
                expected,
                payload.len()
            )));
        }
        let mut entries = Vec::with_capacity(hdr.entry_count as usize);
        for i in 0..hdr.entry_count as usize {
            let off = AuxIndexSegmentHeader::SIZE + i * 24;
            entries.push(pod_read_unaligned::<AuxIndexEntry>(&payload[off..off + 24]));
        }
        let seg = Self {
            start_tile_id: hdr.start_tile_id,
            end_tile_id: hdr.end_tile_id,
            flags: hdr.flags,
            entries,
        };
        seg.validate()?;
        if seg.header().min_key != hdr.min_key || seg.header().max_key != hdr.max_key {
            return Err(AuxIndexError(
                "aux index segment key bounds do not match postings".into(),
            ));
        }
        Ok(seg)
    }

    /// Postings for `key`, located by binary search over the sorted entries.
    pub fn lookup(&self, key: u64) -> &[AuxIndexEntry] {
        let start = self.entries.partition_point(|e| e.key < key);
        let end = self.entries.partition_point(|e| e.key <= key);
        &self.entries[start..end]
    }
}
