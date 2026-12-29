//! Compact per-tile deletion bitmaps (`TileType::DELETION_BITMAP`, Tile 88).

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use bytemuck::{bytes_of, pod_read_unaligned, Pod, Zeroable};
use core::fmt;

pub const DELETION_BITMAP_MAGIC: [u8; 4] = *b"S3DB";
pub const DELETION_BITMAP_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionBitmapError(pub String);

impl fmt::Display for DeletionBitmapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for DeletionBitmapError {}

/// Fixed 24-byte header preceding packed bitset bytes in Tile 88 (`DELETION_BITMAP`).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
pub struct DeletionBitmapHeader {
    pub magic: [u8; 4],
    pub version: u16,
    pub flags: u16,
    pub target_tile_id: u64,
    pub target_tile_type: u32,
    pub row_count: u32,
}

impl DeletionBitmapHeader {
    pub const SIZE: usize = 24;
}

/// Compact per-tile row-ordinal tombstone bitmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionBitmap {
    pub target_tile_id: u64,
    pub target_tile_type: u32,
    pub row_count: u32,
    pub flags: u16,
    pub bits: Vec<u8>,
}

impl DeletionBitmap {
    pub fn expected_byte_len(row_count: u32) -> usize {
        (row_count as usize).div_ceil(8)
    }

    pub fn new(target_tile_id: u64, target_tile_type: u32, row_count: u32) -> Self {
        Self {
            target_tile_id,
            target_tile_type,
            row_count,
            flags: 0,
            bits: vec![0u8; Self::expected_byte_len(row_count)],
        }
    }

    pub fn from_ordinals(
        target_tile_id: u64,
        target_tile_type: u32,
        row_count: u32,
        ordinals: &[u32],
    ) -> Result<Self, DeletionBitmapError> {
        let mut bm = Self::new(target_tile_id, target_tile_type, row_count);
        for &ord in ordinals {
            bm.mark_deleted(ord)?;
        }
        Ok(bm)
    }

    pub fn mark_deleted(&mut self, ordinal: u32) -> Result<(), DeletionBitmapError> {
        if self.flags != 0 {
            return Err(DeletionBitmapError(format!(
                "unsupported deletion bitmap flags 0x{:04x}",
                self.flags
            )));
        }
        if ordinal >= self.row_count {
            return Err(DeletionBitmapError(format!(
                "deletion ordinal {} out of range for row_count {}",
                ordinal, self.row_count
            )));
        }
        let byte_idx = (ordinal / 8) as usize;
        let bit_mask = 1u8 << (ordinal % 8);
        self.bits[byte_idx] |= bit_mask;
        Ok(())
    }

    pub fn is_deleted(&self, ordinal: u32) -> bool {
        if ordinal >= self.row_count {
            return false;
        }
        let byte_idx = (ordinal / 8) as usize;
        let bit_mask = 1u8 << (ordinal % 8);
        self.bits
            .get(byte_idx)
            .is_some_and(|&b| (b & bit_mask) != 0)
    }

    pub fn deleted_count(&self) -> u32 {
        self.bits.iter().map(|b| b.count_ones()).sum()
    }

    pub fn encode(&self) -> Result<Vec<u8>, DeletionBitmapError> {
        if self.flags != 0 {
            return Err(DeletionBitmapError(format!(
                "unsupported deletion bitmap flags 0x{:04x}",
                self.flags
            )));
        }
        let expected = Self::expected_byte_len(self.row_count);
        if self.bits.len() != expected {
            return Err(DeletionBitmapError(format!(
                "deletion bitmap length {} does not match expected {}",
                self.bits.len(),
                expected
            )));
        }
        let hdr = DeletionBitmapHeader {
            magic: DELETION_BITMAP_MAGIC,
            version: DELETION_BITMAP_VERSION,
            flags: self.flags,
            target_tile_id: self.target_tile_id,
            target_tile_type: self.target_tile_type,
            row_count: self.row_count,
        };
        let mut out = Vec::with_capacity(DeletionBitmapHeader::SIZE + expected);
        out.extend_from_slice(bytes_of(&hdr));
        out.extend_from_slice(&self.bits);
        Ok(out)
    }

