//! Descriptor-based blob separation for Tile 68 (`TileType::BLOB`).

use bytemuck::{Pod, Zeroable};

/// 40-byte chunk prefix stored at the start of every Tile 68 (`BLOB`) payload.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
pub struct BlobChunkHeader {
    /// SHA-256 content hash of the full reassembled blob.
    pub blob_key: [u8; 32],
    /// Zero-based chunk index in `0..total_chunks`.
    pub chunk_index: u32,
    /// Total number of chunks for this blob.
    pub total_chunks: u32,
}

impl BlobChunkHeader {
    pub const SIZE: usize = 40;
}

/// Fixed 48-byte descriptor stored inline inside structured records in place of raw blob bytes.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
pub struct BlobDescriptor {
    /// SHA-256 content hash of the full blob payload.
    pub blob_key: [u8; 32],
    /// Total byte length of the full blob payload.
    pub byte_len: u64,
    /// Number of Tile 68 chunks (`>= 1`).
    pub total_chunks: u32,
    /// Caller-defined media/encoding tag.
    pub media_tag: u16,
    /// Reserved flags (must be 0; unknown flags fail closed).
    pub flags: u16,
}

impl BlobDescriptor {
    pub const SIZE: usize = 48;
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, size_of};

    #[test]
    fn blob_layouts_match_spec() {
        assert_eq!(size_of::<BlobChunkHeader>(), BlobChunkHeader::SIZE);
        assert_eq!(align_of::<BlobChunkHeader>(), 4);
        assert_eq!(size_of::<BlobDescriptor>(), BlobDescriptor::SIZE);
        assert_eq!(align_of::<BlobDescriptor>(), 8);
    }
}
