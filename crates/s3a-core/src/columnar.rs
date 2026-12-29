//! S3A Columnar Tile (Tile 65 / 0x0041) Layout and Serialization
//!
//! Provides vertically partitioned column-oriented storage for SIMD analytics,
//! min/max statistics pruning, null bitmaps, and zero-copy Apache Arrow projection.

use bytemuck::{Pod, Zeroable};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io;

/// Typed error for columnar tile (Tile 65) parsing and validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnarError {
    UnsupportedCompressionCodec(u16),
    UnsupportedEncodingMode(u16),
    UnsupportedLayout(u8),
    UnsupportedFlags(u8),
    InvalidBounds(String),
    InvalidColumn(String),
}

impl fmt::Display for ColumnarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedCompressionCodec(c) => {
                write!(
                    f,
                    "Unsupported columnar compression_codec: {} (only 0=Raw is supported)",
                    c
                )
            }
            Self::UnsupportedEncodingMode(m) => {
                write!(
                    f,
                    "Unsupported columnar encoding_mode: {} (only 0=Raw is supported)",
                    m
                )
            }
            Self::UnsupportedLayout(tag) => {
                write!(f, "Unsupported columnar layout tag: {}", tag)
            }
            Self::UnsupportedFlags(flags) => {
                write!(f, "Unsupported columnar layout flags: {:#04x}", flags)
            }
            Self::InvalidBounds(msg) => write!(f, "Invalid columnar bounds: {}", msg),
            Self::InvalidColumn(msg) => write!(f, "Invalid columnar column: {}", msg),
        }
    }
}

impl std::error::Error for ColumnarError {}

impl From<ColumnarError> for io::Error {
    fn from(err: ColumnarError) -> Self {
        let kind = match err {
            ColumnarError::UnsupportedCompressionCodec(_)
            | ColumnarError::UnsupportedEncodingMode(_)
            | ColumnarError::UnsupportedLayout(_)
            | ColumnarError::UnsupportedFlags(_) => io::ErrorKind::Unsupported,
            ColumnarError::InvalidBounds(_) | ColumnarError::InvalidColumn(_) => {
                io::ErrorKind::InvalidData
            }
        };
        io::Error::new(kind, err)
    }
}

/// Explicit structural layout of a columnar tile payload.
///
/// Stored in the low byte of `ColumnarTileHeader::layout_flags`; the high
/// byte is reserved flags and must be zero. Legacy tiles written before
/// PR 3 carry tag 0, so their on-disk bytes are unchanged.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnarLayout {
    /// One contiguous buffer per column (pre-PR3 layout).
    LegacyFlat = 0,
    /// Each column split into fixed-row-count blocks behind a
    /// block-offset directory, so row-range reads skip to one block.
    MiniBlock = 1,
    /// Columns interleaved per row behind a row-offset index, so one
    /// row is one contiguous slice.
    FullZip = 2,
}

impl ColumnarLayout {
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

impl TryFrom<u8> for ColumnarLayout {
    type Error = ColumnarError;

    fn try_from(tag: u8) -> Result<Self, Self::Error> {
        match tag {
            0 => Ok(Self::LegacyFlat),
            1 => Ok(Self::MiniBlock),
            2 => Ok(Self::FullZip),
            other => Err(ColumnarError::UnsupportedLayout(other)),
        }
    }
}

/// Rows per block in the `MiniBlock` layout.
pub const COLUMNAR_MINI_BLOCK_ROWS: usize = 64;

fn align8(n: usize) -> usize {
    n.div_ceil(8) * 8
}

fn mini_block_count(record_count: usize) -> usize {
    record_count.div_ceil(COLUMNAR_MINI_BLOCK_ROWS)
}

/// Byte length of a MiniBlock column region: directory + aligned blocks.
fn mini_region_len(record_count: usize, width: usize) -> Option<usize> {
    let blocks = mini_block_count(record_count);
    let mut len = blocks.checked_mul(8)?;
    for b in 0..blocks {
        let rows = COLUMNAR_MINI_BLOCK_ROWS.min(record_count - b * COLUMNAR_MINI_BLOCK_ROWS);
        len = align8(len).checked_add(rows.checked_mul(width)?)?;
    }
    Some(len)
}

/// Byte length of the shared FullZip region: row-offset index + rows.
fn fullzip_region_len(record_count: usize, stride: usize) -> Option<usize> {
    let index_len = record_count.checked_add(1)?.checked_mul(4)?;
    align8(index_len).checked_add(record_count.checked_mul(stride)?)
}

/// Primitive data types supported in columnar storage.
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnDataType {
    UInt8 = 1,
    UInt16 = 2,
    UInt32 = 3,
    UInt64 = 4,
    Int32 = 5,
    Int64 = 6,
    Float32 = 7,
    Float64 = 8,
}

impl ColumnDataType {
    pub fn from_u16(value: u16) -> Option<Self> {
        match value {
            1 => Some(Self::UInt8),
            2 => Some(Self::UInt16),
            3 => Some(Self::UInt32),
            4 => Some(Self::UInt64),
            5 => Some(Self::Int32),
            6 => Some(Self::Int64),
            7 => Some(Self::Float32),
            8 => Some(Self::Float64),
            _ => None,
        }
    }