    pub fn decode(payload: &[u8]) -> Result<Self, DeletionBitmapError> {
        if payload.len() < DeletionBitmapHeader::SIZE {
            return Err(DeletionBitmapError(format!(
                "truncated deletion bitmap header: {} bytes",
                payload.len()
            )));
        }
        let hdr =
            pod_read_unaligned::<DeletionBitmapHeader>(&payload[..DeletionBitmapHeader::SIZE]);
        if hdr.magic != DELETION_BITMAP_MAGIC {
            return Err(DeletionBitmapError("bad deletion bitmap magic".into()));
        }
        if hdr.version != DELETION_BITMAP_VERSION {
            return Err(DeletionBitmapError(format!(
                "unsupported deletion bitmap version {}",
                hdr.version
            )));
        }
        if hdr.flags != 0 {
            return Err(DeletionBitmapError(format!(
                "unsupported deletion bitmap flags 0x{:04x}",
                hdr.flags
            )));
        }
        let expected_bits = Self::expected_byte_len(hdr.row_count);
        let expected_total = DeletionBitmapHeader::SIZE
            .checked_add(expected_bits)
            .ok_or_else(|| DeletionBitmapError("deletion bitmap length overflow".into()))?;
        if payload.len() != expected_total {
            return Err(DeletionBitmapError(format!(
                "deletion bitmap length mismatch: expected {}, got {}",
                expected_total,
                payload.len()
            )));
        }
        let bits = payload[DeletionBitmapHeader::SIZE..].to_vec();
        let rem_bits = hdr.row_count % 8;
        if rem_bits != 0 {
            let valid_mask = (1u8 << rem_bits) - 1;
            if let Some(&last) = bits.last() {
                if (last & !valid_mask) != 0 {
                    return Err(DeletionBitmapError(
                        "deletion bitmap has non-zero trailing padding bits".into(),
                    ));
                }
            }
        }
        Ok(Self {
            target_tile_id: hdr.target_tile_id,
            target_tile_type: hdr.target_tile_type,
            row_count: hdr.row_count,
            flags: hdr.flags,
            bits,
        })
    }

    pub fn merge(&mut self, other: &Self) -> Result<(), DeletionBitmapError> {
        if self.flags != 0 || other.flags != 0 {
            return Err(DeletionBitmapError(
                "cannot merge deletion bitmap with unsupported flags".into(),
            ));
        }
        if self.target_tile_id != other.target_tile_id
            || self.target_tile_type != other.target_tile_type
            || self.row_count != other.row_count
        {
            return Err(DeletionBitmapError(format!(
                "deletion bitmap merge target mismatch: ({}, {}, {}) vs ({}, {}, {})",
                self.target_tile_id,
                self.target_tile_type,
                self.row_count,
                other.target_tile_id,
                other.target_tile_type,
                other.row_count
            )));
        }
        if self.bits.len() != other.bits.len() {
            return Err(DeletionBitmapError(
                "deletion bitmap bitvec length mismatch on merge".into(),
            ));
        }
        for (dst, &src) in self.bits.iter_mut().zip(other.bits.iter()) {
            *dst |= src;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, size_of};

    #[test]
    fn deletion_bitmap_roundtrip_union_and_fail_closed() {
        assert_eq!(
            size_of::<DeletionBitmapHeader>(),
            DeletionBitmapHeader::SIZE
        );
        assert_eq!(align_of::<DeletionBitmapHeader>(), 8);

        let mut bm1 = DeletionBitmap::from_ordinals(7, 0, 10, &[1, 9]).unwrap();
        let raw = bm1.encode().unwrap();
        let decoded = DeletionBitmap::decode(&raw).unwrap();
        assert_eq!(bm1, decoded);
        assert_eq!(decoded.deleted_count(), 2);
        assert!(decoded.is_deleted(1));
        assert!(decoded.is_deleted(9));
        assert!(!decoded.is_deleted(0));
        assert!(!decoded.is_deleted(10));

        // Idempotent union
        let bm2 = DeletionBitmap::from_ordinals(7, 0, 10, &[2, 9]).unwrap();
        bm1.merge(&bm2).unwrap();
        assert_eq!(bm1.deleted_count(), 3);
        assert!(bm1.is_deleted(2));

        // Out-of-range ordinal rejected
        assert!(DeletionBitmap::from_ordinals(7, 0, 10, &[10]).is_err());

        // Truncated, trailing bytes, unknown flags, and non-zero unused padding bits rejected
        assert!(DeletionBitmap::decode(&raw[..raw.len() - 1]).is_err());
        let mut with_trailing = raw.clone();
        with_trailing.push(0);
        assert!(DeletionBitmap::decode(&with_trailing).is_err());

        let mut bad_flags = raw.clone();
        bad_flags[6] = 1;
        assert!(DeletionBitmap::decode(&bad_flags).is_err());

        let mut bad_pad = raw;
        *bad_pad.last_mut().unwrap() |= 0x80; // bit 15 is outside row_count=10
        assert!(DeletionBitmap::decode(&bad_pad).is_err());
    }
}