    pub const fn element_width(self) -> usize {
        match self {
            Self::UInt8 => 1,
            Self::UInt16 => 2,
            Self::UInt32 | Self::Int32 | Self::Float32 => 4,
            Self::UInt64 | Self::Int64 | Self::Float64 => 8,
        }
    }
}

/// Header preceding the columnar payload (32 bytes, 8-byte aligned, Pod/Zeroable).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
pub struct ColumnarTileHeader {
    pub magic: [u8; 4],                 // *b"S3AC"
    pub version: u16,                   // Version 1
    pub column_count: u16,              // Number of columns
    pub record_count: u32,              // Total rows/records
    pub compression_codec: u16,         // 0 = Raw
    pub layout_flags: u16, // Low byte: ColumnarLayout tag; high byte: reserved flags (0)
    pub column_descriptors_offset: u32, // Offset from payload start
    pub null_bitmap_offset: u32, // Offset from payload start
    pub source_tile_type: u32, // Source row tile type (e.g. TileType::TELEMETRY)
    pub directory_offset: [u8; 4], // LE u32 FullZip region offset; 0 for other layouts
}

impl ColumnarTileHeader {
    pub const MAGIC: [u8; 4] = *b"S3AC";
    pub const SIZE: usize = 32;

    pub fn new(column_count: u16, record_count: u32, source_tile_type: u32) -> Self {
        Self {
            magic: Self::MAGIC,
            version: 1,
            column_count,
            record_count,
            compression_codec: 0,
            layout_flags: 0,
            column_descriptors_offset: Self::SIZE as u32,
            null_bitmap_offset: 0,
            source_tile_type,
            directory_offset: [0u8; 4],
        }
    }

    pub fn is_valid(&self) -> bool {
        self.magic == Self::MAGIC && self.version == 1
    }

    /// Structural layout tag; fails closed on unknown tag or flags.
    pub fn layout(&self) -> Result<ColumnarLayout, ColumnarError> {
        let flags = (self.layout_flags >> 8) as u8;
        if flags != 0 {
            return Err(ColumnarError::UnsupportedFlags(flags));
        }
        ColumnarLayout::try_from((self.layout_flags & 0xFF) as u8)
    }

    pub fn directory_offset(&self) -> u32 {
        u32::from_le_bytes(self.directory_offset)
    }
}

/// Metadata descriptor for an individual column (96 bytes, 8-byte aligned, Pod/Zeroable).
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq)]
pub struct ColumnDescriptor {
    pub name: [u8; 32],          // Null-terminated UTF-8 column name (offset 0..32)
    pub data_type: u16,          // ColumnDataType enum (offset 32..34)
    pub nullable: u16,           // 1 if column allows nulls, 0 otherwise (offset 34..36)
    pub data_offset: u32,        // Offset in payload where raw values start (offset 36..40)
    pub data_bytes: u32,         // Total byte length of column data (offset 40..44)
    pub null_bitmap_offset: u32, // Offset in payload for this column's null bitmap (offset 44..48)
    pub null_count: u32,         // Number of null values in column (offset 48..52)
    pub _padding: [u8; 4],       // Explicit padding before 8-byte aligned f64 (offset 52..56)
    pub min_value: f64,          // Min observation for statistics pruning (offset 56..64)
    pub max_value: f64,          // Max observation for statistics pruning (offset 64..72)
    pub column_hash: [u8; 32],   // SHA-256 over raw data + null bitmap (offset 72..104)
}

impl ColumnDescriptor {
    pub const SIZE: usize = 104;

    pub fn new(name_str: &str, data_type: ColumnDataType, nullable: bool) -> Self {
        let mut name = [0u8; 32];
        let bytes = name_str.as_bytes();
        let len = bytes.len().min(31);
        name[..len].copy_from_slice(&bytes[..len]);

        Self {
            name,
            data_type: data_type as u16,
            nullable: if nullable { 1 } else { 0 },
            data_offset: 0,
            data_bytes: 0,
            null_bitmap_offset: 0,
            null_count: 0,
            _padding: [0u8; 4],
            min_value: f64::MAX,
            max_value: f64::MIN,
            column_hash: [0u8; 32],
        }
    }

    pub fn name_as_str(&self) -> &str {
        let len = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        std::str::from_utf8(&self.name[..len]).unwrap_or("")
    }
}

/// Builder and serializer for Columnar Tiles.
pub struct ColumnarTileBuilder {
    header: ColumnarTileHeader,
    layout: ColumnarLayout,
    descriptors: Vec<ColumnDescriptor>,
    null_bitmaps: Vec<Vec<u8>>,
    data_buffers: Vec<Vec<u8>>,
}

impl ColumnarTileBuilder {
    pub fn new(record_count: u32, source_tile_type: u32) -> Self {
        Self::new_with_layout(record_count, source_tile_type, ColumnarLayout::LegacyFlat)
    }

    pub fn new_with_layout(
        record_count: u32,
        source_tile_type: u32,
        layout: ColumnarLayout,
    ) -> Self {
        let mut header = ColumnarTileHeader::new(0, record_count, source_tile_type);
        header.layout_flags = layout.as_u8() as u16;
        Self {
            header,
            layout,
            descriptors: Vec::new(),
            null_bitmaps: Vec::new(),
            data_buffers: Vec::new(),
        }
    }

    pub fn layout(&self) -> ColumnarLayout {
        self.layout
    }

    /// Adds a column with typed values, optional null mask (1 = valid, 0 = null), and min/max stats.
    pub fn add_column<T: Pod>(
        &mut self,
        name: &str,
        data_type: ColumnDataType,
        values: &[T],
        validity: Option<&[bool]>,
        min_val: f64,
        max_val: f64,
    ) {
        let mut desc = ColumnDescriptor::new(name, data_type, validity.is_some());
        desc.min_value = min_val;
        desc.max_value = max_val;

        let data_raw = bytemuck::cast_slice(values).to_vec();
        desc.data_bytes = data_raw.len() as u32;

        let num_records = self.header.record_count as usize;
        let bitmap_bytes_len = num_records.div_ceil(8);
        let mut null_map = vec![0xFFu8; bitmap_bytes_len]; // Default all valid

        if let Some(v_mask) = validity {
            let mut null_count = 0u32;
            for (idx, &is_valid) in v_mask.iter().enumerate().take(num_records) {
                let byte_idx = idx / 8;
                let bit_idx = idx % 8;
                if !is_valid {
                    null_map[byte_idx] &= !(1 << bit_idx);
                    null_count += 1;
                }
            }
            desc.null_count = null_count;
        }

        // Compute column SHA-256 hash
        let mut hasher = Sha256::new();
        hasher.update(&data_raw);
        hasher.update(&null_map);
        desc.column_hash = hasher.finalize().into();

        self.descriptors.push(desc);
        self.null_bitmaps.push(null_map);
        self.data_buffers.push(data_raw);
        self.header.column_count = self.descriptors.len() as u16;
    }

    /// Serializes the complete Columnar Tile payload.
    pub fn build(mut self) -> Vec<u8> {
        let col_count = self.descriptors.len();
        let record_count = self.header.record_count as usize;
        if self.layout != ColumnarLayout::LegacyFlat {
            for (i, desc) in self.descriptors.iter().enumerate() {
                let width = ColumnDataType::from_u16(desc.data_type)
                    .expect("builder column data_type")
                    .element_width();
                assert_eq!(
                    self.data_buffers[i].len(),
                    record_count * width,
                    "column '{}' value count must equal record_count for {:?}",
                    desc.name_as_str(),
                    self.layout
                );
            }
        }
        let desc_array_bytes = col_count * ColumnDescriptor::SIZE;
        let mut current_offset = ColumnarTileHeader::SIZE + desc_array_bytes;

        self.header.null_bitmap_offset = current_offset as u32;
        for i in 0..col_count {
            self.descriptors[i].null_bitmap_offset = current_offset as u32;
            current_offset += self.null_bitmaps[i].len();
        }
        current_offset = align8(current_offset);
        let data_start = current_offset;

        // Plan data regions per layout; descriptors point at their region.
        let mut regions: Vec<Vec<u8>> = Vec::new();
        match self.layout {
            ColumnarLayout::LegacyFlat => {
                for i in 0..col_count {
                    self.descriptors[i].data_offset = current_offset as u32;
                    current_offset += self.data_buffers[i].len();
                    current_offset = align8(current_offset);
                }
            }
            ColumnarLayout::MiniBlock => {
                for i in 0..col_count {
                    let width = ColumnDataType::from_u16(self.descriptors[i].data_type)
                        .expect("builder column data_type")
                        .element_width();
                    let region = build_mini_region(
                        &self.data_buffers[i],
                        record_count,
                        width,
                        current_offset,
                    );
                    self.descriptors[i].data_offset = current_offset as u32;
                    self.descriptors[i].data_bytes = region.len() as u32;
                    current_offset += region.len();
                    current_offset = align8(current_offset);
                    regions.push(region);
                }
            }
            ColumnarLayout::FullZip => {
                let widths: Vec<usize> = self
                    .descriptors
                    .iter()
                    .map(|d| {
                        ColumnDataType::from_u16(d.data_type)
                            .expect("builder column data_type")
                            .element_width()
                    })
                    .collect();
                let region = build_fullzip_region(&self.data_buffers, &widths, record_count);
                self.header.directory_offset = (current_offset as u32).to_le_bytes();
                for desc in &mut self.descriptors {
                    desc.data_offset = current_offset as u32;
                    desc.data_bytes = region.len() as u32;
                }
                current_offset += region.len();
                regions.push(region);
            }
        }

        let mut payload = Vec::with_capacity(current_offset);
        payload.extend_from_slice(bytemuck::bytes_of(&self.header));
        for desc in &self.descriptors {
            payload.extend_from_slice(bytemuck::bytes_of(desc));
        }
        for bitmap in &self.null_bitmaps {
            payload.extend_from_slice(bitmap);
        }
        payload.resize(data_start, 0);
        match self.layout {
            ColumnarLayout::LegacyFlat => {
                for (i, data) in self.data_buffers.iter().enumerate() {
                    let expected_start = self.descriptors[i].data_offset as usize;
                    if payload.len() < expected_start {
                        payload.resize(expected_start, 0);
                    }
                    payload.extend_from_slice(data);
                }
            }
            _ => {
                for region in &regions {
                    if payload.len() % 8 != 0 {
                        let pad = 8 - (payload.len() % 8);
                        payload.resize(payload.len() + pad, 0);
                    }
                    payload.extend_from_slice(region);
                }
            }
        }
        payload
    }
}

fn build_mini_region(
    data: &[u8],
    record_count: usize,
    width: usize,
    region_offset: usize,
) -> Vec<u8> {
    let blocks = mini_block_count(record_count);
    let mut region = vec![0u8; blocks * 8];
    for b in 0..blocks {
        let rows = COLUMNAR_MINI_BLOCK_ROWS.min(record_count - b * COLUMNAR_MINI_BLOCK_ROWS);
        let pad = (8 - (region.len() % 8)) % 8;
        region.resize(region.len() + pad, 0);
        let block_offset = region_offset + region.len();
        region[b * 8..b * 8 + 4].copy_from_slice(&(block_offset as u32).to_le_bytes());
        region[b * 8 + 4..b * 8 + 8].copy_from_slice(&(rows as u32).to_le_bytes());
        let start = b * COLUMNAR_MINI_BLOCK_ROWS * width;
        region.extend_from_slice(&data[start..start + rows * width]);
    }
    region
}

fn build_fullzip_region(buffers: &[Vec<u8>], widths: &[usize], record_count: usize) -> Vec<u8> {
    let stride: usize = widths.iter().sum();
    let mut region = Vec::with_capacity(fullzip_region_len(record_count, stride).unwrap_or(0));
    for i in 0..=record_count {
        region.extend_from_slice(&((i * stride) as u32).to_le_bytes());
    }
    let pad = (8 - (region.len() % 8)) % 8;
    region.resize(region.len() + pad, 0);
    for row in 0..record_count {
        for (buf, &width) in buffers.iter().zip(widths) {
            region.extend_from_slice(&buf[row * width..(row + 1) * width]);
        }
    }
    region
}

/// Reader view over an on-disk Columnar Tile payload.
pub struct ColumnarTileView<'a> {
    pub header: &'a ColumnarTileHeader,
    pub descriptors: &'a [ColumnDescriptor],
    payload: &'a [u8],
}

impl<'a> ColumnarTileView<'a> {
    pub fn parse(payload: &'a [u8]) -> io::Result<Self> {
        let hdr_bytes = payload.get(..ColumnarTileHeader::SIZE).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidBounds(
                "Payload too small for ColumnarTileHeader".to_string(),
            ))
        })?;
        let header: &ColumnarTileHeader = bytemuck::try_from_bytes::<ColumnarTileHeader>(hdr_bytes)
            // A4: view keeps a borrowed header (public API); misaligned input is an error, never a panic.
            .map_err(|_| {
                io::Error::from(ColumnarError::InvalidBounds(
                    "misaligned tile header (A4: borrowed view requires 8-byte alignment)"
                        .to_string(),
                ))
            })?;
        if !header.is_valid() {
            return Err(io::Error::from(ColumnarError::InvalidBounds(
                "Invalid ColumnarTileHeader magic/version".to_string(),
            )));
        }
        if header.compression_codec != 0 {
            return Err(io::Error::from(ColumnarError::UnsupportedCompressionCodec(
                header.compression_codec,
            )));
        }
        let layout = header.layout().map_err(io::Error::from)?;
        if layout != ColumnarLayout::FullZip && header.directory_offset() != 0 {
            return Err(io::Error::from(ColumnarError::InvalidBounds(
                "directory_offset must be 0 unless layout is FullZip".to_string(),
            )));
        }

        let desc_start = header.column_descriptors_offset as usize;
        if desc_start < ColumnarTileHeader::SIZE {
            return Err(io::Error::from(ColumnarError::InvalidBounds(format!(
                "column_descriptors_offset {} overlaps ColumnarTileHeader",
                desc_start
            ))));
        }
        let desc_len = (header.column_count as usize)
            .checked_mul(ColumnDescriptor::SIZE)
            .ok_or_else(|| {
                io::Error::from(ColumnarError::InvalidBounds(
                    "Descriptor table byte length overflow".to_string(),
                ))
            })?;
        let desc_end = desc_start.checked_add(desc_len).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidBounds(
                "Descriptor table end offset overflow".to_string(),
            ))
        })?;
        let desc_slice = payload.get(desc_start..desc_end).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidBounds(
                "Payload truncated before column descriptors".to_string(),
            ))
        })?;
        let descriptors: &[ColumnDescriptor] =
            bytemuck::try_cast_slice(desc_slice).map_err(|e| {
                io::Error::from(ColumnarError::InvalidBounds(format!(
                    "Misaligned or invalid column descriptors: {}",
                    e
                )))
            })?;

        let record_count = header.record_count as usize;
        let bitmap_len = record_count.div_ceil(8);
        let stride: usize = descriptors
            .iter()
            .map(|d| {
                ColumnDataType::from_u16(d.data_type)
                    .map(|t| t.element_width())
                    .unwrap_or(0)
            })
            .sum();
        for desc in descriptors {
            let dtype = ColumnDataType::from_u16(desc.data_type).ok_or_else(|| {
                io::Error::from(ColumnarError::InvalidColumn(format!(
                    "Unknown column data_type {} for '{}'",
                    desc.data_type,
                    desc.name_as_str()
                )))
            })?;
            if desc.nullable > 1 {
                return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                    "Invalid nullable flag {} for '{}'",
                    desc.nullable,
                    desc.name_as_str()
                ))));
            }
            let expected_data_bytes = match layout {
                ColumnarLayout::LegacyFlat => record_count
                    .checked_mul(dtype.element_width())
                    .ok_or_else(|| {
                        io::Error::from(ColumnarError::InvalidBounds(
                            "record_count * element_width overflow".to_string(),
                        ))
                    })?,
                ColumnarLayout::MiniBlock => mini_region_len(record_count, dtype.element_width())
                    .ok_or_else(|| {
                    io::Error::from(ColumnarError::InvalidBounds(
                        "MiniBlock region length overflow".to_string(),
                    ))
                })?,
                ColumnarLayout::FullZip => {
                    fullzip_region_len(record_count, stride).ok_or_else(|| {
                        io::Error::from(ColumnarError::InvalidBounds(
                            "FullZip region length overflow".to_string(),
                        ))
                    })?
                }
            };
            if desc.data_bytes as usize != expected_data_bytes {
                return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                    "Column '{}' data_bytes {} != expected {}",
                    desc.name_as_str(),
                    desc.data_bytes,
                    expected_data_bytes
                ))));
            }
            let data_start = desc.data_offset as usize;
            let data_end = data_start
                .checked_add(desc.data_bytes as usize)
                .ok_or_else(|| {
                    io::Error::from(ColumnarError::InvalidBounds(format!(
                        "Column '{}' data range overflow",
                        desc.name_as_str()
                    )))
                })?;
            if data_end > payload.len() {
                return Err(io::Error::from(ColumnarError::InvalidBounds(format!(
                    "Column '{}' data end {} exceeds payload len {}",
                    desc.name_as_str(),
                    data_end,
                    payload.len()
                ))));
            }
            let bm_start = desc.null_bitmap_offset as usize;
            let bm_end = bm_start.checked_add(bitmap_len).ok_or_else(|| {
                io::Error::from(ColumnarError::InvalidBounds(format!(
                    "Column '{}' null bitmap range overflow",
                    desc.name_as_str()
                )))
            })?;
            if bm_end > payload.len() {
                return Err(io::Error::from(ColumnarError::InvalidBounds(format!(
                    "Column '{}' null bitmap end {} exceeds payload len {}",
                    desc.name_as_str(),
                    bm_end,
                    payload.len()
                ))));
            }
        }

        validate_layout_directory(layout, header, descriptors, payload, record_count, stride)?;

        Ok(Self {
            header,
            descriptors,
            payload,
        })
    }

    pub fn layout(&self) -> ColumnarLayout {
        // Parse already rejected unknown tags/flags.
        self.header
            .layout()
            .expect("parsed columnar layout is valid")
    }

    /// Finds descriptor for a given column name.
    pub fn find_column(&self, name: &str) -> Option<&'a ColumnDescriptor> {
        self.descriptors.iter().find(|d| d.name_as_str() == name)
    }

    /// Checks if a column's min/max bounds allow pruning for a target range `[query_min, query_max]`.
    /// Returns true if the column can be safely skipped (no possible matches).
    pub fn can_prune_column(&self, name: &str, query_min: f64, query_max: f64) -> bool {
        if let Some(desc) = self.find_column(name) {
            // Disjoint intervals: [min_val, max_val] does not overlap [query_min, query_max]
            desc.max_value < query_min || desc.min_value > query_max
        } else {
            false
        }
    }

    /// Fallible validity check for `row_idx` on `desc`. Rejects out-of-range row indices,
    /// invalid `nullable` values, and out-of-bounds null bitmap addresses without panicking.
    pub fn try_is_valid(&self, desc: &ColumnDescriptor, row_idx: usize) -> io::Result<bool> {
        if desc.nullable > 1 {
            return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                "Invalid nullable flag {}",
                desc.nullable
            ))));
        }
        if row_idx >= self.header.record_count as usize {
            return Err(io::Error::from(ColumnarError::InvalidBounds(format!(
                "row_idx {} >= record_count {}",
                row_idx, self.header.record_count
            ))));
        }
        if desc.nullable == 0 || desc.null_count == 0 {
            return Ok(true);
        }
        let byte_offset = (desc.null_bitmap_offset as usize)
            .checked_add(row_idx / 8)
            .ok_or_else(|| {
                io::Error::from(ColumnarError::InvalidBounds(
                    "null bitmap offset overflow".to_string(),
                ))
            })?;
        let byte = *self.payload.get(byte_offset).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidBounds(
                "null bitmap offset out of bounds".to_string(),
            ))
        })?;
        Ok((byte & (1 << (row_idx % 8))) != 0)
    }

    /// Checks if a value at `row_idx` is valid (not null) for column `desc`.
    /// Never panics on invalid descriptors or out-of-bounds offsets (returns `false`).
    pub fn is_valid(&self, desc: &ColumnDescriptor, row_idx: usize) -> bool {
        self.try_is_valid(desc, row_idx).unwrap_or(false)
    }

    fn column_index(&self, desc: &ColumnDescriptor) -> io::Result<usize> {
        self.descriptors
            .iter()
            .position(|d| std::ptr::eq(d, desc))
            .ok_or_else(|| {
                io::Error::from(ColumnarError::InvalidColumn(
                    "descriptor does not belong to this tile".to_string(),
                ))
            })
    }

    /// Raw bytes of one cell. MiniBlock jumps via the block directory;
    /// FullZip slices the interleaved row. Out-of-range rows error.
    pub fn read_cell(&self, desc: &ColumnDescriptor, row_idx: usize) -> io::Result<&'a [u8]> {
        let record_count = self.header.record_count as usize;
        if row_idx >= record_count {
            return Err(io::Error::from(ColumnarError::InvalidBounds(format!(
                "row_idx {} >= record_count {}",
                row_idx, record_count
            ))));
        }
        let dtype = ColumnDataType::from_u16(desc.data_type).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidColumn(format!(
                "Unknown column data_type {}",
                desc.data_type
            )))
        })?;
        let width = dtype.element_width();
        let start = match self.layout() {
            ColumnarLayout::LegacyFlat => (desc.data_offset as usize)
                .checked_add(row_idx * width)
                .ok_or_else(|| bounds_err("cell offset overflow"))?,
            ColumnarLayout::MiniBlock => {
                let block = row_idx / COLUMNAR_MINI_BLOCK_ROWS;
                let dir = desc.data_offset as usize + block * 8;
                let block_offset = read_u32_le(self.payload, dir)? as usize;
                block_offset
                    .checked_add((row_idx % COLUMNAR_MINI_BLOCK_ROWS) * width)
                    .ok_or_else(|| bounds_err("cell offset overflow"))?
            }
            ColumnarLayout::FullZip => {
                let idx = self.column_index(desc)?;
                let col_offset: usize = self.descriptors[..idx]
                    .iter()
                    .map(|d| {
                        ColumnDataType::from_u16(d.data_type)
                            .map(|t| t.element_width())
                            .unwrap_or(0)
                    })
                    .sum();
                let _stride: usize = self
                    .descriptors
                    .iter()
                    .map(|d| {
                        ColumnDataType::from_u16(d.data_type)
                            .map(|t| t.element_width())
                            .unwrap_or(0)
                    })
                    .sum();
                let region = desc.data_offset as usize;
                let row_rel = read_u32_le(self.payload, region + row_idx * 4)? as usize;
                region
                    .checked_add(align8((record_count + 1) * 4))
                    .and_then(|r| r.checked_add(row_rel))
                    .and_then(|r| r.checked_add(col_offset))
                    .ok_or_else(|| bounds_err("cell offset overflow"))?
            }
        };
        self.payload
            .get(start..start + width)
            .ok_or_else(|| bounds_err("cell out of bounds"))
    }

    /// All cells of one row, in descriptor order.
    pub fn read_row(&self, row_idx: usize) -> io::Result<Vec<&'a [u8]>> {
        self.descriptors
            .iter()
            .map(|desc| self.read_cell(desc, row_idx))
            .collect()
    }

    /// Logical column bytes in row order, for any layout.
    pub fn read_column_bytes(&self, desc: &ColumnDescriptor) -> io::Result<Vec<u8>> {
        let record_count = self.header.record_count as usize;
        if self.layout() == ColumnarLayout::LegacyFlat {
            return Ok(self.read_column_data(desc)?.to_vec());
        }
        let width = ColumnDataType::from_u16(desc.data_type)
            .ok_or_else(|| {
                io::Error::from(ColumnarError::InvalidColumn(format!(
                    "Unknown column data_type {}",
                    desc.data_type
                )))
            })?
            .element_width();
        let mut out = Vec::with_capacity(record_count * width);
        for row in 0..record_count {
            out.extend_from_slice(self.read_cell(desc, row)?);
        }
        Ok(out)
    }

    /// Zero-copy read of a column's contiguous raw data slice.
    /// Only `LegacyFlat` columns are contiguous; other layouts error
    /// explicitly instead of returning directory/row bytes as values.
    pub fn read_column_data(&self, desc: &ColumnDescriptor) -> io::Result<&'a [u8]> {
        if self.layout() != ColumnarLayout::LegacyFlat {
            return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                "column '{}' is not contiguous in {:?} layout; use read_column_bytes",
                desc.name_as_str(),
                self.layout()
            ))));
        }
        let start = desc.data_offset as usize;
        let end = start.checked_add(desc.data_bytes as usize).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidBounds(
                "Column data range overflow".to_string(),
            ))
        })?;
        self.payload.get(start..end).ok_or_else(|| {
            io::Error::from(ColumnarError::InvalidBounds(
                "Column data out of bounds".to_string(),
            ))
        })
    }

    /// Typed slice access for primitive column data.
    pub fn read_column_slice<T: Pod>(&self, desc: &ColumnDescriptor) -> io::Result<&'a [T]> {
        let bytes = self.read_column_data(desc)?;
        bytemuck::try_cast_slice(bytes).map_err(|e| {
            io::Error::from(ColumnarError::InvalidColumn(format!(
                "Cast failed for column slice: {}",
                e
            )))
        })
    }

    /// Verifies the cryptographic SHA-256 hash of a column descriptor against on-disk bytes.
    pub fn verify_column_hash(&self, desc: &ColumnDescriptor) -> bool {
        let Ok(data) = self.read_column_bytes(desc) else {
            return false;
        };
        let num_records = self.header.record_count as usize;
        let bitmap_len = num_records.div_ceil(8);
        let bm_start = desc.null_bitmap_offset as usize;
        let Some(bm_end) = bm_start.checked_add(bitmap_len) else {
            return false;
        };
        let Some(null_map) = self.payload.get(bm_start..bm_end) else {
            return false;
        };

        let mut hasher = Sha256::new();
        hasher.update(&data);
        hasher.update(null_map);
        let actual_hash: [u8; 32] = hasher.finalize().into();
        actual_hash == desc.column_hash
    }
}

fn bounds_err(msg: &str) -> io::Error {
    io::Error::from(ColumnarError::InvalidBounds(msg.to_string()))
}

fn read_u32_le(payload: &[u8], offset: usize) -> io::Result<u32> {
    let bytes = payload
        .get(offset..offset + 4)
        .ok_or_else(|| bounds_err("directory entry out of bounds"))?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("4 bytes")))
}

fn validate_layout_directory(
    layout: ColumnarLayout,
    header: &ColumnarTileHeader,
    descriptors: &[ColumnDescriptor],
    payload: &[u8],
    record_count: usize,
    stride: usize,
) -> io::Result<()> {
    match layout {
        ColumnarLayout::LegacyFlat => Ok(()),
        ColumnarLayout::MiniBlock => {
            for desc in descriptors {
                let width = ColumnDataType::from_u16(desc.data_type)
                    .expect("validated data_type")
                    .element_width();
                let region = desc.data_offset as usize;
                if region % 8 != 0 {
                    return Err(bounds_err("MiniBlock region is not 8-byte aligned"));
                }
                let blocks = mini_block_count(record_count);
                let mut expected_rel = blocks * 8;
                for b in 0..blocks {
                    let rows =
                        COLUMNAR_MINI_BLOCK_ROWS.min(record_count - b * COLUMNAR_MINI_BLOCK_ROWS);
                    expected_rel = align8(expected_rel);
                    let block_offset = read_u32_le(payload, region + b * 8)? as usize;
                    let dir_rows = read_u32_le(payload, region + b * 8 + 4)? as usize;
                    if dir_rows != rows || block_offset != region + expected_rel {
                        return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                            "MiniBlock directory mismatch for '{}' block {}: offset {} rows {}",
                            desc.name_as_str(),
                            b,
                            block_offset,
                            dir_rows
                        ))));
                    }
                    expected_rel += rows * width;
                }
            }
            Ok(())
        }
        ColumnarLayout::FullZip => {
            let region = header.directory_offset() as usize;
            if region % 8 != 0 {
                return Err(bounds_err("FullZip region is not 8-byte aligned"));
            }
            for desc in descriptors {
                if desc.data_offset as usize != region {
                    return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                        "FullZip column '{}' data_offset {} != directory_offset {}",
                        desc.name_as_str(),
                        desc.data_offset,
                        region
                    ))));
                }
            }
            if descriptors.is_empty() {
                // Region still must exist and be in bounds.
                let len = fullzip_region_len(record_count, 0)
                    .ok_or_else(|| bounds_err("FullZip region length overflow"))?;
                if !matches!(region.checked_add(len), Some(end) if end <= payload.len()) {
                    return Err(bounds_err("FullZip region out of bounds"));
                }
            }
            for i in 0..=record_count {
                let entry = read_u32_le(payload, region + i * 4)? as usize;
                if entry != i * stride {
                    return Err(io::Error::from(ColumnarError::InvalidColumn(format!(
                        "FullZip row-offset index mismatch at row {}: {} != {}",
                        i,
                        entry,
                        i * stride
                    ))));
                }
            }
            Ok(())
        }
    }
}
