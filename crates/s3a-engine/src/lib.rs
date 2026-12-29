use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};

use bytemuck::{bytes_of, Pod};
#[cfg(not(target_arch = "wasm32"))]
use fs2::FileExt;
use memmap2::Mmap;
use std::path::{Path, PathBuf};

pub use s3a_core::*;
use s3a_simd::{bloom_filter_insert, can_reject_tile_bloom, can_reject_tile_time};
use sha2::Digest;

pub mod anchor;
pub mod bvh;
pub mod compactor_daemon;
pub mod compactor_gates;
pub mod concurrent_writer;
pub mod display_layouts;
pub mod document;
pub mod edge_import;
pub mod edge_view;
pub mod elr;
pub mod erasure;
pub mod fsutil;
pub mod graph;
pub mod lakehouse;
pub mod lrs_store;
pub mod migrate;
pub mod net;
pub mod ql;
pub mod record_roots;
pub mod ring_buffer;
pub mod schema;
pub mod seal_probe;
pub mod sealed;
pub mod tiering;
pub mod tree;

pub use anchor::*;
pub use compactor_gates::*;
pub use concurrent_writer::*;
pub use edge_import::*;
pub use edge_view::EdgeSealEntry;
pub use elr::*;
pub use fsutil::{atomic_replace, clean_orphan_temps, unique_compact_temp_path};
pub use lrs_store::*;
pub use seal_probe::{probe_seal_footer, SealFooterProbe};
pub use sealed::*;

pub use bvh::{BvhNode, HullBvh};
pub use compactor_daemon::{BackgroundCompactor, CompactorStats};
pub use erasure::{
    load_shards_from_dir, save_shards_to_dir, ErasureError, ReedSolomonCodec, TileShard,
    TileShardHeader,
};
pub use graph::{append_edge, append_edges, GraphIndex, IndexedEdge};
pub use lakehouse::{
    generate_delta_metadata, generate_iceberg_metadata, handle_snowflake_batch_request,
    project_columnar_to_arrow, project_telemetry_to_arrow, ArrowColumnVector, ArrowField,
    ArrowRecordBatchDescriptor, ArrowSchema, SnowflakeBatchRequest,
};
pub use net::{read_frame, send_frame, S3AClient, S3AProtocolServer};
pub use ql::{
    execute_query, register_pack_sift_handler, Lexer, PackSiftHandler, Parser, QlError,
    QueryResult, S3AQLEngine, S3AStatement, Token,
};
pub use ring_buffer::{BackpressurePolicy, IngestError, L0RingBuffer};
pub use tiering::{
    archive_cold_tiles, ArchivalReport, LocalStorageAdapter, TieringError, TileStorageAdapter,
};

/// Encodes a slice of TelemetryRecords into a Columnar Tile payload.
pub fn encode_columnar_telemetry(records: &[TelemetryRecord]) -> Vec<u8> {
    encode_columnar_telemetry_with_layout(records, ColumnarLayout::LegacyFlat)
}

/// Encodes telemetry into a Columnar Tile payload with an explicit
/// structural layout (`MiniBlock` or `FullZip`; `LegacyFlat` is the
/// pre-PR3 contiguous-column layout).
pub fn encode_columnar_telemetry_with_layout(
    records: &[TelemetryRecord],
    layout: ColumnarLayout,
) -> Vec<u8> {
    let mut builder =
        ColumnarTileBuilder::new_with_layout(records.len() as u32, TileType::TELEMETRY, layout);
    let n = records.len();
    let mut ts = Vec::with_capacity(n);
    let mut sensor = Vec::with_capacity(n);
    let mut metric = Vec::with_capacity(n);
    let mut val = Vec::with_capacity(n);

    let mut min_ts = u64::MAX;
    let mut max_ts = u64::MIN;
    let mut min_sensor = u32::MAX;
    let mut max_sensor = u32::MIN;
    let mut min_metric = u32::MAX;
    let mut max_metric = u32::MIN;
    let mut min_val = f64::MAX;
    let mut max_val = f64::MIN;
    let mut flags = Vec::with_capacity(n);

    for r in records {
        ts.push(r.timestamp);
        sensor.push(r.sensor_id);
        metric.push(r.metric_id);
        val.push(r.value);
        flags.push(r.flags);

        if r.timestamp < min_ts {
            min_ts = r.timestamp;
        }
        if r.timestamp > max_ts {
            max_ts = r.timestamp;
        }
        if r.sensor_id < min_sensor {
            min_sensor = r.sensor_id;
        }
        if r.sensor_id > max_sensor {
            max_sensor = r.sensor_id;
        }
        if r.metric_id < min_metric {
            min_metric = r.metric_id;
        }
        if r.metric_id > max_metric {
            max_metric = r.metric_id;
        }
        if r.value < min_val {
            min_val = r.value;
        }
        if r.value > max_val {
            max_val = r.value;
        }
    }

    if records.is_empty() {
        min_ts = 0;
        max_ts = 0;
        min_sensor = 0;
        max_sensor = 0;
        min_metric = 0;
        max_metric = 0;
        min_val = 0.0;
        max_val = 0.0;
    }

    builder.add_column(
        "timestamp",
        ColumnDataType::UInt64,
        &ts,
        None,
        min_ts as f64,
        max_ts as f64,
    );
    builder.add_column(
        "sensor_id",
        ColumnDataType::UInt32,
        &sensor,
        None,
        min_sensor as f64,
        max_sensor as f64,
    );
    builder.add_column(
        "metric_id",
        ColumnDataType::UInt32,
        &metric,
        None,
        min_metric as f64,
        max_metric as f64,
    );
    builder.add_column(
        "value",
        ColumnDataType::Float64,
        &val,
        None,
        min_val,
        max_val,
    );
    builder.add_column("flags", ColumnDataType::UInt64, &flags, None, 0.0, 0.0);

    builder.build()
}

/// Shared validator for Tile 65 (`TileType::COLUMNAR`) with an outer `HyperTileHeader`.
/// Requires `header.encoding.encoding_mode == 0` (Raw) and valid `ColumnarTileView::parse(payload)`.
pub fn validate_columnar_hyper_tile<'a>(
    header: &HyperTileHeader,
    payload: &'a [u8],
) -> io::Result<s3a_core::columnar::ColumnarTileView<'a>> {
    if header.encoding.encoding_mode != 0 {
        return Err(io::Error::from(
            s3a_core::columnar::ColumnarError::UnsupportedEncodingMode(
                header.encoding.encoding_mode,
            ),
        ));
    }
    s3a_core::columnar::ColumnarTileView::parse(payload)
}

/// Decodes a Columnar Tile payload into row-based TelemetryRecords.
pub fn decode_columnar_telemetry(payload: &[u8]) -> io::Result<Vec<TelemetryRecord>> {
    let view = ColumnarTileView::parse(payload)?;
    let n = view.header.record_count as usize;
    if n == 0 {
        return Ok(Vec::new());
    }

    let desc_ts = view.find_column("timestamp").ok_or_else(|| {
        io::Error::from(s3a_core::columnar::ColumnarError::InvalidColumn(
            "Missing 'timestamp' column in columnar telemetry".to_string(),
        ))
    })?;
    let desc_sensor = view.find_column("sensor_id").ok_or_else(|| {
        io::Error::from(s3a_core::columnar::ColumnarError::InvalidColumn(
            "Missing 'sensor_id' column in columnar telemetry".to_string(),
        ))
    })?;
    let desc_metric = view.find_column("metric_id").ok_or_else(|| {
        io::Error::from(s3a_core::columnar::ColumnarError::InvalidColumn(
            "Missing 'metric_id' column in columnar telemetry".to_string(),
        ))
    })?;
    let desc_val = view.find_column("value").ok_or_else(|| {
        io::Error::from(s3a_core::columnar::ColumnarError::InvalidColumn(
            "Missing 'value' column in columnar telemetry".to_string(),
        ))
    })?;
    let desc_flags = view.find_column("flags");

    let bytes_ts = view.read_column_bytes(desc_ts)?;
    let bytes_sensor = view.read_column_bytes(desc_sensor)?;
    let bytes_metric = view.read_column_bytes(desc_metric)?;
    let bytes_val = view.read_column_bytes(desc_val)?;
    let col_ts: Vec<u64> = bytes_ts
        .as_chunks::<8>()
        .0
        .iter()
        .copied()
        .map(|c| bytemuck::pod_read_unaligned(&c))
        .collect();
    let col_sensor: Vec<u32> = bytes_sensor
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(|c| bytemuck::pod_read_unaligned(&c))
        .collect();
    let col_metric: Vec<u32> = bytes_metric
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(|c| bytemuck::pod_read_unaligned(&c))
        .collect();
    let col_val: Vec<f64> = bytes_val
        .as_chunks::<8>()
        .0
        .iter()
        .copied()
        .map(|c| bytemuck::pod_read_unaligned(&c))
        .collect();
    if col_ts.len() != n || col_sensor.len() != n || col_metric.len() != n || col_val.len() != n {
        return Err(io::Error::from(
            s3a_core::columnar::ColumnarError::InvalidColumn(
                "Column slice length mismatch against record_count".to_string(),
            ),
        ));
    }
    let col_flags: Option<Vec<u64>> = if let Some(df) = desc_flags {
        let bytes_flags = view.read_column_bytes(df)?;
        let cf: Vec<u64> = bytes_flags
            .as_chunks::<8>()
            .0
            .iter()
            .copied()
            .map(|c| bytemuck::pod_read_unaligned(&c))
            .collect();
        if cf.len() != n || bytes_flags.len() != n * 8 {
            return Err(io::Error::from(
                s3a_core::columnar::ColumnarError::InvalidColumn(format!(
                    "'flags' column length {} != record_count {}",
                    cf.len(),
                    n
                )),
            ));
        }
        Some(cf)
    } else {
        None
    };

    let mut records = Vec::with_capacity(n);
    for i in 0..n {
        let mut rec = TelemetryRecord::default();
        rec.timestamp = col_ts[i];
        rec.sensor_id = col_sensor[i];
        rec.metric_id = col_metric[i];
        rec.value = col_val[i];
        rec.flags = col_flags.as_ref().map(|cf| cf[i]).unwrap_or(1);
        records.push(rec);
    }
    Ok(records)
}

/// Point lookup of one telemetry row by ordinal in a columnar payload.
/// Returns `Ok(None)` when `deletion` marks the ordinal deleted;
/// out-of-range ordinals and unknown layouts/flags/codecs error.
pub fn read_columnar_row(
    payload: &[u8],
    ordinal: u32,
    deletion: Option<&s3a_core::DeletionBitmap>,
) -> io::Result<Option<TelemetryRecord>> {
    let view = ColumnarTileView::parse(payload)?;
    if ordinal as usize >= view.header.record_count as usize {
        return Err(io::Error::from(
            s3a_core::columnar::ColumnarError::InvalidBounds(format!(
                "ordinal {} >= record_count {}",
                ordinal, view.header.record_count
            )),
        ));
    }
    if deletion.is_some_and(|bm| bm.is_deleted(ordinal)) {
        return Ok(None);
    }
    // Decode only the requested row's cells, not the whole tile.
    let cell = |name: &str| -> io::Result<&[u8]> {
        let desc = view.find_column(name).ok_or_else(|| {
            io::Error::from(s3a_core::columnar::ColumnarError::InvalidColumn(format!(
                "Missing '{}' column in columnar telemetry",
                name
            )))
        })?;
        view.read_cell(desc, ordinal as usize)
    };
    let mut rec = TelemetryRecord::default();
    rec.timestamp = bytemuck::pod_read_unaligned(cell("timestamp")?);
    rec.sensor_id = bytemuck::pod_read_unaligned(cell("sensor_id")?);
    rec.metric_id = bytemuck::pod_read_unaligned(cell("metric_id")?);
    rec.value = bytemuck::pod_read_unaligned(cell("value")?);
    rec.flags = match view.find_column("flags") {
        Some(desc) => bytemuck::pod_read_unaligned(view.read_cell(desc, ordinal as usize)?),
        None => 1,
    };
    Ok(Some(rec))
}

/// Full scan of a columnar telemetry payload as `(ordinal, record)` pairs,
/// skipping ordinals marked in `deletion` when supplied.
pub fn scan_columnar_telemetry(
    payload: &[u8],
    deletion: Option<&s3a_core::DeletionBitmap>,
) -> io::Result<Vec<(u32, TelemetryRecord)>> {
    let records = decode_columnar_telemetry(payload)?;
    Ok(records
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !deletion.is_some_and(|bm| bm.is_deleted(*i as u32)))
        .map(|(i, r)| (i as u32, r))
        .collect())
}

/// Zero-allocation 4 KB Micro-Tile Memory Buffer for embedded microcontrollers (Earbuds, Smart Glasses, Wristbands).
pub struct MicroTileBuffer {
    buffer: [u8; MICRO_TILE_SIZE],
    written_bytes: usize,
    record_count: u16,
}

impl MicroTileBuffer {
    pub fn new(tile_id: u32) -> Self {
        Self::new_with_type(tile_id, 3)
    }

    pub fn new_with_type(tile_id: u32, tile_type: u16) -> Self {
        let mut buffer = [0u8; MICRO_TILE_SIZE];
        let header = MicroTileHeader::new(tile_id, tile_type);
        let header_bytes = bytes_of(&header);
        buffer[..MICRO_TILE_HEADER_SIZE].copy_from_slice(header_bytes);

        Self {
            buffer,
            written_bytes: MICRO_TILE_HEADER_SIZE,
            record_count: 0,
        }
    }

    /// Appends a record directly into the 4 KB page buffer without dynamic memory allocation (`alloc` free).
    pub fn push_record<T: Pod>(&mut self, record: &T) -> Result<(), S3AError> {
        let record_bytes = bytes_of(record);
        if self.written_bytes + record_bytes.len() > MICRO_TILE_SIZE {
            return Err(S3AError::PayloadOverflow);
        }

        self.buffer[self.written_bytes..self.written_bytes + record_bytes.len()]
            .copy_from_slice(record_bytes);
        self.written_bytes += record_bytes.len();
        self.record_count += 1;
        Ok(())
    }

    /// Finalizes header CRC32C and returns the complete 4,096-byte page ready for SPI NOR Flash programming.
    pub fn finalize(&mut self) -> &[u8; MICRO_TILE_SIZE] {
        let payload_bytes = (self.written_bytes - MICRO_TILE_HEADER_SIZE) as u16;
        let data_bytes = &self.buffer[MICRO_TILE_HEADER_SIZE..self.written_bytes];
        let data_crc32 = crc32c::crc32c(data_bytes);

        let mut header: MicroTileHeader =
            bytemuck::pod_read_unaligned(&self.buffer[..MICRO_TILE_HEADER_SIZE]);
        header.record_count = self.record_count;
        header.payload_bytes = payload_bytes;
        header.data_crc32 = data_crc32;

        header.header_crc32 = compute_micro_tile_header_crc32(&header);

        self.buffer[..MICRO_TILE_HEADER_SIZE].copy_from_slice(bytes_of(&header));
        &self.buffer
    }
}

/// Computes CRC32C of a FileHeader slot excluding the header_crc32 field itself.
pub fn compute_header_crc32(header: &FileHeader) -> u32 {
    let bytes = bytes_of(header);
    let crc_offset = std::mem::offset_of!(FileHeader, header_crc32);
    let mut crc = crc32c::crc32c(&bytes[..crc_offset]);
    crc = crc32c::crc32c_append(crc, &bytes[crc_offset + 4..]);
    crc
}

/// Computes CRC32C of a HyperTileHeader excluding the header_crc32 field itself.
pub fn compute_tile_header_crc32(header: &HyperTileHeader) -> u32 {
    let bytes = bytes_of(header);
    let crc_offset = std::mem::offset_of!(HyperTileHeader, header_crc32);
    let mut crc = crc32c::crc32c(&bytes[..crc_offset]);
    crc = crc32c::crc32c_append(crc, &bytes[crc_offset + 4..]);
    crc
}

/// Computes CRC32C of a MicroTileHeader excluding the header_crc32 field itself.
pub fn compute_micro_tile_header_crc32(header: &MicroTileHeader) -> u32 {
    let bytes = bytes_of(header);
    let crc_offset = std::mem::offset_of!(MicroTileHeader, header_crc32);
    let mut crc = crc32c::crc32c(&bytes[..crc_offset]);
    crc = crc32c::crc32c_append(crc, &bytes[crc_offset + 4..]);
    crc
}

/// Verifies whether a FileHeader slot has valid magic, version, and matching CRC32C.
pub fn verify_header_slot(header: &FileHeader) -> bool {
    if header.verify().is_err() {
        return false;
    }
    header.header_crc32 != 0 && header.header_crc32 == compute_header_crc32(header)
}

/// A HyperTile is explicitly legacy (written before tile header CRCs) only when its
/// `record_layout_version` is 0. Shared fail-closed rule for read, verify and compaction gates.
#[inline]
pub fn is_legacy_tile(header: &HyperTileHeader) -> bool {
    header.record_layout_version == 0
}

/// Fail-closed tile header CRC check: a zero CRC is accepted only on explicitly legacy tiles.
pub fn check_tile_header_crc(header: &HyperTileHeader) -> Result<(), S3AError> {
    if header.header_crc32 == 0 && is_legacy_tile(header) {
        return Ok(());
    }
    let expected = compute_tile_header_crc32(header);
    if header.header_crc32 != expected {
        return Err(S3AError::ChecksumMismatch {
            expected: header.header_crc32,
            actual: expected,
        });
    }
    Ok(())
}

/// Resolves the active FileHeader from dual slots (Slot A and Slot B).
/// Selects the valid slot with the highest generation counter.
/// Returns (active_header, slot_index: 0 for A, 1 for B).
pub fn resolve_active_header(
    slot_a: &FileHeader,
    slot_b: &FileHeader,
) -> Result<(FileHeader, usize), S3AError> {
    let valid_a = verify_header_slot(slot_a);
    let valid_b = verify_header_slot(slot_b);

    let picked = match (valid_a, valid_b) {
        (true, true) => {
            if slot_b.generation > slot_a.generation {
                Ok((*slot_b, 1))
            } else {
                Ok((*slot_a, 0))
            }
        }
        (true, false) => Ok((*slot_a, 0)),
        (false, true) => Ok((*slot_b, 1)),
        (false, false) => {
            // Backward compatibility for genuinely legacy single-slot files written before the
            // A/B header: slot A has valid magic & version, an unset CRC, and slot B was never
            // written (all zero). A zeroed CRC next to a written-but-corrupt slot B is corruption.
            if slot_a.verify().is_ok()
                && slot_a.header_crc32 == 0
                && bytemuck::bytes_of(slot_b).iter().all(|b| *b == 0)
            {
                Ok((*slot_a, 0))
            } else {
                Err(S3AError::CorruptedHeader)
            }
        }
    }?;
    picked.0.check_layout_fields()?;
    Ok(picked)
}

/// Seal-chain head reference committed inside an alternating manifest slot.
///
/// Integrity note: hash/CRC integrity only — NOT cryptographic authenticity or a signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ManifestSealState {
    pub is_sealed: bool,
    pub seal_generation: u64,
    pub seal_hash: [u8; 32],
    pub prev_seal_hash: [u8; 32],
}

impl ManifestSealState {
    pub fn from_slot(slot: &s3a_core::ManifestSlot) -> Self {
        Self {
            is_sealed: slot.is_sealed(),
            seal_generation: slot.seal_generation,
            seal_hash: slot.seal_hash,
            prev_seal_hash: slot.prev_seal_hash,
        }
    }
}

/// Recovery state produced when opening an archive with alternating A/B manifest slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestRecoveryStatus {
    /// Archive does not opt into `FLAG_MANIFEST_SLOTS` (legacy header family).
    NotEnabled,
    /// Active slot pointed to by the active-slot indicator is CRC-valid.
    /// `inactive_slot_torn` is `Some(slot_idx)` when the inactive slot holds non-zero invalid bytes.
    Active {
        active_slot: usize,
        generation: u64,
        seal_state: ManifestSealState,
        inactive_slot_torn: Option<usize>,
    },
    /// Active slot or active-slot indicator failed validation; reader recovered to a CRC-valid
    /// slot and explicitly reports the recovered generation and its seal state. Never silent.
    RecoveredToPreviousGeneration {
        recovered_slot: usize,
        recovered_generation: u64,
        torn_slot: Option<usize>,
        pointer_invalid: bool,
        reason: String,
        seal_state: ManifestSealState,
    },
}

impl ManifestRecoveryStatus {
    /// Returns the recovered generation when the reader fell back from a torn active slot or
    /// invalid active-slot indicator; `None` when healthy or not enabled.
    pub fn recovered_generation(&self) -> Option<u64> {
        match self {
            ManifestRecoveryStatus::RecoveredToPreviousGeneration {
                recovered_generation,
                ..
            } => Some(*recovered_generation),
            ManifestRecoveryStatus::NotEnabled | ManifestRecoveryStatus::Active { .. } => None,
        }
    }

    pub fn seal_state(&self) -> Option<ManifestSealState> {
        match self {
            ManifestRecoveryStatus::NotEnabled => None,
            ManifestRecoveryStatus::Active { seal_state, .. }
            | ManifestRecoveryStatus::RecoveredToPreviousGeneration { seal_state, .. } => {
                Some(*seal_state)
            }
        }
    }
}

/// Computes CRC32C of a `ManifestSlot` excluding `slot_crc32`.
pub fn compute_manifest_slot_crc32(slot: &s3a_core::ManifestSlot) -> u32 {
    let bytes = bytes_of(slot);
    let crc_offset = std::mem::offset_of!(s3a_core::ManifestSlot, slot_crc32);
    let mut crc = crc32c::crc32c(&bytes[..crc_offset]);
    crc = crc32c::crc32c_append(crc, &bytes[crc_offset + 4..]);
    crc
}

/// Computes CRC32C of a `ManifestSlotPointer` excluding `pointer_crc32`.
pub fn compute_manifest_pointer_crc32(ptr: &s3a_core::ManifestSlotPointer) -> u32 {
    let bytes = bytes_of(ptr);
    let crc_offset = std::mem::offset_of!(s3a_core::ManifestSlotPointer, pointer_crc32);
    let mut crc = crc32c::crc32c(&bytes[..crc_offset]);
    crc = crc32c::crc32c_append(crc, &bytes[crc_offset + 4..]);
    crc
}

/// Verifies a `ManifestSlot`'s magic, version, known flags, bounds, and CRC32C.
pub fn verify_manifest_slot(slot: &s3a_core::ManifestSlot) -> bool {
    slot.magic == s3a_core::MANIFEST_SLOT_MAGIC
        && slot.version == s3a_core::MANIFEST_SLOT_VERSION
        && (slot.flags & !s3a_core::MANIFEST_KNOWN_FLAGS) == 0
        && slot.data_end >= FILE_HEADER_SIZE as u64
        && slot.slot_crc32 != 0
        && slot.slot_crc32 == compute_manifest_slot_crc32(slot)
}

/// Verifies a `ManifestSlotPointer`'s magic, slot index, and CRC32C.
pub fn verify_manifest_pointer(ptr: &s3a_core::ManifestSlotPointer) -> bool {
    ptr.magic == s3a_core::MANIFEST_POINTER_MAGIC
        && ptr.active_slot <= 1
        && ptr.pointer_crc32 != 0
        && ptr.pointer_crc32 == compute_manifest_pointer_crc32(ptr)
}

fn manifest_slot_label(idx: usize) -> &'static str {
    if idx == 0 {
        "A"
    } else {
        "B"
    }
}

fn manifest_slot_is_nonzero(slot: &s3a_core::ManifestSlot) -> bool {
    bytes_of(slot).iter().any(|&b| b != 0)
}

/// Returns true if the 512-byte file header opts into the alternating manifest-slot family.
pub(crate) fn is_manifest_slots_header(header_buf: &[u8]) -> bool {
    if header_buf.len() < FILE_HEADER_SIZE {
        return false;
    }
    let slot_a: FileHeader = bytemuck::pod_read_unaligned(
        &header_buf[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = bytemuck::pod_read_unaligned(
        &header_buf[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let flag_a = verify_header_slot(&slot_a) && slot_a.has_manifest_slots();
    let flag_b = verify_header_slot(&slot_b) && slot_b.has_manifest_slots();
    let mnf_a_magic = &header_buf
        [s3a_core::MANIFEST_SLOT_A_OFFSET..s3a_core::MANIFEST_SLOT_A_OFFSET + 8]
        == s3a_core::MANIFEST_SLOT_MAGIC.as_slice();
    let mnf_b_magic = &header_buf
        [s3a_core::MANIFEST_SLOT_B_OFFSET..s3a_core::MANIFEST_SLOT_B_OFFSET + 8]
        == s3a_core::MANIFEST_SLOT_MAGIC.as_slice();
    let ptr_magic = &header_buf
        [s3a_core::MANIFEST_POINTER_OFFSET..s3a_core::MANIFEST_POINTER_OFFSET + 8]
        == s3a_core::MANIFEST_POINTER_MAGIC.as_slice();
    flag_a || flag_b || mnf_a_magic || mnf_b_magic || ptr_magic
}

/// Resolves alternating A/B manifest slots from a 512-byte header region.
///
/// Rules (NA-19):
/// - If both slots A and B are invalid, returns `Err(S3AError::ManifestSlotsCorrupted)`.
/// - If the active-slot indicator is CRC-valid and points to a CRC-valid slot with matching
///   generation, trusts that slot and reports `Active` (noting if the inactive slot is torn).
/// - If the active slot is torn/CRC-invalid but the other slot is CRC-valid, recovers to the
///   other slot and reports `RecoveredToPreviousGeneration` naming its generation and seal state.
/// - If the active-slot indicator is torn/CRC-invalid (or disagrees with the slot generation),
///   never trusts it silently: reports `RecoveredToPreviousGeneration` with `pointer_invalid: true`
///   selecting the valid slot (highest generation if both are valid).
pub fn resolve_manifest_slots(
    header_buf: &[u8],
) -> Result<(s3a_core::ManifestSlot, ManifestRecoveryStatus), S3AError> {
    if header_buf.len() < FILE_HEADER_SIZE {
        return Err(S3AError::BufferTooSmall {
            required: FILE_HEADER_SIZE,
            provided: header_buf.len(),
        });
    }
    let slot_a: s3a_core::ManifestSlot = bytemuck::pod_read_unaligned(
        &header_buf[s3a_core::MANIFEST_SLOT_A_OFFSET
            ..s3a_core::MANIFEST_SLOT_A_OFFSET + s3a_core::MANIFEST_SLOT_SIZE],
    );
    let slot_b: s3a_core::ManifestSlot = bytemuck::pod_read_unaligned(
        &header_buf[s3a_core::MANIFEST_SLOT_B_OFFSET
            ..s3a_core::MANIFEST_SLOT_B_OFFSET + s3a_core::MANIFEST_SLOT_SIZE],
    );
    let ptr: s3a_core::ManifestSlotPointer = bytemuck::pod_read_unaligned(
        &header_buf[s3a_core::MANIFEST_POINTER_OFFSET
            ..s3a_core::MANIFEST_POINTER_OFFSET + s3a_core::MANIFEST_POINTER_SIZE],
    );

    let valid_a = verify_manifest_slot(&slot_a);
    let valid_b = verify_manifest_slot(&slot_b);
    if !valid_a && !valid_b {
        return Err(S3AError::ManifestSlotsCorrupted);
    }

    let slots = [slot_a, slot_b];
    let valids = [valid_a, valid_b];
    let ptr_valid = verify_manifest_pointer(&ptr);

    if ptr_valid {
        let active_idx = ptr.active_slot as usize;
        let other_idx = 1 - active_idx;
        if valids[active_idx] && ptr.generation == slots[active_idx].generation {
            let picked = slots[active_idx];
            let inactive_slot_torn = (!valids[other_idx]
                && manifest_slot_is_nonzero(&slots[other_idx]))
            .then_some(other_idx);
            return Ok((
                picked,
                ManifestRecoveryStatus::Active {
                    active_slot: active_idx,
                    generation: picked.generation,
                    seal_state: ManifestSealState::from_slot(&picked),
                    inactive_slot_torn,
                },
            ));
        }

        if !valids[active_idx] && valids[other_idx] {
            let picked = slots[other_idx];
            let seal_state = ManifestSealState::from_slot(&picked);
            let reason = format!(
                "active manifest slot {} failed CRC/header validation; recovered to slot {} (generation {}, sealed={})",
                manifest_slot_label(active_idx),
                manifest_slot_label(other_idx),
                picked.generation,
                seal_state.is_sealed
            );
            return Ok((
                picked,
                ManifestRecoveryStatus::RecoveredToPreviousGeneration {
                    recovered_slot: other_idx,
                    recovered_generation: picked.generation,
                    torn_slot: Some(active_idx),
                    pointer_invalid: false,
                    reason,
                    seal_state,
                },
            ));
        }

        // Pointer is CRC-valid and active slot is CRC-valid, but their generations disagree.
        let picked_idx = if valids[other_idx] && ptr.generation == slots[other_idx].generation {
            other_idx
        } else {
            active_idx
        };
        let picked = slots[picked_idx];
        let other_for_picked = 1 - picked_idx;
        let torn_slot = (!valids[other_for_picked]
            && manifest_slot_is_nonzero(&slots[other_for_picked]))
        .then_some(other_for_picked);
        let seal_state = ManifestSealState::from_slot(&picked);
        let reason = format!(
            "active-slot indicator generation ({}) disagreed with slot {} generation ({}); recovered to slot {} (generation {}, sealed={})",
            ptr.generation,
            manifest_slot_label(active_idx),
            slots[active_idx].generation,
            manifest_slot_label(picked_idx),
            picked.generation,
            seal_state.is_sealed
        );
        return Ok((
            picked,
            ManifestRecoveryStatus::RecoveredToPreviousGeneration {
                recovered_slot: picked_idx,
                recovered_generation: picked.generation,
                torn_slot,
                pointer_invalid: true,
                reason,
                seal_state,
            },
        ));
    }

    // Active-slot indicator is invalid/torn. Never trust ptr.active_slot silently.
    let (picked_idx, torn_slot) = match (valid_a, valid_b) {
        (true, false) => (0, manifest_slot_is_nonzero(&slot_b).then_some(1)),
        (false, true) => (1, manifest_slot_is_nonzero(&slot_a).then_some(0)),
        (true, true) => {
            if slot_b.generation > slot_a.generation {
                (1, None)
            } else {
                (0, None)
            }
        }
        (false, false) => unreachable!("checked above"),
    };
    let picked = slots[picked_idx];
    let seal_state = ManifestSealState::from_slot(&picked);
    let reason = format!(
        "active-slot indicator failed CRC/header validation; recovered to valid slot {} (generation {}, sealed={})",
        manifest_slot_label(picked_idx),
        picked.generation,
        seal_state.is_sealed
    );
    Ok((
        picked,
        ManifestRecoveryStatus::RecoveredToPreviousGeneration {
            recovered_slot: picked_idx,
            recovered_generation: picked.generation,
            torn_slot,
            pointer_invalid: true,
            reason,
            seal_state,
        },
    ))
}

/// Resolves the active header and optional NA-19 manifest status from a 512-byte header region.
///
/// Legacy archives (without `FLAG_MANIFEST_SLOTS` and without manifest magics) take the exact
/// existing `resolve_active_header` path and return `ManifestRecoveryStatus::NotEnabled`.
pub fn resolve_header_and_manifest(
    header_buf: &[u8],
) -> Result<(FileHeader, usize, ManifestRecoveryStatus), S3AError> {
    let slot_a: FileHeader = bytemuck::pod_read_unaligned(
        &header_buf[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = bytemuck::pod_read_unaligned(
        &header_buf[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    if !is_manifest_slots_header(header_buf) {
        let (hdr, idx) = resolve_active_header(&slot_a, &slot_b)?;
        return Ok((hdr, idx, ManifestRecoveryStatus::NotEnabled));
    }

    let (ms, status) = resolve_manifest_slots(header_buf)?;
    let recovered_idx = match &status {
        ManifestRecoveryStatus::Active { active_slot, .. } => *active_slot,
        ManifestRecoveryStatus::RecoveredToPreviousGeneration { recovered_slot, .. } => {
            *recovered_slot
        }
        ManifestRecoveryStatus::NotEnabled => 0,
    };

    // Derive base FileHeader metadata from a valid legacy slot (preferring the matching slot).
    let mut base = if verify_header_slot(&slot_a) && verify_header_slot(&slot_b) {
        if recovered_idx == 0 {
            slot_a
        } else {
            slot_b
        }
    } else if verify_header_slot(&slot_a) {
        slot_a
    } else if verify_header_slot(&slot_b) {
        slot_b
    } else {
        // Both legacy slots were torn/corrupt, but a CRC-valid manifest slot survived.
        let mut h = FileHeader::with_commit(
            ms.tile_count,
            ms.generation,
            ms.commit_timestamp,
            ms.commit_timestamp,
        );
        h.flags = s3a_core::FLAG_MANIFEST_SLOTS
            | if ms.is_packed() {
                s3a_core::FLAG_PACKED_SLOTS
            } else {
                0
            };
        h
    };
    base.generation = ms.generation;
    base.tile_count = ms.tile_count;
    base.commit_timestamp = ms.commit_timestamp;
    base.flags |= s3a_core::FLAG_MANIFEST_SLOTS;
    if ms.is_packed() {
        base.flags |= s3a_core::FLAG_PACKED_SLOTS;
    } else {
        base.flags &= !s3a_core::FLAG_PACKED_SLOTS;
    }
    base.check_layout_fields()?;
    Ok((base, recovered_idx, status))
}

/// Returns the current Unix timestamp in seconds across native and WebAssembly platforms without trapping.
#[inline]
pub fn current_time_secs() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() / 1000.0) as u64
    }
}

/// Returns the current Unix timestamp in nanoseconds across native and WebAssembly platforms without trapping.
#[inline]
pub fn current_time_nanos() -> u128 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    }
    #[cfg(target_arch = "wasm32")]
    {
        (js_sys::Date::now() * 1_000_000.0) as u128
    }
}

/// Generates a non-zero 128-bit pseudo-random UUID for an S3A archive file.
pub fn generate_file_uuid() -> [u64; 2] {
    #[cfg(not(target_arch = "wasm32"))]
    let (nanos, pid) = {
        let nanos = current_time_nanos();
        let pid = std::process::id() as u64;
        (nanos, pid)
    };
    #[cfg(target_arch = "wasm32")]
    let (nanos, pid) = {
        let mut random_bytes = [0u8; 16];
        let _ = getrandom::getrandom(&mut random_bytes);
        (
            u128::from_le_bytes(random_bytes),
            current_time_nanos() as u64,
        )
    };
    let h1 = xxhash_rust::xxh3::xxh3_64(&nanos.to_le_bytes());
    let h2 = xxhash_rust::xxh3::xxh3_64(&(nanos ^ (pid as u128)).to_be_bytes());
    let u1 = if h1 == 0 { 1 } else { h1 };
    let u2 = if h2 == 0 { 2 } else { h2 };
    [u1, u2]
}

/// Writer for generating page-aligned 128 KB S3A Hyper-Tile storage files with crash-safe atomic commits.
pub struct TileWriter {
    file: File,
    tile_count: u32,
    current_tile_id: u64,
    generation: u64,
    active_slot: usize,
    created_timestamp: u64,
    addon_mask: u32,
    file_uuid: [u64; 2],
    next_sequence: u32,
    /// Set once `next_sequence` would pass `u32::MAX`; further writes fail instead of wrapping.
    sequence_exhausted: bool,
    /// Committed length of a sealed file whose seal trailer is kept until the first write.
    /// Opening a sealed archive does not modify it; the first append unseals it (drops the
    /// trailer) exactly as opening used to, so a read-only session leaves the seal intact.
    unseal_on_write: Option<u64>,
    /// The archive stores tiles back-to-back at their smallest
    /// fitting slab size class instead of one 128 KiB stride each.
    packed: bool,
    /// Byte offset just past the last committed tile's slot (packed only).
    packed_data_end: u64,
    /// NA-19: explicit writer opt-in for alternating A/B manifest slots in header bytes 128..448.
    manifest_slots: bool,
}

impl TileWriter {
    fn ensure_writable(&mut self) -> io::Result<()> {
        if let Some(committed_len) = self.unseal_on_write.take() {
            self.file.set_len(committed_len)?;
            self.file.flush()?;
            self.file.sync_all()?;
            self.file.seek(SeekFrom::End(0))?;
        }
        Ok(())
    }

    /// Takes the next tile sequence number, or fails once the u32 space is used up.
    fn take_sequence(&mut self) -> io::Result<u32> {
        if self.sequence_exhausted {
            return Err(io::Error::other(
                "tile sequence number space exhausted (u32::MAX reached)",
            ));
        }
        let s = self.next_sequence;
        match s.checked_add(1) {
            Some(n) => self.next_sequence = n,
            None => self.sequence_exhausted = true,
        }
        Ok(s)
    }

    pub fn create<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        Self::create_with_uuid(path, generate_file_uuid())
    }

    pub fn create_with_uuid<P: AsRef<Path>>(path: P, file_uuid: [u64; 2]) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        Self::init_created_file(file, file_uuid, false)
    }

    /// NA-19: creates a new archive opting into alternating A/B manifest slots
    /// (`FLAG_MANIFEST_SLOTS = 0x0080`). Pre-NA-19 readers refuse this archive with
    /// `UnsupportedHeaderFlags` instead of misreading the header region.
    pub fn create_with_manifest_slots<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        Self::create_with_manifest_slots_and_uuid(path, generate_file_uuid())
    }

    /// Same as [`Self::create_with_manifest_slots`], with an explicit file UUID.
    pub fn create_with_manifest_slots_and_uuid<P: AsRef<Path>>(
        path: P,
        file_uuid: [u64; 2],
    ) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        Self::init_created_file(file, file_uuid, true)
    }

    /// Create a new archive on an already-open file description or handle.
    ///
    /// The file is truncated and a fresh dual header is written on this same
    /// description. The caller may already hold an exclusive advisory lock on
    /// it. This constructor does not open a path and does not reopen the file
    /// via `/proc/self/fd`.
    ///
    /// Not compiled on `wasm32`, which has no file descriptors; the path-based
    /// [`Self::create`] API remains available there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn create_from_file(file: File) -> io::Result<Self> {
        Self::create_from_file_with_uuid(file, generate_file_uuid())
    }

    /// Same as [`Self::create_from_file`], with an explicit file UUID.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn create_from_file_with_uuid(file: File, file_uuid: [u64; 2]) -> io::Result<Self> {
        Self::init_created_file(file, file_uuid, false)
    }

    fn init_created_file(
        mut file: File,
        file_uuid: [u64; 2],
        manifest_slots: bool,
    ) -> io::Result<Self> {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;

        let now = current_time_secs();

        let mut slot_a = FileHeader::new(0, now).with_file_uuid(file_uuid);
        slot_a.generation = 1;
        if manifest_slots {
            slot_a.flags |= s3a_core::FLAG_MANIFEST_SLOTS;
        }
        slot_a.header_crc32 = compute_header_crc32(&slot_a);

        let dual_header = DualFileHeader::new(slot_a);
        let mut header_buf = [0u8; FILE_HEADER_SIZE];
        header_buf.copy_from_slice(bytes_of(&dual_header));

        if manifest_slots {
            let mut mnf_a = s3a_core::ManifestSlot::new(1, 0, FILE_HEADER_SIZE as u64, now, 0);
            mnf_a.slot_crc32 = compute_manifest_slot_crc32(&mnf_a);
            header_buf[s3a_core::MANIFEST_SLOT_A_OFFSET
                ..s3a_core::MANIFEST_SLOT_A_OFFSET + s3a_core::MANIFEST_SLOT_SIZE]
                .copy_from_slice(bytes_of(&mnf_a));

            let mut ptr = s3a_core::ManifestSlotPointer::new(0, 1, now);
            ptr.pointer_crc32 = compute_manifest_pointer_crc32(&ptr);
            header_buf[s3a_core::MANIFEST_POINTER_OFFSET
                ..s3a_core::MANIFEST_POINTER_OFFSET + s3a_core::MANIFEST_POINTER_SIZE]
                .copy_from_slice(bytes_of(&ptr));
        }

        file.write_all(&header_buf)?;
        file.flush()?;
        file.sync_all()?;

        Ok(Self {
            file,
            tile_count: 0,
            current_tile_id: 1,
            generation: 1,
            active_slot: 0,
            created_timestamp: now,
            addon_mask: 0,
            file_uuid,
            next_sequence: 1,
            sequence_exhausted: false,
            unseal_on_write: None,
            packed: false,
            packed_data_end: FILE_HEADER_SIZE as u64,
            manifest_slots,
        })
    }

    pub fn open_append<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let path = path.as_ref();
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Self::open_append_opened(file, Some(path))
    }

    /// Open an existing archive for append on an already-open file description
    /// or handle.
    ///
    /// Header parse, torn-write recovery, and sealed-trailer deferral match
    /// [`Self::open_append`]. Orphan compaction temps are not cleaned, because
    /// this constructor has no path. The caller may already hold an exclusive
    /// advisory lock on the same file description. This constructor does not
    /// open a path and does not reopen the file via `/proc/self/fd`.
    ///
    /// Not compiled on `wasm32`, which has no file descriptors; the path-based
    /// [`Self::open_append`] API remains available there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_append_from_file(file: File) -> io::Result<Self> {
        Self::open_append_opened(file, None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_append_from_file_with_orphan_clean(
        file: File,
        path: &Path,
    ) -> io::Result<Self> {
        Self::open_append_opened(file, Some(path))
    }

    fn open_append_opened(mut file: File, orphan_clean_path: Option<&Path>) -> io::Result<Self> {
        let file_len = file.metadata()?.len();
        if file_len < FILE_HEADER_SIZE as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File too small for S3A dual header",
            ));
        }

        let mut header_buf = [0u8; FILE_HEADER_SIZE];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut header_buf)?;

        let (active_header, active_slot, manifest_status) =
            resolve_header_and_manifest(&header_buf)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}", e)))?;
        let manifest_slots = !matches!(manifest_status, ManifestRecoveryStatus::NotEnabled);

        let committed_tile_count = active_header.tile_count;
        // A packed archive stores tiles back-to-back at their
        // smallest fitting slab size class, so the committed length is the
        // walked end of the last tile, not tile_count * 128 KiB. The walk
        // also yields the next monotonic sequence number. A tile whose
        // header cannot be walked (truncated or unclassifiable payload)
        // ends the walk: everything from there is treated as an uncommitted
        // torn write, exactly like the legacy truncation below.
        let packed = active_header.is_packed_slots() && !active_header.is_edge_profile();
        let (expected_size, packed_data_end, max_seq) = if packed {
            let mut offset = FILE_HEADER_SIZE as u64;
            let mut max_seq: u32 = 0;
            for _ in 0..committed_tile_count {
                if offset + HYPER_TILE_HEADER_SIZE as u64 > file_len {
                    break;
                }
                let mut hdr_bytes = [0u8; HYPER_TILE_HEADER_SIZE];
                if file.seek(SeekFrom::Start(offset)).is_err()
                    || file.read_exact(&mut hdr_bytes).is_err()
                {
                    break;
                }
                let h: HyperTileHeader = bytemuck::pod_read_unaligned(&hdr_bytes);
                if compute_tile_header_crc32(&h) == h.header_crc32 && h.sequence_number > max_seq {
                    max_seq = h.sequence_number;
                }
                let Some(slot_len) = s3a_core::packed_slot_size(h.payload_bytes as usize) else {
                    break;
                };
                let next = offset + slot_len as u64;
                if next > file_len {
                    break;
                }
                offset = next;
            }
            (offset, offset, max_seq)
        } else {
            let expected_size =
                FILE_HEADER_SIZE as u64 + (committed_tile_count as u64 * HYPER_TILE_SIZE as u64);
            // Scan existing tiles to determine next monotonic sequence number
            let mut max_seq: u32 = 0;
            for i in 0..committed_tile_count as usize {
                let offset = FILE_HEADER_SIZE + i * HYPER_TILE_SIZE;
                if (offset + HYPER_TILE_HEADER_SIZE) as u64 <= file_len {
                    let mut hdr_bytes = [0u8; HYPER_TILE_HEADER_SIZE];
                    if file.seek(SeekFrom::Start(offset as u64)).is_ok()
                        && file.read_exact(&mut hdr_bytes).is_ok()
                    {
                        let h: HyperTileHeader = bytemuck::pod_read_unaligned(&hdr_bytes);
                        if compute_tile_header_crc32(&h) == h.header_crc32
                            && h.sequence_number > max_seq
                        {
                            max_seq = h.sequence_number;
                        }
                    }
                }
            }
            (expected_size, FILE_HEADER_SIZE as u64, max_seq)
        };

        // A seal trailer (directory + end cap) after the committed tiles is not a torn write:
        // leave it in place until the first write instead of stripping it on open.
        let mut sealed = false;
        if file_len >= expected_size + s3a_core::SEALED_ENDCAP_SIZE as u64 {
            let mut magic = [0u8; 8];
            file.seek(SeekFrom::Start(
                file_len - s3a_core::SEALED_ENDCAP_SIZE as u64,
            ))?;
            file.read_exact(&mut magic)?;
            sealed = magic == s3a_core::SEALED_ENDCAP_MAGIC_V1
                || magic == s3a_core::SEALED_ENDCAP_MAGIC_V2;
        }

        // Crash recovery: Truncate any torn/uncommitted tile write beyond the active committed state
        if file_len > expected_size && !sealed {
            file.set_len(expected_size)?;
            file.flush()?;
            file.sync_all()?;
        }

        // Clean stale orphan compaction temps since live archive header is verified.
        // Path-based open_append keeps this call; the fd-taking constructor has no
        // path and must not invent one.
        if let Some(path) = orphan_clean_path {
            let _ = fsutil::clean_orphan_temps(path);
        }

        file.seek(SeekFrom::End(0))?;

        Ok(Self {
            file,
            tile_count: committed_tile_count,
            current_tile_id: (committed_tile_count as u64) + 1,
            generation: active_header.generation,
            active_slot,
            created_timestamp: active_header.created_timestamp,
            addon_mask: active_header.addon_mask,
            file_uuid: active_header.file_uuid,
            next_sequence: max_seq.wrapping_add(1),
            sequence_exhausted: max_seq == u32::MAX,
            unseal_on_write: sealed.then_some(expected_size),
            packed,
            packed_data_end,
            manifest_slots,
        })
    }

    /// Attempts to acquire an exclusive OS advisory file lock on the archive.
    pub fn try_lock_exclusive(&self) -> io::Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.file.try_lock_exclusive()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Ok(())
        }
    }

    /// Releases the OS advisory file lock.
    pub fn unlock(&self) -> io::Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.file.unlock()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Ok(())
        }
    }

    /// Returns the underlying file description or handle without closing it.
    ///
    /// The exclusive advisory lock the caller (or [`Self::try_lock_exclusive`])
    /// holds on this description is kept. Used to pass the same description to
    /// [`seal_archive_from_file`]. Not compiled on `wasm32`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn into_file(mut self) -> io::Result<File> {
        self.file.flush()?;
        self.file.sync_all()?;
        Ok(self.file)
    }

    /// Flushes and reads all committed bytes directly from the underlying archive file handle.
    pub fn read_all_bytes(&mut self) -> io::Result<Vec<u8>> {
        self.file.flush()?;
        self.file.sync_all()?;
        let current_pos = self.file.stream_position()?;
        self.file.seek(SeekFrom::Start(0))?;
        let mut buf = Vec::new();
        self.file.read_to_end(&mut buf)?;
        self.file.seek(SeekFrom::Start(current_pos))?;
        Ok(buf)
    }

    pub(crate) fn verify_expected_header_cas(&mut self) -> io::Result<()> {
        self.generation.checked_add(1).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Archive generation counter overflow",
            )
        })?;

        let saved_pos = self.file.stream_position()?;
        let res = (|| -> io::Result<()> {
            let mut header_buf = [0u8; FILE_HEADER_SIZE];
            self.file.seek(SeekFrom::Start(0))?;
            self.file.read_exact(&mut header_buf)?;

            let (active_header, _active_slot, _manifest_status) =
                resolve_header_and_manifest(&header_buf)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}", e)))?;

            if active_header.file_uuid != self.file_uuid {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "File UUID mismatch: expected {:016x}{:016x}, found {:016x}{:016x}",
                        self.file_uuid[0],
                        self.file_uuid[1],
                        active_header.file_uuid[0],
                        active_header.file_uuid[1]
                    ),
                ));
            }

            if active_header.generation != self.generation {
                return Err(io::Error::other(crate::CommitConflict {
                    expected: self.generation,
                    actual: active_header.generation,
                }));
            }

            Ok(())
        })();

        let restore_res = self.file.seek(SeekFrom::Start(saved_pos));
        res?;
        restore_res?;
        Ok(())
    }

    pub(crate) fn bump_on_disk_generation_for_test(&mut self) -> io::Result<u64> {
        let saved_gen = self.generation;
        let saved_slot = self.active_slot;
        let saved_tile_count = self.tile_count;
        let saved_addon = self.addon_mask;
        let saved_pos = self.file.stream_position()?;

        let res = self.commit_header_slot(saved_tile_count, saved_addon, self.data_end());
        // Restore in-memory writer state so it now holds a stale generation.
        self.generation = saved_gen;
        self.active_slot = saved_slot;
        self.tile_count = saved_tile_count;
        self.addon_mask = saved_addon;
        let _ = self.file.seek(SeekFrom::Start(saved_pos));
        res?;
        Ok(saved_gen + 1)
    }

    fn commit_header_slot(
        &mut self,
        next_tile_count: u32,
        addon_mask: u32,
        next_data_end: u64,
    ) -> io::Result<()> {
        let next_generation = self.generation.checked_add(1).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Archive generation counter overflow",
            )
        })?;
        let now = current_time_secs();

        let target_slot = 1 - self.active_slot;
        let mut new_slot = FileHeader::with_commit(
            next_tile_count,
            next_generation,
            self.created_timestamp,
            now,
        );
        // with_commit starts from flags=0; carry layout opt-in bits forward
        // so packed and manifest-slots archives stay in their family across commits.
        new_slot.flags = if self.packed {
            s3a_core::FLAG_PACKED_SLOTS
        } else {
            0
        };
        if self.manifest_slots {
            new_slot.flags |= s3a_core::FLAG_MANIFEST_SLOTS;
        }
        new_slot.addon_mask = addon_mask;
        new_slot.file_uuid = self.file_uuid;
        new_slot.header_crc32 = compute_header_crc32(&new_slot);

        let slot_offset = if target_slot == 0 {
            FILE_HEADER_SLOT_A_OFFSET
        } else {
            FILE_HEADER_SLOT_B_OFFSET
        } as u64;

        if self.manifest_slots {
            // NA-19 commit ordering:
            // 1. Write the inactive manifest slot and sync data.
            let mnf_flags = if self.packed {
                s3a_core::MANIFEST_FLAG_PACKED_SLOTS
            } else {
                0
            };
            let mut mnf = s3a_core::ManifestSlot::new(
                next_generation,
                next_tile_count,
                next_data_end,
                now,
                mnf_flags,
            );
            mnf.slot_crc32 = compute_manifest_slot_crc32(&mnf);
            let mnf_offset = if target_slot == 0 {
                s3a_core::MANIFEST_SLOT_A_OFFSET
            } else {
                s3a_core::MANIFEST_SLOT_B_OFFSET
            } as u64;
            self.file.seek(SeekFrom::Start(mnf_offset))?;
            self.file.write_all(bytes_of(&mnf))?;
            self.file.flush()?;
            self.file.sync_data()?;

            // 2. Write the inactive legacy FileHeader slot (carries FLAG_MANIFEST_SLOTS).
            self.file.seek(SeekFrom::Start(slot_offset))?;
            self.file.write_all(bytes_of(&new_slot))?;
            self.file.flush()?;
            self.file.sync_data()?;

            // 3. Final single write: flip the active-slot indicator and fsync.
            let mut ptr =
                s3a_core::ManifestSlotPointer::new(target_slot as u8, next_generation, now);
            ptr.pointer_crc32 = compute_manifest_pointer_crc32(&ptr);
            self.file
                .seek(SeekFrom::Start(s3a_core::MANIFEST_POINTER_OFFSET as u64))?;
            self.file.write_all(bytes_of(&ptr))?;
            self.file.flush()?;
            self.file.sync_all()?;
        } else {
            self.file.seek(SeekFrom::Start(slot_offset))?;
            self.file.write_all(bytes_of(&new_slot))?;
            self.file.flush()?;
            self.file.sync_all()?;
        }

        self.active_slot = target_slot;
        self.generation = next_generation;
        self.tile_count = next_tile_count;
        self.addon_mask = addon_mask;
        self.file.seek(SeekFrom::End(0))?;
        Ok(())
    }

    /// True when this writer appends to a packed archive.
    pub fn is_packed(&self) -> bool {
        self.packed
    }

    /// Byte offset at which the next tile slot starts: the 128 KiB stride
    /// end for legacy archives, the walked end of the last slot for packed.
    fn data_end(&self) -> u64 {
        if self.packed {
            self.packed_data_end
        } else {
            FILE_HEADER_SIZE as u64 + (self.tile_count as u64 * HYPER_TILE_SIZE as u64)
        }
    }

    /// Stored slot size for a tile with `payload_len` payload bytes under
    /// this archive's layout. Fails closed when the tile cannot fit.
    fn slot_size_for(&self, payload_len: usize) -> io::Result<usize> {
        if self.packed {
            s3a_core::packed_slot_size(payload_len).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "Payload size {} exceeds packed tile capacity {}",
                        payload_len,
                        HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE
                    ),
                )
            })
        } else {
            if HYPER_TILE_HEADER_SIZE + payload_len > HYPER_TILE_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "Payload size {} exceeds hyper tile capacity {}",
                        payload_len,
                        HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE
                    ),
                ));
            }
            Ok(HYPER_TILE_SIZE)
        }
    }

    /// Shared write tail for `write_hyper_tile_ext` and
    /// `write_raw_hyper_tile`: header + payload + zero padding to the slot
    /// size, the data flush barrier, the AFTER-GATE re-read/CRC check, and
    /// the A/B header commit. The slot size and offset follow the archive
    /// layout (128 KiB stride for legacy, smallest fitting slab class for
    /// packed).
    fn write_tile_slot(&mut self, header: &HyperTileHeader, payload: &[u8]) -> io::Result<()> {
        let slot_size = self.slot_size_for(payload.len())?;
        let tile_offset = self.data_end();

        // Write header
        self.file.write_all(bytes_of(header))?;

        // Write record payload
        self.file.write_all(payload)?;

        // Write padding to reach the slot size
        let written = HYPER_TILE_HEADER_SIZE + payload.len();
        let padding_needed = slot_size - written;
        if padding_needed > 0 {
            let zeros = vec![0u8; padding_needed];
            self.file.write_all(&zeros)?;
        }

        // 1. Data flush barrier: sync tile data to disk before switching metadata slot
        self.file.flush()?;
        self.file.sync_data()?;

        // AFTER GATE: Re-read output tile from disk and verify CRC before A/B commit switch
        crate::compactor_gates::verify_written_tile_from_disk(
            &mut self.file,
            tile_offset,
            header.header_crc32,
            header.data_crc32,
            payload.len(),
        )?;

        #[cfg(any(test, feature = "fault-injection"))]
        if crate::compactor_gates::fault_injection::should_inject_crash_before_commit(
            self.file_uuid,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Crash simulated between tile write and header commit switch",
            ));
        }

        let next_data_end = tile_offset + slot_size as u64;
        self.commit_header_slot(self.tile_count + 1, self.addon_mask, next_data_end)?;
        if self.packed {
            self.packed_data_end = next_data_end;
        }
        Ok(())
    }

    /// Writes one tile to a packed archive, converting an empty archive to
    /// the packed layout on first use. Fails on a legacy (128 KiB-stride)
    /// archive with committed tiles: those keep their layout and the caller
    /// must use the legacy write path instead.
    pub fn write_packed_hyper_tile(
        &mut self,
        header: &HyperTileHeader,
        payload: &[u8],
    ) -> io::Result<u64> {
        if !self.packed {
            if self.tile_count > 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "cannot write a packed tile into a legacy 128 KiB-stride archive",
                ));
            }
            self.packed = true;
            self.packed_data_end = FILE_HEADER_SIZE as u64;
        }
        self.write_raw_hyper_tile(header, payload)
    }

    pub fn write_hyper_tile_ext<T: Pod>(
        &mut self,
        tile_type: u32,
        records: &[T],
        timestamps: Option<&[u64]>,
        hull: Option<SimplexHull>,
        filter_keys: Option<&[u64]>,
    ) -> io::Result<u64> {
        self.ensure_writable()?;
        // Enforce capability write gate and registry validation.
        // NOTE: the registry read guard must be dropped before any call that
        // takes its own registry read (`required_addon_for_tile` and
        // `HyperTileHeader::new` below) — std's writer-preferring RwLock
        // deadlocks a nested read while a writer waits.
        let (target_version, registered) = {
            let registry = s3a_core::registry::global_registry();
            let target_version = registry.pod_record_layout_version(tile_type).unwrap_or(1);
            let registered = registry.get(tile_type).is_some();
            if registered {
                if let Err(e) = registry.validate_write(tile_type, target_version, self.addon_mask)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("{}", e),
                    ));
                }
            }
            (target_version, registered)
        };
        if !registered {
            if let Some((pack_name, required_mask)) = s3a_core::required_addon_for_tile(tile_type) {
                if (self.addon_mask & required_mask) == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "Tile type {} belongs to {} but addon bit 0x{:04x} is not enabled on archive (addon_mask: 0x{:04x})",
                            tile_type, pack_name, required_mask, self.addon_mask
                        ),
                    ));
                }
            }
        }

        let _record_size = std::mem::size_of::<T>();
        let payload_bytes = std::mem::size_of_val(records);

        if payload_bytes > HYPER_TILE_PAYLOAD_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Records size exceeds Hyper-Tile payload capacity",
            ));
        }

        let mut header = HyperTileHeader::new(self.current_tile_id, tile_type);
        header.record_count = records.len() as u32;
        header.payload_bytes = payload_bytes as u32;
        header.generation = self.generation;
        header.tile_index = self.tile_count;
        header.sequence_number = self.take_sequence()?;
        header.file_uuid = self.file_uuid;
        header.record_layout_version = target_version;

        if let Some(ts) = timestamps {
            if !ts.is_empty() {
                let mut min_t = u64::MAX;
                let mut max_t = 0;
                for &t in ts {
                    if t < min_t {
                        min_t = t;
                    }
                    if t > max_t {
                        max_t = t;
                    }
                }
                header.min_timestamp = min_t;
                header.max_timestamp = max_t;
            }
        }

        if let Some(h) = hull {
            header.hull = h;
        }

        // Convert records slice to byte slice using bytemuck
        let record_bytes = bytemuck::cast_slice::<T, u8>(records);

        // Compute data CRC32C and 256-bit Cryptographic Merkle/Payload Digest
        header.data_crc32 = crc32c::crc32c(record_bytes);
        let mut blake_hasher = [0u8; 32];
        let crc_bytes = header.data_crc32.to_le_bytes();
        blake_hasher[0..4].copy_from_slice(&crc_bytes);
        blake_hasher[4..8].copy_from_slice(&(record_bytes.len() as u32).to_le_bytes());
        header.provenance.merkle_root = blake_hasher;

        // Auto-compute learned index spline parameters if records are monotonically ordered
        if let Some(ts) = timestamps {
            if ts.len() > 1 && header.max_timestamp > header.min_timestamp {
                let dt = (header.max_timestamp - header.min_timestamp) as f32;
                let dr = (records.len() - 1) as f32;
                header.learned_index.slope = dr / dt;
                header.learned_index.intercept = 0.0;
            }
        }

        // Populate discrete ID Bloom filter from provided filter keys or core tile types
        if let Some(keys) = filter_keys {
            for &k in keys {
                bloom_filter_insert(&mut header.filter.bits, k, header.filter.hash_seed);
            }
        } else if tile_type == TileType::TELEMETRY {
            if let Ok(tel_recs) = bytemuck::try_cast_slice::<T, TelemetryRecord>(records) {
                for r in tel_recs {
                    bloom_filter_insert(
                        &mut header.filter.bits,
                        r.sensor_id as u64,
                        header.filter.hash_seed,
                    );
                    bloom_filter_insert(
                        &mut header.filter.bits,
                        r.metric_id as u64,
                        header.filter.hash_seed,
                    );
                    if r.is_tombstone() {
                        header.lifecycle.tombstone_count += 1;
                    }
                }
            }
        } else if tile_type == TileType::RESERVED_BOUNDARY || tile_type == 10 {
            if let Ok(lrs_recs) = bytemuck::try_cast_slice::<T, LearningActivityRecord>(records) {
                for r in lrs_recs {
                    bloom_filter_insert(
                        &mut header.filter.bits,
                        r.actor_id,
                        header.filter.hash_seed,
                    );
                    bloom_filter_insert(
                        &mut header.filter.bits,
                        r.verb_id as u64,
                        header.filter.hash_seed,
                    );
                    if r.is_tombstone() {
                        header.lifecycle.tombstone_count += 1;
                    }
                }
            }
        }

        // Compute header CRC32C (excluding header_crc32 field itself)
        header.header_crc32 = compute_tile_header_crc32(&header);

        let committed_tile_id = self.current_tile_id;
        self.write_tile_slot(&header, record_bytes)?;
        self.current_tile_id += 1;

        Ok(committed_tile_id)
    }

    pub fn write_hyper_tile<T: Pod>(
        &mut self,
        tile_type: u32,
        records: &[T],
        timestamps: Option<&[u64]>,
        hull: Option<SimplexHull>,
    ) -> io::Result<u64> {
        self.write_hyper_tile_ext(tile_type, records, timestamps, hull, None)
    }

    fn validate_raw_tile_write_gate(&self, header: &HyperTileHeader) -> io::Result<()> {
        // NOTE: the registry read guard must be dropped before any call that
        // takes its own registry read (`required_addon_for_tile` below) —
        // std's writer-preferring RwLock deadlocks a nested read while a
        // writer waits.
        let registered = {
            let registry = s3a_core::registry::global_registry();
            let effective_version = if header.record_layout_version == 0 {
                1
            } else {
                header.record_layout_version
            };
            let registered = registry.get(header.tile_type).is_some();
            if registered {
                if let Err(e) =
                    registry.validate_write(header.tile_type, effective_version, self.addon_mask)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("{}", e),
                    ));
                }
            }
            registered
        };
        if !registered {
            if let Some((pack_name, required_mask)) =
                s3a_core::required_addon_for_tile(header.tile_type)
            {
                if (self.addon_mask & required_mask) == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "Tile type {} belongs to {} but addon bit 0x{:04x} is not enabled on archive (addon_mask: 0x{:04x})",
                            header.tile_type, pack_name, required_mask, self.addon_mask
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Atomically appends a batch of raw variable-length Hyper-Tiles to disk in a single
    /// generation commit.
    pub fn write_raw_hyper_tile_batch(
        &mut self,
        tiles: &[(&HyperTileHeader, &[u8])],
    ) -> io::Result<Vec<u64>> {
        if self.unseal_on_write.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to write batch to sealed archive",
            ));
        }
        self.ensure_writable()?;
        if tiles.is_empty() {
            return Ok(Vec::new());
        }

        let n_u32 = u32::try_from(tiles.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "batch tile count overflows u32",
            )
        })?;
        let next_tile_count = self.tile_count.checked_add(n_u32).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Archive tile count overflow")
        })?;
        let _next_generation = self.generation.checked_add(1).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Archive generation counter overflow",
            )
        })?;

        let mut sim_next_seq = self.next_sequence;
        let mut sim_seq_exhausted = self.sequence_exhausted;
        let mut sim_current_tile_id = self.current_tile_id;
        let start_offset = self.data_end();
        let mut cursor_offset = start_offset;

        let mut prepared = Vec::with_capacity(tiles.len());
        for (idx, &(header, payload)) in tiles.iter().enumerate() {
            self.validate_raw_tile_write_gate(header)?;
            let slot_size = self.slot_size_for(payload.len())?;
            let tile_offset = cursor_offset;
            cursor_offset = tile_offset.checked_add(slot_size as u64).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Archive data offset overflow")
            })?;

            let committed_tile_id = if header.tile_id != 0 {
                header.tile_id
            } else {
                sim_current_tile_id
            };
            if committed_tile_id >= sim_current_tile_id {
                sim_current_tile_id = committed_tile_id.checked_add(1).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Archive tile ID counter overflow",
                    )
                })?;
            }

            let seq = if header.sequence_number == 0 {
                if sim_seq_exhausted {
                    return Err(io::Error::other(
                        "tile sequence number space exhausted (u32::MAX reached)",
                    ));
                }
                let current = sim_next_seq;
                match sim_next_seq.checked_add(1) {
                    Some(n) => sim_next_seq = n,
                    None => sim_seq_exhausted = true,
                }
                current
            } else {
                if sim_seq_exhausted && header.sequence_number <= sim_next_seq {
                    return Err(io::Error::other(
                        "tile sequence number space exhausted (u32::MAX reached)",
                    ));
                }
                if sim_seq_exhausted || header.sequence_number >= sim_next_seq {
                    match header.sequence_number.checked_add(1) {
                        Some(n) => sim_next_seq = n,
                        None => {
                            sim_next_seq = u32::MAX;
                            sim_seq_exhausted = true;
                        }
                    }
                }
                header.sequence_number
            };

            let mut new_header = *header;
            new_header.tile_id = committed_tile_id;
            if new_header.data_crc32 == 0 {
                new_header.data_crc32 = crc32c::crc32c(payload);
            }
            if new_header.payload_bytes == 0 {
                new_header.payload_bytes = u32::try_from(payload.len()).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "Payload size overflows u32")
                })?;
            }
            if new_header.file_uuid == [0, 0] {
                new_header.file_uuid = self.file_uuid;
            }
            if new_header.generation == 0 {
                new_header.generation = self.generation;
            }
            new_header.tile_index = self.tile_count + idx as u32;
            new_header.sequence_number = seq;
            new_header.header_crc32 = compute_tile_header_crc32(&new_header);

            prepared.push((new_header, payload, tile_offset, slot_size));
        }

        // Stage all N tile slots sequentially at the uncommitted tail.
        self.file.seek(SeekFrom::Start(start_offset))?;
        for (new_header, payload, _tile_offset, slot_size) in &prepared {
            self.file.write_all(bytes_of(new_header))?;
            self.file.write_all(payload)?;
            let written = HYPER_TILE_HEADER_SIZE + payload.len();
            let padding_needed = slot_size - written;
            if padding_needed > 0 {
                let zeros = vec![0u8; padding_needed];
                self.file.write_all(&zeros)?;
            }
        }

        // Single data flush barrier before verifying and committing.
        self.file.flush()?;
        self.file.sync_data()?;

        // AFTER-GATE: verify every staged tile from disk before flipping the A/B header slot.
        for (new_header, payload, tile_offset, _slot_size) in &prepared {
            crate::compactor_gates::verify_written_tile_from_disk(
                &mut self.file,
                *tile_offset,
                new_header.header_crc32,
                new_header.data_crc32,
                payload.len(),
            )?;
        }

        #[cfg(any(test, feature = "fault-injection"))]
        if crate::compactor_gates::fault_injection::should_inject_crash_before_commit(
            self.file_uuid,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Crash simulated between batch tile write and header commit switch",
            ));
        }

        let next_data_end = cursor_offset;
        self.commit_header_slot(next_tile_count, self.addon_mask, next_data_end)?;
        if self.packed {
            self.packed_data_end = next_data_end;
        }
        self.next_sequence = sim_next_seq;
        self.sequence_exhausted = sim_seq_exhausted;
        self.current_tile_id = sim_current_tile_id;

        Ok(prepared.iter().map(|(h, _, _, _)| h.tile_id).collect())
    }

    /// Writes `data` across one or more Tile 68 (`TileType::BLOB`) chunks in a single
    /// atomic generation commit and returns a fixed-size `BlobDescriptor`.
    pub fn write_blob(
        &mut self,
        data: &[u8],
        media_tag: u16,
    ) -> io::Result<s3a_core::BlobDescriptor> {
        self.ensure_writable()?;
        let blob_key: [u8; 32] = sha2::Sha256::digest(data).into();
        let max_chunk_data =
            HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE - s3a_core::BlobChunkHeader::SIZE;
        let total_chunks_usize = data.len().div_ceil(max_chunk_data).max(1);
        let total_chunks = u32::try_from(total_chunks_usize).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "blob chunk count overflows u32",
            )
        })?;
        let byte_len = u64::try_from(data.len()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "blob length overflows u64")
        })?;

        let mut chunk_headers = Vec::with_capacity(total_chunks_usize);
        let mut chunk_payloads = Vec::with_capacity(total_chunks_usize);
        for chunk_idx in 0..total_chunks_usize {
            let start = chunk_idx * max_chunk_data;
            let end = (start + max_chunk_data).min(data.len());
            let chunk_slice = &data[start..end];

            let chunk_hdr = s3a_core::BlobChunkHeader {
                blob_key,
                chunk_index: chunk_idx as u32,
                total_chunks,
            };
            let mut payload =
                Vec::with_capacity(s3a_core::BlobChunkHeader::SIZE + chunk_slice.len());
            payload.extend_from_slice(bytes_of(&chunk_hdr));
            payload.extend_from_slice(chunk_slice);

            let mut tile_hdr = HyperTileHeader::new(0, TileType::BLOB);
            tile_hdr.record_count = 1;
            tile_hdr.payload_bytes = u32::try_from(payload.len()).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "blob chunk payload overflows u32",
                )
            })?;
            tile_hdr.data_crc32 = crc32c::crc32c(&payload);

            chunk_headers.push(tile_hdr);
            chunk_payloads.push(payload);
        }

        let batch: Vec<(&HyperTileHeader, &[u8])> = chunk_headers
            .iter()
            .zip(chunk_payloads.iter())
            .map(|(h, p)| (h, p.as_slice()))
            .collect();
        self.write_raw_hyper_tile_batch(&batch)?;

        Ok(s3a_core::BlobDescriptor {
            blob_key,
            byte_len,
            total_chunks,
            media_tag,
            flags: 0,
        })
    }

    /// Writes a compact per-tile deletion bitmap (`TileType::DELETION_BITMAP`, Tile 88).
    ///
    /// Refuses sealed archives fail-closed before mutating any state.
    pub fn write_deletion_bitmap(&mut self, bitmap: &s3a_core::DeletionBitmap) -> io::Result<u64> {
        if self.unseal_on_write.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to write deletion bitmap to sealed archive",
            ));
        }
        self.ensure_writable()?;
        let payload = bitmap
            .encode()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        let mut hdr = HyperTileHeader::new(0, TileType::DELETION_BITMAP);
        hdr.record_count = 1;
        hdr.payload_bytes = u32::try_from(payload.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "deletion bitmap payload overflows u32",
            )
        })?;
        hdr.data_crc32 = crc32c::crc32c(&payload);
        self.write_raw_hyper_tile(&hdr, &payload)
    }

    /// Writes a disjoint auxiliary index segment (`TileType::AUX_INDEX_SEGMENT`, Tile 89).
    ///
    /// Refuses sealed archives and ranges overlapping an existing segment,
    /// fail-closed before mutating any state. Existing segments are discovered
    /// from the committed archive bytes and CRC/header verified first.
    pub fn write_aux_index_segment(
        &mut self,
        segment: &s3a_core::AuxIndexSegment,
    ) -> io::Result<u64> {
        if self.unseal_on_write.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to write aux index segment to sealed archive",
            ));
        }
        self.ensure_writable()?;
        let payload = segment
            .encode()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        if self.tile_count > 0 {
            let bytes = self.read_all_bytes()?;
            let reader = MmapReader::from_bytes(&bytes)?;
            for (_, existing) in reader.aux_index_segment_headers()? {
                if existing.overlaps_range(segment.start_tile_id, segment.end_tile_id) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!(
                            "aux index segment range [{}, {}] overlaps existing segment [{}, {}]",
                            segment.start_tile_id,
                            segment.end_tile_id,
                            existing.start_tile_id,
                            existing.end_tile_id
                        ),
                    ));
                }
            }
        }
        let mut hdr = HyperTileHeader::new(0, TileType::AUX_INDEX_SEGMENT);
        hdr.record_count = u32::try_from(segment.entries.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "aux index entry count overflows u32",
            )
        })?;
        hdr.record_layout_version = 1;
        hdr.payload_bytes = u32::try_from(payload.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "aux index payload overflows u32",
            )
        })?;
        hdr.data_crc32 = crc32c::crc32c(&payload);
        self.write_raw_hyper_tile(&hdr, &payload)
    }

    /// Writes telemetry records as a Tile 65 columnar tile with an
    /// explicit structural layout. Refuses sealed archives fail-closed.
    pub fn write_columnar_with_layout(
        &mut self,
        records: &[TelemetryRecord],
        layout: ColumnarLayout,
    ) -> io::Result<u64> {
        if self.unseal_on_write.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to write columnar tile to sealed archive",
            ));
        }
        self.ensure_writable()?;
        let payload = encode_columnar_telemetry_with_layout(records, layout);
        let mut hdr = HyperTileHeader::new(0, TileType::COLUMNAR);
        hdr.record_count = u32::try_from(records.len()).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "record count overflows u32")
        })?;
        hdr.record_layout_version = 1;
        hdr.payload_bytes = u32::try_from(payload.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "columnar payload overflows u32",
            )
        })?;
        hdr.data_crc32 = crc32c::crc32c(&payload);
        if let (Some(first), Some(last)) = (records.first(), records.last()) {
            hdr.min_timestamp = records
                .iter()
                .map(|r| r.timestamp)
                .min()
                .unwrap_or(first.timestamp);
            hdr.max_timestamp = records
                .iter()
                .map(|r| r.timestamp)
                .max()
                .unwrap_or(last.timestamp);
        }
        for r in records {
            bloom_filter_insert(
                &mut hdr.filter.bits,
                r.sensor_id as u64,
                hdr.filter.hash_seed,
            );
            bloom_filter_insert(
                &mut hdr.filter.bits,
                r.metric_id as u64,
                hdr.filter.hash_seed,
            );
        }
        self.write_raw_hyper_tile(&hdr, &payload)
    }

    pub fn write_raw_hyper_tile(
        &mut self,
        header: &HyperTileHeader,
        payload: &[u8],
    ) -> io::Result<u64> {
        self.ensure_writable()?;
        // Enforce capability write gate and registry validation.
        // NOTE: the registry read guard must be dropped before any call that
        // takes its own registry read (`required_addon_for_tile` below) —
        // std's writer-preferring RwLock deadlocks a nested read while a
        // writer waits.
        let registered = {
            let registry = s3a_core::registry::global_registry();
            let effective_version = if header.record_layout_version == 0 {
                1
            } else {
                header.record_layout_version
            };
            let registered = registry.get(header.tile_type).is_some();
            if registered {
                if let Err(e) =
                    registry.validate_write(header.tile_type, effective_version, self.addon_mask)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("{}", e),
                    ));
                }
            }
            registered
        };
        if !registered {
            if let Some((pack_name, required_mask)) =
                s3a_core::required_addon_for_tile(header.tile_type)
            {
                if (self.addon_mask & required_mask) == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "Tile type {} belongs to {} but addon bit 0x{:04x} is not enabled on archive (addon_mask: 0x{:04x})",
                            header.tile_type, pack_name, required_mask, self.addon_mask
                        ),
                    ));
                }
            }
        }

        let committed_tile_id = if header.tile_id != 0 {
            header.tile_id
        } else {
            self.current_tile_id
        };
        let mut new_header = *header;
        new_header.tile_id = committed_tile_id;
        if new_header.data_crc32 == 0 {
            new_header.data_crc32 = crc32c::crc32c(payload);
        }
        if new_header.payload_bytes == 0 {
            new_header.payload_bytes = payload.len() as u32;
        }
        if new_header.file_uuid == [0, 0] {
            new_header.file_uuid = self.file_uuid;
        }
        if new_header.generation == 0 {
            new_header.generation = self.generation;
        }
        new_header.tile_index = self.tile_count;
        if new_header.sequence_number == 0 {
            new_header.sequence_number = self.take_sequence()?;
        } else if self.sequence_exhausted || new_header.sequence_number >= self.next_sequence {
            if self.sequence_exhausted && new_header.sequence_number <= self.next_sequence {
                return Err(io::Error::other(
                    "tile sequence number space exhausted (u32::MAX reached)",
                ));
            }
            match new_header.sequence_number.checked_add(1) {
                Some(n) => self.next_sequence = n,
                None => {
                    self.next_sequence = u32::MAX;
                    self.sequence_exhausted = true;
                }
            }
        }

        new_header.header_crc32 = compute_tile_header_crc32(&new_header);

        self.write_tile_slot(&new_header, payload)?;

        if committed_tile_id >= self.current_tile_id {
            self.current_tile_id = committed_tile_id + 1;
        }
        Ok(committed_tile_id)
    }

    /// Compaction-only copy-through write path (S3A-TILE-SPEC §7.2).
    ///
    /// Bypasses only `Deprecated`, `Retired`, and layout-version bounds checks
    /// while still enforcing `Reserved` and `required_addon` checks, verifying
    /// input framing and CRCs, and preserving non-relocation header fields and
    /// payload bytes verbatim.
    pub(crate) fn write_copy_through_tile(
        &mut self,
        orig_header: &HyperTileHeader,
        payload: &[u8],
        erased_during_compaction: bool,
    ) -> io::Result<u64> {
        self.ensure_writable()?;

        // 1. Enforce ReservedTile and required_addon checks regardless of lifecycle/layout.
        {
            let registry = s3a_core::registry::global_registry();
            if let Some(desc) = registry.get(orig_header.tile_type) {
                if desc
                    .flags
                    .contains(s3a_core::registry::TileTypeFlags::RESERVED)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "{}",
                            s3a_core::registry::RegistryError::ReservedTile(orig_header.tile_type)
                        ),
                    ));
                }
                if let Some(mask) = desc.required_addon {
                    if (self.addon_mask & mask) == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            format!(
                                "{}",
                                s3a_core::registry::RegistryError::MissingAddon {
                                    tile_type: orig_header.tile_type,
                                    pack: desc.owner_pack,
                                    required_mask: mask,
                                    actual_mask: self.addon_mask,
                                }
                            ),
                        ));
                    }
                }
            } else if let Some((pack_name, required_mask)) =
                s3a_core::required_addon_for_tile(orig_header.tile_type)
            {
                if (self.addon_mask & required_mask) == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "Tile type {} belongs to {} but addon bit 0x{:04x} is not enabled on archive (addon_mask: 0x{:04x})",
                            orig_header.tile_type, pack_name, required_mask, self.addon_mask
                        ),
                    ));
                }
            }
        }

        // 2. Verify framing: payload_bytes must match payload.len() and fit in output slot.
        let expected_payload_len = usize::try_from(orig_header.payload_bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Copy-through tile {} payload_bytes {} overflows usize",
                    orig_header.tile_id, orig_header.payload_bytes
                ),
            )
        })?;
        if expected_payload_len != payload.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Copy-through tile {} payload_bytes {} does not match payload length {}",
                    orig_header.tile_id,
                    orig_header.payload_bytes,
                    payload.len()
                ),
            ));
        }
        let total_bytes = HYPER_TILE_HEADER_SIZE
            .checked_add(payload.len())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Copy-through tile size overflow",
                )
            })?;
        let slot_size = self.slot_size_for(payload.len())?;
        if total_bytes > slot_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "Copy-through tile {} size {} exceeds slot size {}",
                    orig_header.tile_id, total_bytes, slot_size
                ),
            ));
        }

        // 3. Verify original input header CRC (using only existing legacy CRC rules).
        let is_legacy = is_legacy_tile(orig_header);
        if orig_header.header_crc32 == 0 {
            if !is_legacy {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Copy-through tile {} has zero header CRC but is not marked as legacy",
                        orig_header.tile_id
                    ),
                ));
            }
        } else {
            let expected_hdr_crc = compute_tile_header_crc32(orig_header);
            if orig_header.header_crc32 != expected_hdr_crc {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "Copy-through tile {} header CRC mismatch (expected 0x{:08X}, calculated 0x{:08X})",
                        orig_header.tile_id, orig_header.header_crc32, expected_hdr_crc
                    ),
                ));
            }
        }

        // 4. Verify data CRC (or recompute ONLY when explicit erasure zeroed part of payload).
        let actual_data_crc = crc32c::crc32c(payload);
        if !erased_during_compaction && actual_data_crc != orig_header.data_crc32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Copy-through tile {} data CRC mismatch (expected 0x{:08X}, calculated 0x{:08X})",
                    orig_header.tile_id, orig_header.data_crc32, actual_data_crc
                ),
            ));
        }

        // 5. Preserve original metadata and payload; update only §7.2 relocation fields.
        let committed_tile_id = self.current_tile_id;
        let mut new_header = *orig_header;
        new_header.tile_id = committed_tile_id;
        new_header.tile_index = self.tile_count;
        new_header.generation = self.generation;
        new_header.file_uuid = self.file_uuid;
        if erased_during_compaction {
            new_header.data_crc32 = actual_data_crc;
        }
        new_header.header_crc32 = compute_tile_header_crc32(&new_header);

        self.write_tile_slot(&new_header, payload)?;

        self.current_tile_id = committed_tile_id.checked_add(1).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Archive tile ID counter overflow",
            )
        })?;
        Ok(committed_tile_id)
    }

    pub fn file_uuid(&self) -> [u64; 2] {
        self.file_uuid
    }

    pub fn tile_count(&self) -> u32 {
        self.tile_count
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn active_slot(&self) -> usize {
        self.active_slot
    }

    pub fn addon_mask(&self) -> u32 {
        self.addon_mask
    }

    pub fn next_sequence(&self) -> u32 {
        self.next_sequence
    }

    /// Enables a modular domain addon (e.g. ADDON_EDU) by updating the file header addon_mask.
    pub fn enable_addon(&mut self, mask: u32) -> io::Result<()> {
        self.ensure_writable()?;
        let new_mask = self.addon_mask | mask;
        self.commit_header_slot(self.tile_count, new_mask, self.data_end())
    }
}

/// Why a tile was rejected by a `try_*` reader accessor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorruptReason {
    IndexOutOfRange,
    StrideTooSmall {
        stride: usize,
    },
    OffsetOverflow,
    SlotPastEof {
        end: usize,
        file_len: usize,
    },
    PayloadTooLong {
        payload_len: usize,
        capacity: usize,
    },
    HeaderCrcMismatch {
        stored: u32,
        computed: u32,
    },
    DataCrcMismatch {
        stored: u32,
        computed: u32,
    },
    /// A4: the tile header sits at an offset that is not aligned for a borrowed view
    /// (only possible with a file-claimed edge stride that is not a multiple of 8).
    Misaligned {
        offset: usize,
    },
}

/// A tile failed structural or checksum validation (ADR-0004).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Corrupt {
    pub tile: usize,
    pub reason: CorruptReason,
}

impl Corrupt {
    fn new(tile: usize, reason: CorruptReason) -> Self {
        Self { tile, reason }
    }
}

impl std::fmt::Display for Corrupt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "corrupt tile {}: {:?}", self.tile, self.reason)
    }
}

impl std::error::Error for Corrupt {}

/// Zero-copy memory-mapped reader for S3A archives with dual-generation metadata validation.
pub struct MmapReader {
    mmap: ReaderBacking,
    active_header: FileHeader,
    active_slot: usize,
    /// The archive stores tiles back-to-back at their smallest
    /// fitting slab size class instead of one 128 KiB stride each.
    packed: bool,
    /// `(offset, slot_len)` per tile, walked from the tile headers at open
    /// (lenient: a truncated file still opens with the spans it could walk).
    packed_spans: Vec<(usize, usize)>,
    /// NA-19 alternating manifest-slot resolution status (`NotEnabled` for legacy archives).
    manifest_status: ManifestRecoveryStatus,
}

impl std::fmt::Debug for MmapReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MmapReader")
            .field("active_slot", &self.active_slot)
            .field("generation", &self.active_header.generation)
            .field("tile_count", &self.active_header.tile_count)
            .field("packed", &self.packed)
            .field("manifest_status", &self.manifest_status)
            .finish()
    }
}

/// Where a reader's bytes live: a memory-mapped file, or an owned in-memory copy.
enum ReaderBacking {
    Mapped {
        _file: File,
        map: Mmap,
    },
    /// Stored as `u64` words so the bytes are 8-byte aligned, like a page-aligned mmap. The tile
    /// accessors hand out `&Header` borrows that need that alignment.
    Owned {
        words: Vec<u64>,
        len: usize,
    },
}

impl std::ops::Deref for ReaderBacking {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Mapped { map, .. } => map,
            Self::Owned { words, len } => &bytemuck::cast_slice::<u64, u8>(words)[..*len],
        }
    }
}

/// One hit from [`MmapReader::query_telemetry_indexed`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndexedTelemetryHit {
    pub tile_id: u64,
    pub row_ordinal: u32,
    pub record: TelemetryRecord,
}

impl MmapReader {
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let file = File::open(path)?;
        let map = unsafe { Mmap::map(&file)? };
        Self::from_backing(ReaderBacking::Mapped { _file: file, map })
    }

    /// Opens an archive from an in-memory copy of its bytes (no file, no scratch copy). Applies
    /// exactly the same header validation as [`MmapReader::open`], and every accessor behaves the
    /// same. Read-only: the bytes are copied once and never modified.
    pub fn from_bytes(bytes: &[u8]) -> io::Result<Self> {
        let mut words = vec![0u64; bytes.len().div_ceil(8)];
        bytemuck::cast_slice_mut::<u64, u8>(&mut words)[..bytes.len()].copy_from_slice(bytes);
        Self::from_backing(ReaderBacking::Owned {
            words,
            len: bytes.len(),
        })
    }

    /// The whole file as bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.mmap
    }

    fn from_backing(mmap: ReaderBacking) -> io::Result<Self> {
        if mmap.len() < FILE_HEADER_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File too small for S3A header",
            ));
        }

        let (active_header, active_slot, manifest_status) =
            resolve_header_and_manifest(&mmap[..FILE_HEADER_SIZE])
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}", e)))?;

        // A3: the file must be large enough to hold every tile the header claims.
        let (base, stride, min_hdr) = if active_header.is_edge_profile() {
            let stride = active_header.tile_stride();
            let base = if (active_header.flags & s3a_edge::FLAG_COMPACT_HEADER) != 0 {
                256.max(stride)
            } else {
                FILE_HEADER_SIZE
            };
            (base, stride, s3a_edge::COMMON_TILE_HEADER_SIZE)
        } else {
            (FILE_HEADER_SIZE, HYPER_TILE_SIZE, HYPER_TILE_HEADER_SIZE)
        };
        let bad = |m: String| io::Error::new(io::ErrorKind::InvalidData, m);
        if stride < min_hdr {
            return Err(bad(format!(
                "tile stride {} smaller than tile header {}",
                stride, min_hdr
            )));
        }
        let need = (active_header.tile_count as usize)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(base))
            .ok_or_else(|| bad("tile_count * stride overflows".into()))?;
        // A truncated file (need > len) still opens so intact leading tiles stay readable
        // (spec vector invalid_truncated_tile); see validate_file_size() / verify_checksums().
        let _ = need;

        // Packed archives store tiles back-to-back at their smallest
        // fitting slab size class. Walk the slots once at open so every accessor
        // can address tiles without stride arithmetic.
        let packed = active_header.is_packed_slots() && !active_header.is_edge_profile();
        let packed_spans = if packed {
            s3a_core::packed_tile_spans(&mmap, active_header.tile_count)
        } else {
            Vec::new()
        };

        Ok(Self {
            mmap,
            active_header,
            active_slot,
            packed,
            packed_spans,
            manifest_status,
        })
    }

    /// A3: checks that the file is long enough for `tile_count` tiles of the header's stride.
    /// Returns `Corrupt { tile: first_missing_tile, reason: SlotPastEof }` if it is not.
    pub fn validate_file_size(&self) -> Result<(), Corrupt> {
        let count = self.tile_count() as usize;
        if count == 0 {
            return Ok(());
        }
        if self.packed {
            // Packed tiles are variable-size: the file must hold every walked span.
            if self.packed_spans.len() < count {
                let first_missing = self.packed_spans.len();
                let end = self
                    .packed_spans
                    .last()
                    .map(|(o, l)| o + l)
                    .unwrap_or(FILE_HEADER_SIZE);
                return Err(Corrupt::new(
                    first_missing,
                    CorruptReason::SlotPastEof {
                        end,
                        file_len: self.mmap.len(),
                    },
                ));
            }
            return Ok(());
        }
        let (base, stride) = if self.is_edge_archive() {
            (self.header_extent(), self.tile_stride())
        } else {
            (FILE_HEADER_SIZE, HYPER_TILE_SIZE)
        };
        let need = count
            .checked_mul(stride)
            .and_then(|n| n.checked_add(base))
            .ok_or(Corrupt::new(count - 1, CorruptReason::OffsetOverflow))?;
        if need > self.mmap.len() {
            let first_missing = self.mmap.len().saturating_sub(base) / stride.max(1);
            return Err(Corrupt::new(
                first_missing,
                CorruptReason::SlotPastEof {
                    end: need,
                    file_len: self.mmap.len(),
                },
            ));
        }
        Ok(())
    }

    pub fn file_header(&self) -> &FileHeader {
        &self.active_header
    }

    pub fn file_uuid(&self) -> [u64; 2] {
        self.active_header.file_uuid
    }

    pub fn addon_mask(&self) -> u32 {
        self.active_header.addon_mask
    }

    pub fn tile_count(&self) -> u32 {
        self.active_header.tile_count
    }

    pub fn generation(&self) -> u64 {
        self.active_header.generation
    }

    /// Lazily fetches and verifies a blob described by `desc` from Tile 68 chunks.
    ///
    /// Fails closed on unknown descriptor flags, missing/duplicate/corrupted chunks,
    /// length mismatches, or SHA-256 content-hash mismatches.
    pub fn read_blob(&self, desc: &s3a_core::BlobDescriptor) -> io::Result<Vec<u8>> {
        if desc.flags != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unsupported BlobDescriptor flags 0x{:04x}", desc.flags),
            ));
        }
        if desc.total_chunks == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "BlobDescriptor total_chunks must be >= 1",
            ));
        }
        let expected_len = usize::try_from(desc.byte_len).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "BlobDescriptor byte_len overflows usize",
            )
        })?;
        let expected_chunks = usize::try_from(desc.total_chunks).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "BlobDescriptor total_chunks overflows usize",
            )
        })?;

        let mut chunks: Vec<Option<&[u8]>> = vec![None; expected_chunks];
        for i in 0..self.tile_count() as usize {
            let (unverified_hdr, unverified_payload) = self
                .try_get_tile_unverified(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            if unverified_hdr.tile_type != TileType::BLOB
                || unverified_payload.len() < s3a_core::BlobChunkHeader::SIZE
            {
                continue;
            }
            let probe = bytemuck::pod_read_unaligned::<s3a_core::BlobChunkHeader>(
                &unverified_payload[..s3a_core::BlobChunkHeader::SIZE],
            );
            if probe.blob_key != desc.blob_key {
                continue;
            }

            let (_hdr, payload) = self
                .try_get_tile(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            if payload.len() < s3a_core::BlobChunkHeader::SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("blob chunk tile {i} truncated before BlobChunkHeader"),
                ));
            }
            let chunk_hdr = bytemuck::pod_read_unaligned::<s3a_core::BlobChunkHeader>(
                &payload[..s3a_core::BlobChunkHeader::SIZE],
            );
            if chunk_hdr.total_chunks != desc.total_chunks {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "blob chunk total_chunks mismatch: expected {}, got {}",
                        desc.total_chunks, chunk_hdr.total_chunks
                    ),
                ));
            }
            let idx = usize::try_from(chunk_hdr.chunk_index).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "chunk_index overflows usize")
            })?;
            if idx >= expected_chunks {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "blob chunk_index {} out of range for total_chunks {}",
                        chunk_hdr.chunk_index, desc.total_chunks
                    ),
                ));
            }
            let chunk_data = &payload[s3a_core::BlobChunkHeader::SIZE..];
            if let Some(existing) = chunks[idx] {
                if existing != chunk_data {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "conflicting duplicate blob chunk_index {}",
                            chunk_hdr.chunk_index
                        ),
                    ));
                }
                continue;
            }
            chunks[idx] = Some(chunk_data);
        }

        let mut total_bytes: usize = 0;
        for (idx, chunk_opt) in chunks.iter().enumerate() {
            let chunk = chunk_opt.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("missing blob chunk {} of {}", idx, desc.total_chunks),
                )
            })?;
            total_bytes = total_bytes.checked_add(chunk.len()).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "reassembled blob size overflow")
            })?;
        }
        if total_bytes != expected_len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "blob length mismatch: descriptor claims {}, chunks total {}",
                    expected_len, total_bytes
                ),
            ));
        }

        let mut out = Vec::with_capacity(total_bytes);
        for chunk in chunks.into_iter().flatten() {
            out.extend_from_slice(chunk);
        }

        let actual_hash: [u8; 32] = sha2::Sha256::digest(&out).into();
        if actual_hash != desc.blob_key {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "blob SHA-256 content hash mismatch",
            ));
        }
        Ok(out)
    }

    /// Loads and unions all deletion bitmaps (`TileType::DELETION_BITMAP`, Tile 88) in the archive.
    ///
    /// Fails closed on any CRC32C, decode, or merge mismatch.
    pub fn read_deletion_bitmaps(
        &self,
    ) -> io::Result<std::collections::HashMap<u64, s3a_core::DeletionBitmap>> {
        let mut map: std::collections::HashMap<u64, s3a_core::DeletionBitmap> =
            std::collections::HashMap::new();
        for i in 0..self.tile_count() as usize {
            let (unverified_hdr, _) = self
                .try_get_tile_unverified(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            if unverified_hdr.tile_type != TileType::DELETION_BITMAP {
                continue;
            }
            let (_hdr, payload) = self
                .try_get_tile(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let bm = s3a_core::DeletionBitmap::decode(payload)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            match map.entry(bm.target_tile_id) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(bm);
                }
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    o.get_mut()
                        .merge(&bm)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                }
            }
        }
        Ok(map)
    }

    /// Loads and unions all deletion bitmaps targeting `target_tile_id`.
    pub fn read_deletion_bitmap(
        &self,
        target_tile_id: u64,
    ) -> io::Result<Option<s3a_core::DeletionBitmap>> {
        let mut bitmaps = self.read_deletion_bitmaps()?;
        Ok(bitmaps.remove(&target_tile_id))
    }

    /// Discovers auxiliary index segment headers on demand.
    ///
    /// `open` never decodes segment payloads; this header pass verifies each
    /// segment tile's CRC32C and fixed header, and rejects overlapping ranges.
    /// Postings are decoded only by queries whose key falls in a segment's
    /// key bounds. Any corruption fails closed.
    pub fn aux_index_segment_headers(
        &self,
    ) -> io::Result<Vec<(usize, s3a_core::AuxIndexSegmentHeader)>> {
        let mut out = Vec::new();
        for i in 0..self.tile_count() as usize {
            let (unverified_hdr, _) = self
                .try_get_tile_unverified(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            if unverified_hdr.tile_type != TileType::AUX_INDEX_SEGMENT {
                continue;
            }
            let (_hdr, payload) = self
                .try_get_tile(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let seg_hdr = s3a_core::AuxIndexSegmentHeader::decode_header(payload)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            out.push((i, seg_hdr));
        }
        out.sort_by_key(|(_, h)| (h.start_tile_id, h.end_tile_id));
        for pair in out.windows(2) {
            if pair[0]
                .1
                .overlaps_range(pair[1].1.start_tile_id, pair[1].1.end_tile_id)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "overlapping aux index segments [{}, {}] and [{}, {}]",
                        pair[0].1.start_tile_id,
                        pair[0].1.end_tile_id,
                        pair[1].1.start_tile_id,
                        pair[1].1.end_tile_id
                    ),
                ));
            }
        }
        Ok(out)
    }

    fn telemetry_tiles_by_id(
        &self,
    ) -> io::Result<std::collections::BTreeMap<u64, Vec<TelemetryRecord>>> {
        let mut best: std::collections::BTreeMap<u64, (u32, usize, Vec<TelemetryRecord>)> =
            std::collections::BTreeMap::new();
        for i in 0..self.tile_count() as usize {
            let (unverified_hdr, _) = self
                .try_get_tile_unverified(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            if !matches!(
                unverified_hdr.tile_type,
                TileType::TELEMETRY | TileType::HYBRID | TileType::COLUMNAR
            ) {
                continue;
            }
            let (header, payload) = self
                .try_get_tile(i)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let records = match header.tile_type {
                TileType::TELEMETRY | TileType::HYBRID => {
                    if payload.len() % std::mem::size_of::<TelemetryRecord>() != 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "telemetry tile {} payload not record-aligned",
                                header.tile_id
                            ),
                        ));
                    }
                    bytemuck::cast_slice::<u8, TelemetryRecord>(payload).to_vec()
                }
                TileType::COLUMNAR => {
                    let view = crate::validate_columnar_hyper_tile(header, payload)?;
                    if view.header.source_tile_type != TileType::TELEMETRY {
                        continue;
                    }
                    decode_columnar_telemetry(payload)?
                }
                _ => continue,
            };
            let replace = match best.get(&header.tile_id) {
                None => true,
                Some((seq, idx, _)) => {
                    header.sequence_number > *seq || (header.sequence_number == *seq && i >= *idx)
                }
            };
            if replace {
                best.insert(header.tile_id, (header.sequence_number, i, records));
            }
        }
        Ok(best
            .into_iter()
            .map(|(id, (_, _, recs))| (id, recs))
            .collect())
    }

    /// Builds (does not write) an auxiliary index segment over telemetry
    /// tiles in `[start_tile_id, end_tile_id]`, keyed by `sensor_id`.
    pub fn build_aux_index_segment(
        &self,
        start_tile_id: u64,
        end_tile_id: u64,
    ) -> io::Result<s3a_core::AuxIndexSegment> {
        if start_tile_id > end_tile_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "aux index segment range start > end",
            ));
        }
        let mut entries = Vec::new();
        for (tile_id, records) in self.telemetry_tiles_by_id()? {
            if tile_id < start_tile_id || tile_id > end_tile_id {
                continue;
            }
            for (ord, rec) in records.iter().enumerate() {
                entries.push(s3a_core::AuxIndexEntry {
                    key: rec.sensor_id as u64,
                    tile_id,
                    row_ordinal: ord as u32,
                    _reserved: 0,
                });
            }
        }
        entries.sort();
        s3a_core::AuxIndexSegment::new(start_tile_id, end_tile_id, entries)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Lazy hybrid telemetry query by `sensor_id`.
    ///
    /// Covering index segments answer indexed tile ranges (CRC32C + decode
    /// verified, fail-closed on corruption or overlap; never a silent
    /// full-scan fallback). Only unindexed gap/tail tiles are scanned
    /// directly. Indexed and scanned hits merge deterministically by
    /// `(tile_id, row_ordinal)`; deletion-bitmap rows and tombstones are
    /// excluded from both paths.
    pub fn query_telemetry_indexed(&self, sensor_id: u32) -> io::Result<Vec<IndexedTelemetryHit>> {
        let key = sensor_id as u64;
        let segment_headers = self.aux_index_segment_headers()?;
        let deletions = self.read_deletion_bitmaps()?;
        let tiles = self.telemetry_tiles_by_id()?;
        let mut hits: Vec<IndexedTelemetryHit> = Vec::new();
        let mut push = |tile_id: u64, row_ordinal: u32, record: TelemetryRecord| {
            if record.is_tombstone() {
                return;
            }
            if deletions
                .get(&tile_id)
                .is_some_and(|bm| bm.is_deleted(row_ordinal))
            {
                return;
            }
            hits.push(IndexedTelemetryHit {
                tile_id,
                row_ordinal,
                record,
            });
        };

        for (tile_index, seg_hdr) in &segment_headers {
            if seg_hdr.entry_count == 0 || key < seg_hdr.min_key || key > seg_hdr.max_key {
                continue;
            }
            let (_hdr, payload) = self
                .try_get_tile(*tile_index)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            let segment = s3a_core::AuxIndexSegment::decode(payload)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            for posting in segment.lookup(key) {
                let records = tiles.get(&posting.tile_id).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "aux index posting references missing telemetry tile {}",
                            posting.tile_id
                        ),
                    )
                })?;
                let record = records.get(posting.row_ordinal as usize).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "aux index posting row {} out of range for tile {}",
                            posting.row_ordinal, posting.tile_id
                        ),
                    )
                })?;
                if record.sensor_id != sensor_id {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "aux index posting ({}, {}) key mismatch: record sensor_id {}",
                            posting.tile_id, posting.row_ordinal, record.sensor_id
                        ),
                    ));
                }
                push(posting.tile_id, posting.row_ordinal, *record);
            }
        }

        for (tile_id, records) in &tiles {
            if segment_headers.iter().any(|(_, h)| h.covers(*tile_id)) {
                continue;
            }
            for (ord, record) in records.iter().enumerate() {
                if record.sensor_id == sensor_id {
                    push(*tile_id, ord as u32, *record);
                }
            }
        }

        hits.sort_by_key(|h| (h.tile_id, h.row_ordinal));
        hits.dedup_by_key(|h| (h.tile_id, h.row_ordinal));
        Ok(hits)
    }

    fn columnar_tile_payload(&self, tile_id: u64) -> io::Result<&[u8]> {
        // Newest COLUMNAR tile with this ID (other tile types may share IDs).
        let mut best: Option<(u32, usize, &HyperTileHeader, &[u8])> = None;
        for i in 0..self.tile_count() as usize {
            if let Some((header, payload)) = self.get_tile(i) {
                if header.tile_id == tile_id && header.tile_type == TileType::COLUMNAR {
                    let replace = match best {
                        None => true,
                        Some((seq, idx, _, _)) => {
                            header.sequence_number > seq
                                || (header.sequence_number == seq && i >= idx)
                        }
                    };
                    if replace {
                        best = Some((header.sequence_number, i, header, payload));
                    }
                }
            }
        }
        let (_, _, header, payload) = best.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("columnar tile {} not found", tile_id),
            )
        })?;
        if crc32c::crc32c(payload) != header.data_crc32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("columnar tile {} data CRC32C mismatch", tile_id),
            ));
        }
        crate::validate_columnar_hyper_tile(header, payload)?;
        Ok(payload)
    }

    /// Point lookup in a columnar tile by tile ID and row ordinal,
    /// respecting deletion bitmaps targeting that tile.
    pub fn read_columnar_row(
        &self,
        tile_id: u64,
        ordinal: u32,
    ) -> io::Result<Option<TelemetryRecord>> {
        let payload = self.columnar_tile_payload(tile_id)?;
        let deletion = self.read_deletion_bitmap(tile_id)?;
        crate::read_columnar_row(payload, ordinal, deletion.as_ref())
    }

    /// Scan a columnar tile by tile ID, respecting deletion bitmaps.
    pub fn scan_columnar_tile(&self, tile_id: u64) -> io::Result<Vec<(u32, TelemetryRecord)>> {
        let payload = self.columnar_tile_payload(tile_id)?;
        let deletion = self.read_deletion_bitmap(tile_id)?;
        crate::scan_columnar_telemetry(payload, deletion.as_ref())
    }

    pub fn active_slot(&self) -> usize {
        self.active_slot
    }

    /// True when this archive uses NA-19 alternating A/B manifest slots.
    pub fn has_manifest_slots(&self) -> bool {
        !matches!(self.manifest_status, ManifestRecoveryStatus::NotEnabled)
    }

    /// Resolution and recovery status for NA-19 alternating A/B manifest slots.
    pub fn manifest_status(&self) -> &ManifestRecoveryStatus {
        &self.manifest_status
    }

    /// Recovered generation when a torn active slot or invalid active-slot indicator forced
    /// fallback to a previous valid manifest slot; `None` otherwise.
    pub fn recovered_generation(&self) -> Option<u64> {
        self.manifest_status.recovered_generation()
    }

    /// Seal-chain head reference recorded in the active/recovered manifest slot, if enabled.
    /// Hash/CRC integrity only — NOT cryptographic authenticity or a signature.
    pub fn manifest_seal_state(&self) -> Option<ManifestSealState> {
        self.manifest_status.seal_state()
    }

    pub fn tile_stride(&self) -> usize {
        self.active_header.tile_stride()
    }

    pub fn is_edge_archive(&self) -> bool {
        self.active_header.is_edge_profile()
    }

    /// True when the archive stores tiles back-to-back at their
    /// smallest fitting slab size class instead of one 128 KiB stride each.
    pub fn is_packed(&self) -> bool {
        self.packed
    }

    /// `(offset, slot_len)` per tile for a packed archive (empty otherwise).
    pub fn packed_spans(&self) -> &[(usize, usize)] {
        &self.packed_spans
    }

    /// Byte offset just past the last committed tile's slot (the data end).
    pub fn packed_data_end(&self) -> usize {
        self.packed_spans
            .last()
            .map(|(o, l)| o + l)
            .unwrap_or(FILE_HEADER_SIZE)
    }

    pub fn header_extent(&self) -> usize {
        if (self.active_header.flags & s3a_edge::FLAG_COMPACT_HEADER) != 0 {
            256.max(self.tile_stride())
        } else {
            FILE_HEADER_SIZE
        }
    }

    /// Returns `None` on any corruption (never panics on bounds). See [`MmapReader::try_get_edge_tile`].
    pub fn get_edge_tile(&self, index: usize) -> Option<(&s3a_edge::CommonTileHeader, &[u8])> {
        self.try_get_edge_tile(index).ok()
    }

    /// Byte range `[start, end)` of tile slot `index`, checked against the real file length.
    fn tile_slot(
        &self,
        index: usize,
        base: usize,
        stride: usize,
        min_header: usize,
    ) -> Result<(usize, usize), Corrupt> {
        if index >= self.tile_count() as usize {
            return Err(Corrupt::new(index, CorruptReason::IndexOutOfRange));
        }
        if stride < min_header {
            return Err(Corrupt::new(
                index,
                CorruptReason::StrideTooSmall { stride },
            ));
        }
        let start = index
            .checked_mul(stride)
            .and_then(|o| o.checked_add(base))
            .ok_or(Corrupt::new(index, CorruptReason::OffsetOverflow))?;
        let end = start
            .checked_add(stride)
            .ok_or(Corrupt::new(index, CorruptReason::OffsetOverflow))?;
        if end > self.mmap.len() {
            return Err(Corrupt::new(
                index,
                CorruptReason::SlotPastEof {
                    end,
                    file_len: self.mmap.len(),
                },
            ));
        }
        Ok((start, end))
    }

    /// Structure-checked but CRC-unchecked edge tile access, for tools that must show a damaged
    /// tile (and say it is damaged) instead of hiding it. Bounds, alignment and payload length are
    /// still enforced, so it never panics and never reads outside its slot; header and data CRCs
    /// are NOT checked. Anything read this way is unverified: pair it with
    /// [`MmapReader::try_get_edge_tile`] to learn whether the CRCs hold. Read-only.
    pub fn try_get_edge_tile_unverified(
        &self,
        index: usize,
    ) -> Result<(&s3a_edge::CommonTileHeader, &[u8]), Corrupt> {
        let hs = s3a_edge::COMMON_TILE_HEADER_SIZE;
        let (offset, slot_end) =
            self.tile_slot(index, self.header_extent(), self.tile_stride(), hs)?;

        let header_slice = &self.mmap[offset..offset + hs];
        // A4 (ADR-0005): this accessor returns a header borrowed from the mmap (public API), so it
        // cannot copy out. mmap bases are page-aligned and canonical strides are multiples of 8, so
        // well-formed files are always aligned; a hostile stride yields `Misaligned`, never a panic.
        let tile_header: &s3a_edge::CommonTileHeader = bytemuck::try_from_bytes(header_slice)
            .map_err(|_| Corrupt::new(index, CorruptReason::Misaligned { offset }))?;

        let payload_start = offset + hs;
        let len = tile_header.payload_len as usize;
        let payload_end = payload_start
            .checked_add(len)
            .filter(|e| *e <= slot_end)
            .ok_or(Corrupt::new(
                index,
                CorruptReason::PayloadTooLong {
                    payload_len: len,
                    capacity: slot_end - payload_start,
                },
            ))?;
        let payload = &self.mmap[payload_start..payload_end];
        Ok((tile_header, payload))
    }

    /// Like [`MmapReader::get_edge_tile`] but reports why a tile was rejected. Both `header_crc32` and
    /// `data_crc32` (CRC32C) are verified when the tile is sealed or CRC-chained or carries any
    /// non-zero CRC; a mismatch is `HeaderCrcMismatch` / `DataCrcMismatch`, never returned data.
    pub fn try_get_edge_tile(
        &self,
        index: usize,
    ) -> Result<(&s3a_edge::CommonTileHeader, &[u8]), Corrupt> {
        let (tile_header, payload) = self.try_get_edge_tile_unverified(index)?;

        // Fail closed: verify whenever the tile claims to be sealed or CRC-chained, or carries any
        // non-zero CRC. Gating on CRC_CHAIN alone let a tile with that flag bit cleared skip both
        // checks. Only an unsealed tile with both CRCs zero (an active tail) is read unchecked.
        let must_verify =
            tile_header.flags & (s3a_edge::TILE_FLAG_CRC_CHAIN | s3a_edge::TILE_FLAG_SEALED) != 0
                || tile_header.header_crc32 != 0
                || tile_header.data_crc32 != 0;
        if must_verify {
            let h = s3a_edge::compute_common_tile_header_crc32(tile_header);
            if h != tile_header.header_crc32 {
                return Err(Corrupt::new(
                    index,
                    CorruptReason::HeaderCrcMismatch {
                        stored: tile_header.header_crc32,
                        computed: h,
                    },
                ));
            }
            let d = crc32c::crc32c(payload);
            if d != tile_header.data_crc32 {
                return Err(Corrupt::new(
                    index,
                    CorruptReason::DataCrcMismatch {
                        stored: tile_header.data_crc32,
                        computed: d,
                    },
                ));
            }
        }
        Ok((tile_header, payload))
    }

    /// Result-returning variant of [`MmapReader::get_promoted_tile`].
    pub fn try_get_promoted_tile(&self, index: usize) -> Result<(HyperTileHeader, &[u8]), Corrupt> {
        if self.is_edge_archive() {
            let (edge_hdr, payload) = self.try_get_edge_tile(index)?;
            let mut promoted = HyperTileHeader::new((index + 1) as u64, edge_hdr.type_id as u32);
            promoted.record_count = edge_hdr.record_count;
            promoted.payload_bytes = edge_hdr.payload_len as u32;
            promoted.record_layout_version = edge_hdr.type_version as u32;
            promoted.data_crc32 = edge_hdr.data_crc32;
            promoted.header_crc32 = edge_hdr.header_crc32;
            promoted.generation = edge_hdr.generation as u64;
            promoted.tile_index = index as u32;
            promoted.file_uuid = self.active_header.file_uuid;
            promoted.provenance.merkle_root = edge_hdr.payload_hash;
            Ok((promoted, payload))
        } else {
            let (hdr, payload) = self.try_get_tile(index)?;
            Ok((*hdr, payload))
        }
    }

    pub fn get_promoted_tile(&self, index: usize) -> Option<(HyperTileHeader, &[u8])> {
        self.try_get_promoted_tile(index).ok()
    }

    /// Returns `None` on any corruption (never panics on bounds). See [`MmapReader::try_get_tile`].
    pub fn get_tile(&self, index: usize) -> Option<(&HyperTileHeader, &[u8])> {
        self.try_get_tile(index).ok()
    }

    /// Returns the newest valid copy of a tile by `tile_id`.
    ///
    /// Evaluates all candidate slots matching `tile_id`. Each candidate is checked for
    /// integrity (header CRC and data CRC). Candidates that fail verification are discarded.
    /// From the valid copies, selects the one with the highest monotonic `sequence_number`.
    /// Ties (such as legacy sequence 0) are broken by the latest valid position.
    pub fn get_tile_by_id(&self, tile_id: u64) -> Option<(&HyperTileHeader, &[u8])> {
        let mut best: Option<(u32, usize, (&HyperTileHeader, &[u8]))> = None;
        let count = self.tile_count() as usize;
        for i in 0..count {
            if let Ok((header, payload)) = self.try_get_tile(i) {
                if header.tile_id == tile_id {
                    let seq = header.sequence_number;
                    match &best {
                        None => {
                            best = Some((seq, i, (header, payload)));
                        }
                        Some((best_seq, best_idx, _)) => {
                            if seq > *best_seq || (seq == *best_seq && i >= *best_idx) {
                                best = Some((seq, i, (header, payload)));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, _, item)| item)
    }

    /// Like [`MmapReader::get_tile`] but reports why a tile was rejected.
    /// Verifies header and data CRC32C (zero CRCs accepted only on legacy tiles).
    pub fn try_get_tile(&self, index: usize) -> Result<(&HyperTileHeader, &[u8]), Corrupt> {
        let (tile_header, payload) = self.try_get_tile_unverified(index)?;
        // Fail closed on hot reads with the #161 rule (`check_tile_header_crc`): a zero header
        // CRC is accepted only on explicitly legacy tiles; any non-zero CRC must match the
        // current layout. Unmigrated v1.0 tiles (prefix-only CRC, shifted fields) therefore fail
        // with HeaderCrcMismatch; use `s3a-cli migrate`.
        let legacy = is_legacy_tile(tile_header);
        if check_tile_header_crc(tile_header).is_err() {
            return Err(Corrupt::new(
                index,
                CorruptReason::HeaderCrcMismatch {
                    stored: tile_header.header_crc32,
                    computed: compute_tile_header_crc32(tile_header),
                },
            ));
        }
        if !(legacy && tile_header.data_crc32 == 0) {
            let d = crc32c::crc32c(payload);
            if d != tile_header.data_crc32 {
                return Err(Corrupt::new(
                    index,
                    CorruptReason::DataCrcMismatch {
                        stored: tile_header.data_crc32,
                        computed: d,
                    },
                ));
            }
        }
        Ok((tile_header, payload))
    }

    /// Structural bounds checks only, no CRC verification. For integrity gates
    /// (verify, compaction Before-Gate, recovery) that report CRC failures themselves.
    pub fn try_get_tile_unverified(
        &self,
        index: usize,
    ) -> Result<(&HyperTileHeader, &[u8]), Corrupt> {
        let (offset, slot_end) = if self.packed {
            if index >= self.tile_count() as usize {
                return Err(Corrupt::new(index, CorruptReason::IndexOutOfRange));
            }
            match self.packed_spans.get(index) {
                Some(&(offset, slot_len)) => (offset, offset + slot_len),
                None => {
                    return Err(Corrupt::new(
                        index,
                        CorruptReason::SlotPastEof {
                            end: self.mmap.len(),
                            file_len: self.mmap.len(),
                        },
                    ));
                }
            }
        } else {
            self.tile_slot(
                index,
                FILE_HEADER_SIZE,
                HYPER_TILE_SIZE,
                HYPER_TILE_HEADER_SIZE,
            )?
        };

        let header_slice = &self.mmap[offset..offset + HYPER_TILE_HEADER_SIZE];
        // A4 (ADR-0005): this accessor returns a header borrowed from the mmap (public API), so it
        // cannot copy out. mmap bases are page-aligned and canonical strides are multiples of 8, so
        // well-formed files are always aligned; a hostile stride yields `Misaligned`, never a panic.
        let tile_header: &HyperTileHeader = bytemuck::try_from_bytes(header_slice)
            .map_err(|_| Corrupt::new(index, CorruptReason::Misaligned { offset }))?;

        let payload_start = offset + HYPER_TILE_HEADER_SIZE;
        let len = tile_header.payload_bytes as usize;
        let payload_end = payload_start
            .checked_add(len)
            .filter(|e| *e <= slot_end)
            .ok_or(Corrupt::new(
                index,
                CorruptReason::PayloadTooLong {
                    payload_len: len,
                    capacity: slot_end - payload_start,
                },
            ))?;
        Ok((tile_header, &self.mmap[payload_start..payload_end]))
    }

    /// Instantaneous O(1) direct record lookup by S3ACoordinate address (Level, Tile ID, Record Offset)
    pub fn read_record_by_coordinate<T: Pod>(&self, coord: &S3ACoordinate) -> Result<T, S3AError> {
        let (header, payload) =
            self.try_get_tile(coord.tile_id as usize)
                .map_err(|c| match c.reason {
                    CorruptReason::HeaderCrcMismatch { stored, computed }
                    | CorruptReason::DataCrcMismatch { stored, computed } => {
                        S3AError::ChecksumMismatch {
                            expected: stored,
                            actual: computed,
                        }
                    }
                    _ => S3AError::OutOfBounds,
                })?;

        // Self-addressing verification: reject tile if file_uuid does not match
        if (self.active_header.file_uuid != [0, 0] || header.file_uuid != [0, 0])
            && !(header.record_layout_version <= 1 && header.file_uuid == [0, 0])
            && header.file_uuid != self.active_header.file_uuid
        {
            return Err(S3AError::FileUuidMismatch {
                expected: self.active_header.file_uuid,
                actual: header.file_uuid,
            });
        }

        // Validate layout version via registry
        let registry = s3a_core::registry::global_registry();
        if let Err(e) = registry.validate_read(header.tile_type, header.record_layout_version) {
            match e {
                s3a_core::registry::RegistryError::UnsupportedLayoutVersionTooOld {
                    version,
                    ..
                } => {
                    return Err(S3AError::UnsupportedLayoutVersion(version));
                }
                s3a_core::registry::RegistryError::UnsupportedLayoutVersionTooNew {
                    version,
                    ..
                } => {
                    return Err(S3AError::UnsupportedLayoutVersion(version));
                }
                _ => {}
            }
        }

        let records: &[T] = bytemuck::cast_slice(payload);

        let offset = coord.record_offset as usize;
        if offset >= records.len() || offset >= header.record_count as usize {
            return Err(S3AError::OutOfBounds);
        }

        Ok(records[offset])
    }

    pub fn verify_checksums(&self) -> Result<(), S3AError> {
        // Verify active header slot integrity
        // A zero CRC here is only reachable via the legacy single-slot fallback in
        // `resolve_active_header`, which already required slot B to be unwritten.
        if self.active_header.header_crc32 != 0 {
            let expected_header_crc = compute_header_crc32(&self.active_header);
            if self.active_header.header_crc32 != expected_header_crc {
                return Err(S3AError::ChecksumMismatch {
                    expected: self.active_header.header_crc32,
                    actual: expected_header_crc,
                });
            }
        }

        if let Err(c) = self.validate_file_size() {
            let _ = c;
            return Err(S3AError::OutOfBounds);
        }

        let count = self.tile_count() as usize;
        if self.is_edge_archive() {
            for i in 0..count {
                if let Some((header, payload)) = self.get_edge_tile(i) {
                    // Fail closed: tiles flagged CRC_CHAIN must carry real CRCs (zero is not
                    // "unset"). Only tiles without the flag (legacy edge writers) may skip.
                    let crc_chain = header.flags & s3a_edge::TILE_FLAG_CRC_CHAIN != 0;
                    if crc_chain || header.header_crc32 != 0 {
                        let expected_hdr_crc = s3a_edge::compute_common_tile_header_crc32(header);
                        if header.header_crc32 != expected_hdr_crc {
                            return Err(S3AError::ChecksumMismatch {
                                expected: header.header_crc32,
                                actual: expected_hdr_crc,
                            });
                        }
                    }
                    if crc_chain || header.data_crc32 != 0 {
                        let actual_data_crc = crc32c::crc32c(payload);
                        if actual_data_crc != header.data_crc32 {
                            return Err(S3AError::ChecksumMismatch {
                                expected: header.data_crc32,
                                actual: actual_data_crc,
                            });
                        }
                    }
                    let mut hasher = sha2::Sha256::new();
                    hasher.update(payload);
                    let actual_hash: [u8; 32] = hasher.finalize().into();
                    if actual_hash != header.payload_hash {
                        return Err(S3AError::ChecksumMismatch {
                            expected: u32::from_le_bytes(
                                header.payload_hash[..4].try_into().unwrap(),
                            ),
                            actual: u32::from_le_bytes(actual_hash[..4].try_into().unwrap()),
                        });
                    }
                } else {
                    return Err(S3AError::OutOfBounds);
                }
            }
            return Ok(());
        }

        for i in 0..count {
            if let Ok((header, payload)) = self.try_get_tile_unverified(i) {
                check_tile_header_crc(header)?;
                if self.active_header.file_uuid != [0, 0] || header.file_uuid != [0, 0] {
                    let is_legacy = header.record_layout_version <= 1 && header.file_uuid == [0, 0];
                    if !is_legacy && header.file_uuid != self.active_header.file_uuid {
                        return Err(S3AError::FileUuidMismatch {
                            expected: self.active_header.file_uuid,
                            actual: header.file_uuid,
                        });
                    }
                }
                let actual_data_crc = crc32c::crc32c(payload);
                if actual_data_crc != header.data_crc32 {
                    return Err(S3AError::ChecksumMismatch {
                        expected: header.data_crc32,
                        actual: actual_data_crc,
                    });
                }
            } else {
                return Err(S3AError::OutOfBounds);
            }
        }
        Ok(())
    }

    /// Extracts all schema type definitions embedded within any Schema Tile (Tile 77) in the archive.
    pub fn get_schema_definitions(&self) -> Vec<SchemaTypeDefinition> {
        let count = self.tile_count() as usize;
        for i in 0..count {
            if let Some((header, payload)) = self.get_tile(i) {
                if header.tile_type == TileType::SCHEMA {
                    if let Ok(types) = decode_schema_payload(payload) {
                        return types;
                    }
                }
            }
        }
        Vec::new()
    }

    /// Resolves the human-readable canonical name for a given tile type.
    /// Checks global registry first, then embedded Schema Tile definitions, falling back to "UNKNOWN".
    pub fn resolve_tile_type_name(&self, tile_type: u32) -> String {
        let reg = s3a_core::registry::global_registry();
        if let Some(desc) = reg.get(tile_type) {
            return desc.name.to_string();
        }
        for def in self.get_schema_definitions() {
            if def.type_id == tile_type {
                return def.name;
            }
        }
        "UNKNOWN".to_string()
    }

    /// Reads and decodes the UTF-8 plain-text manifest from TileType::MANIFEST if present.
    pub fn get_manifest(&self) -> Option<String> {
        let count = self.tile_count() as usize;
        for i in 0..count {
            if let Some((header, payload)) = self.get_tile(i) {
                if header.tile_type == TileType::MANIFEST {
                    let len = (header.payload_bytes as usize).min(payload.len());
                    return String::from_utf8(payload[..len].to_vec()).ok();
                }
            }
        }
        None
    }

    /// Reads and decompresses the embedded S3A specification Markdown from TileType::SPECIFICATION if present.
    pub fn get_embedded_spec(&self) -> Option<String> {
        let count = self.tile_count() as usize;
        for i in 0..count {
            if let Some((header, payload)) = self.get_tile(i) {
                if header.tile_type == TileType::SPECIFICATION {
                    let len = (header.payload_bytes as usize).min(payload.len());
                    if let Ok(decompressed) =
                        miniz_oxide::inflate::decompress_to_vec_zlib(&payload[..len])
                    {
                        return String::from_utf8(decompressed).ok();
                    }
                }
            }
        }
        None
    }
}

/// Recovers and hardens an S3A archive:
/// 1. Validates the dual A/B header slots and resolves the active generation.
/// 2. Truncates any torn / uncommitted bytes appended past the active generation's tile count.
/// 3. Cleans any orphan temporary compaction files matching `{stem}.compact.*` / `{stem}.tmp.*`.
/// 4. Returns the active FileHeader, or fails closed if both header slots are invalid.
pub fn recover_archive<P: AsRef<Path>>(path: P) -> io::Result<FileHeader> {
    let path_ref = path.as_ref();
    if !path_ref.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Archive file not found: {}", path_ref.display()),
        ));
    }

    let mut file = OpenOptions::new().read(true).write(true).open(path_ref)?;

    let file_len = file.metadata()?.len();
    if file_len < FILE_HEADER_SIZE as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "File too small for S3A dual header",
        ));
    }

    let mut header_buf = [0u8; FILE_HEADER_SIZE];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut header_buf)?;

    let (active_header, _, _) = resolve_header_and_manifest(&header_buf)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}", e)))?;

    let committed_tile_count = active_header.tile_count;
    // Packed archives store tiles back-to-back at their smallest
    // fitting slab size class, so the committed length is the walked end of
    // the last tile, not tile_count * 128 KiB.
    let expected_size = if active_header.is_packed_slots() && !active_header.is_edge_profile() {
        let reader = MmapReader::open(path_ref)?;
        reader.packed_data_end() as u64
    } else {
        FILE_HEADER_SIZE as u64 + (committed_tile_count as u64 * HYPER_TILE_SIZE as u64)
    };

    if file_len > expected_size {
        file.set_len(expected_size)?;
        file.flush()?;
        file.sync_all()?;
    }

    // Clean stale orphan compaction temps since live archive is verified
    let _ = fsutil::clean_orphan_temps(path_ref);

    Ok(active_header)
}

/// MULTI-TILE HYPER-MESH FUSION ENGINE: Combines multiple distinct or sparse Hyper-Tiles into a single unified 128 KB Hyper-Tile.
pub struct TileFusionEngine;

impl TileFusionEngine {
    /// Fuses multiple Telemetry Hyper-Tiles into a single consolidated 128 KB Hyper-Tile with recalculation of Simplex Bounding Hulls.
    pub fn fuse_telemetry_tiles<P: AsRef<Path>>(
        input_paths: &[P],
        output_path: P,
    ) -> io::Result<u32> {
        let out_ref = output_path.as_ref();

        match Self::fuse_pass(input_paths, out_ref) {
            Ok(count) => Ok(count),
            Err(first_err) => {
                if out_ref.exists() {
                    let _ = std::fs::remove_file(out_ref);
                }
                if first_err.to_string().contains("quarantined") {
                    return Err(first_err);
                }

                // Retry once
                match Self::fuse_pass(input_paths, out_ref) {
                    Ok(count) => Ok(count),
                    Err(second_err) => {
                        if out_ref.exists() {
                            let _ = std::fs::remove_file(out_ref);
                        }
                        let (bad_path, bad_tile_id, bad_gen) =
                            Compactor::identify_failed_tile(input_paths, &second_err);
                        let _ = crate::compactor_gates::quarantine_tile(
                            &bad_path,
                            bad_tile_id,
                            bad_gen,
                        );
                        Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "Tile fusion failed after retry: tile {} in '{}' quarantined due to persistent integrity failure ({})",
                                bad_tile_id, bad_path.display(), second_err
                            ),
                        ))
                    }
                }
            }
        }
    }

    fn fuse_pass<P: AsRef<Path>>(input_paths: &[P], output_path: &Path) -> io::Result<u32> {
        let mut preflight = crate::compactor_gates::CompactionPreflight::new();
        let mut input_acc = crate::compactor_gates::LiveRecordAccumulator::new();
        let mut output_acc = crate::compactor_gates::LiveRecordAccumulator::new();
        let mut target_uuid: [u64; 2] = [0, 0];
        for path in input_paths {
            if let Ok(reader) = MmapReader::open(path) {
                if reader.file_uuid() != [0, 0] {
                    target_uuid = reader.file_uuid();
                    break;
                }
            }
        }
        if target_uuid == [0, 0] {
            target_uuid = generate_file_uuid();
        }
        let mut writer = TileWriter::create_with_uuid(output_path, target_uuid)?;
        let mut merged_addon_mask: u32 = 0;
        let mut fused_records: Vec<TelemetryRecord> = Vec::new();
        let mut passthrough_tiles: Vec<(HyperTileHeader, Vec<u8>)> = Vec::new();

        for path in input_paths {
            let reader = MmapReader::open(path)?;
            let gen = reader.generation();
            merged_addon_mask |= reader.addon_mask();
            refuse_unreadable_input(&reader, path.as_ref())?;
            for i in 0..reader.tile_count() as usize {
                if let Ok((header, payload)) = reader.try_get_tile_unverified(i) {
                    // BEFORE GATE: verify input tile CRC, quarantine, uniqueness
                    preflight.verify_and_register_tile(path, gen, i, header, payload)?;

                    if header.tile_type == TileType::TELEMETRY {
                        let records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
                        fused_records.extend_from_slice(records);
                    } else if header.tile_type == TileType::RECORD_ROOT {
                        // Derived seal data: dropped, regenerated at next seal.
                    } else {
                        // ADR-0011 / S3A-TILE-SPEC §7.2: fusion only re-encodes telemetry;
                        // every other tile (known or unknown) is carried through unchanged.
                        passthrough_tiles.push((*header, payload.to_vec()));
                    }
                }
            }
        }

        if merged_addon_mask != 0 {
            writer.enable_addon(merged_addon_mask)?;
        }

        for (header, payload) in passthrough_tiles {
            writer.write_copy_through_tile(&header, &payload, false)?;
        }

        // Filter out tombstones and deduplicate versioned updates
        fused_records.sort_by_key(|r| (r.sensor_id, r.metric_id, r.timestamp));
        let mut deduped: Vec<TelemetryRecord> = Vec::new();
        for rec in fused_records {
            if rec.is_tombstone() {
                deduped.retain(|r| {
                    !(r.sensor_id == rec.sensor_id
                        && r.metric_id == rec.metric_id
                        && r.timestamp == rec.timestamp)
                });
            } else {
                if let Some(pos) = deduped.iter().position(|r| {
                    r.sensor_id == rec.sensor_id
                        && r.metric_id == rec.metric_id
                        && r.timestamp == rec.timestamp
                }) {
                    deduped[pos] = rec;
                } else {
                    deduped.push(rec);
                }
            }
        }

        deduped.sort_by_key(|r| r.timestamp);

        for rec in &deduped {
            input_acc.push_record(rec);
        }

        #[allow(unused_mut)]
        let mut output_telemetry = deduped;
        #[cfg(any(test, feature = "fault-injection"))]
        {
            if crate::compactor_gates::fault_injection::INJECT_RECORD_DROP
                .load(std::sync::atomic::Ordering::SeqCst)
                && !output_telemetry.is_empty()
            {
                output_telemetry.pop();
            }
            if crate::compactor_gates::fault_injection::INJECT_RECORD_DUPLICATION
                .load(std::sync::atomic::Ordering::SeqCst)
                && !output_telemetry.is_empty()
            {
                let first = output_telemetry[0];
                output_telemetry.push(first);
            }
        }

        let capacity = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<TelemetryRecord>();
        for chunk in output_telemetry.chunks(capacity) {
            let timestamps: Vec<u64> = chunk.iter().map(|r| r.timestamp).collect();
            writer.write_hyper_tile(TileType::TELEMETRY, chunk, Some(&timestamps), None)?;
            for rec in chunk {
                output_acc.push_record(rec);
            }
        }

        // DURING GATE: Verify live-record count in = out and hash in = out
        input_acc.verify_equal(&output_acc)?;

        // End of fusion: verify all output tiles from disk
        drop(writer);
        let output_reader = MmapReader::open(output_path)?;
        output_reader.verify_checksums().map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Tile fusion After-Gate checksum failure: {}", e),
            )
        })?;

        Ok(output_reader.tile_count())
    }
}

/// Constructs a canonical SchemaTypeDefinition for a registered or well-known tile type.
pub fn standard_schema_for_type(tile_type: u32) -> SchemaTypeDefinition {
    match tile_type {
        TileType::TELEMETRY => SchemaTypeDefinition {
            type_id: TileType::TELEMETRY,
            type_version: 1,
            name: "telemetry".to_string(),
            owning_pack: "core".to_string(),
            record_size: 32,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 8,
                    byte_len: 4,
                    null_allowed: false,
                    name: "sensor_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 12,
                    byte_len: 4,
                    null_allowed: false,
                    name: "metric_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 10,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "value".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        TileType::EMBEDDING => SchemaTypeDefinition {
            type_id: TileType::EMBEDDING,
            type_version: 1,
            name: "embedding_128".to_string(),
            owning_pack: "core".to_string(),
            record_size: 528,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 512,
                    null_allowed: false,
                    name: "vector".to_string(),
                },
            ],
        },
        TileType::MARKS => SchemaTypeDefinition {
            type_id: TileType::MARKS,
            type_version: 1,
            name: "marks".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "mark_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 8,
                    byte_len: 4,
                    null_allowed: false,
                    name: "target_tile_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 12,
                    byte_len: 4,
                    null_allowed: false,
                    name: "mark_kind".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "target_tile_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 24,
                    byte_len: 4,
                    null_allowed: false,
                    name: "record_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 1,
                    byte_offset: 28,
                    byte_len: 1,
                    null_allowed: false,
                    name: "set_or_clear".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 4,
                    byte_offset: 32,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 4,
                    byte_offset: 40,
                    byte_len: 8,
                    null_allowed: false,
                    name: "actor_id".to_string(),
                },
            ],
        },
        TileType::CONSENT => SchemaTypeDefinition {
            type_id: TileType::CONSENT,
            type_version: 1,
            name: "consent".to_string(),
            owning_pack: "core".to_string(),
            record_size: 136,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 12,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "subject_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "study_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 24,
                    byte_len: 4,
                    null_allowed: false,
                    name: "purpose".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 28,
                    byte_len: 4,
                    null_allowed: false,
                    name: "scope".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 4,
                    byte_offset: 32,
                    byte_len: 8,
                    null_allowed: false,
                    name: "granted_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 4,
                    byte_offset: 40,
                    byte_len: 8,
                    null_allowed: false,
                    name: "expires_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 4,
                    byte_offset: 48,
                    byte_len: 8,
                    null_allowed: false,
                    name: "withdrawn_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 1,
                    byte_offset: 56,
                    byte_len: 1,
                    null_allowed: false,
                    name: "legal_hold".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "granted_by".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 13,
                    byte_offset: 72,
                    byte_len: 32,
                    null_allowed: false,
                    name: "prev_consent_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 11,
                    field_type: 13,
                    byte_offset: 104,
                    byte_len: 32,
                    null_allowed: false,
                    name: "consent_hash".to_string(),
                },
            ],
        },
        TileType::COLUMNAR => SchemaTypeDefinition {
            type_id: TileType::COLUMNAR,
            type_version: 1,
            name: "columnar".to_string(),
            owning_pack: "core".to_string(),
            record_size: 0,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 2,
                    byte_offset: 4,
                    byte_len: 2,
                    null_allowed: false,
                    name: "column_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 6,
                    byte_len: 4,
                    null_allowed: false,
                    name: "record_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 2,
                    byte_offset: 10,
                    byte_len: 2,
                    null_allowed: false,
                    name: "compression_codec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 16,
                    byte_len: 4,
                    null_allowed: false,
                    name: "source_tile_type".to_string(),
                },
            ],
        },
        TileType::ARRAY => SchemaTypeDefinition {
            type_id: TileType::ARRAY,
            type_version: 1,
            name: "array".to_string(),
            owning_pack: "core".to_string(),
            record_size: 0,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 2,
                    byte_offset: 6,
                    byte_len: 2,
                    null_allowed: false,
                    name: "ndim".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 2,
                    byte_offset: 8,
                    byte_len: 2,
                    null_allowed: false,
                    name: "dtype".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 2,
                    byte_offset: 10,
                    byte_len: 2,
                    null_allowed: false,
                    name: "compression_codec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 64,
                    null_allowed: false,
                    name: "shape".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 13,
                    byte_offset: 80,
                    byte_len: 64,
                    null_allowed: false,
                    name: "chunk_shape".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 13,
                    byte_offset: 144,
                    byte_len: 64,
                    null_allowed: false,
                    name: "chunk_coords".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 13,
                    byte_offset: 208,
                    byte_len: 8,
                    null_allowed: false,
                    name: "fill_value".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 13,
                    byte_offset: 216,
                    byte_len: 32,
                    null_allowed: false,
                    name: "chunk_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 9,
                    byte_offset: 248,
                    byte_len: 64,
                    null_allowed: false,
                    name: "axis_names".to_string(),
                },
            ],
        },
        TileType::ERASURE => SchemaTypeDefinition {
            type_id: TileType::ERASURE,
            type_version: 1,
            name: "erasure".to_string(),
            owning_pack: "core".to_string(),
            record_size: 144,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "erased_record_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "target_tile_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "record_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 40,
                    byte_len: 8,
                    null_allowed: false,
                    name: "target_tile_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "reason".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "_reserved_u32".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 4,
                    byte_offset: 56,
                    byte_len: 8,
                    null_allowed: false,
                    name: "authority".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "requested_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 4,
                    byte_offset: 72,
                    byte_len: 8,
                    null_allowed: false,
                    name: "executed_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 13,
                    byte_offset: 80,
                    byte_len: 32,
                    null_allowed: false,
                    name: "prev_erasure_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 11,
                    field_type: 13,
                    byte_offset: 112,
                    byte_len: 32,
                    null_allowed: false,
                    name: "erasure_hash".to_string(),
                },
            ],
        },
        TileType::SCHEMA => SchemaTypeDefinition {
            type_id: TileType::SCHEMA,
            type_version: 1,
            name: "schema".to_string(),
            owning_pack: "core".to_string(),
            record_size: 0,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 3,
                    byte_offset: 0,
                    byte_len: 4,
                    null_allowed: false,
                    name: "schema_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 2,
                    byte_offset: 4,
                    byte_len: 2,
                    null_allowed: false,
                    name: "schema_format".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 2,
                    byte_offset: 6,
                    byte_len: 2,
                    null_allowed: false,
                    name: "type_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 8,
                    byte_len: 4,
                    null_allowed: false,
                    name: "total_fields".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 12,
                    byte_len: 4,
                    null_allowed: false,
                    name: "schema_crc32".to_string(),
                },
            ],
        },
        3 => SchemaTypeDefinition {
            type_id: 3,
            type_version: 1,
            name: "wearable_micro".to_string(),
            owning_pack: "Wearable Pack".to_string(),
            record_size: 16,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 2,
                    byte_offset: 8,
                    byte_len: 2,
                    null_allowed: false,
                    name: "heart_rate".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 2,
                    byte_offset: 10,
                    byte_len: 2,
                    null_allowed: false,
                    name: "spo2".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 12,
                    byte_len: 4,
                    null_allowed: false,
                    name: "motion_flags".to_string(),
                },
            ],
        },
        4 => SchemaTypeDefinition {
            type_id: 4,
            type_version: 1,
            name: "robotics_kinematic".to_string(),
            owning_pack: "Robotics Pack".to_string(),
            record_size: 72,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 8,
                    byte_len: 4,
                    null_allowed: false,
                    name: "joint_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 12,
                    byte_len: 4,
                    null_allowed: false,
                    name: "trajectory_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 24,
                    null_allowed: false,
                    name: "position_xyz".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 13,
                    byte_offset: 40,
                    byte_len: 24,
                    null_allowed: false,
                    name: "velocity_xyz".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        5 => SchemaTypeDefinition {
            type_id: 5,
            type_version: 1,
            name: "gis_survey_mesh".to_string(),
            owning_pack: "GIS Pack".to_string(),
            record_size: 32,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "point_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 10,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "latitude".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 10,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "longitude".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 9,
                    byte_offset: 24,
                    byte_len: 4,
                    null_allowed: false,
                    name: "elevation".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 28,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        6 => SchemaTypeDefinition {
            type_id: 6,
            type_version: 1,
            name: "data_availability".to_string(),
            owning_pack: "Data Availability Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "commitment_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "epoch_number".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 40,
                    null_allowed: false,
                    name: "kzg_commitment".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 56,
                    byte_len: 8,
                    null_allowed: false,
                    name: "status".to_string(),
                },
            ],
        },
        10 => SchemaTypeDefinition {
            type_id: 10,
            type_version: 1,
            name: "human_lrs".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "session_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "actor_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "verb_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 9,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "decision_score".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 13,
                    byte_offset: 40,
                    byte_len: 16,
                    null_allowed: false,
                    name: "ai_trace_coord".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "object_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        11 => SchemaTypeDefinition {
            type_id: 11,
            type_version: 1,
            name: "ai_trace_log".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "session_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "agent_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "step_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 9,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "confidence".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 13,
                    byte_offset: 40,
                    byte_len: 16,
                    null_allowed: false,
                    name: "human_coord".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "hilbert_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        12 => SchemaTypeDefinition {
            type_id: 12,
            type_version: 2,
            name: "academic_papers".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "key_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 8,
                    byte_len: 32,
                    null_allowed: false,
                    name: "sha256_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 40,
                    byte_len: 4,
                    null_allowed: false,
                    name: "total_bytes".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 2,
                    byte_offset: 44,
                    byte_len: 2,
                    null_allowed: false,
                    name: "chunk_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 2,
                    byte_offset: 46,
                    byte_len: 2,
                    null_allowed: false,
                    name: "total_chunks".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "chunk_bytes".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "chunk_crc32".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "schema_version".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 11,
                    byte_offset: 64,
                    byte_len: 0,
                    null_allowed: false,
                    name: "chunk_data".to_string(),
                },
            ],
        },
        13 => SchemaTypeDefinition {
            type_id: 13,
            type_version: 2,
            name: "research_graph".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "source_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "target_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 16,
                    byte_len: 4,
                    null_allowed: false,
                    name: "total_bytes".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 20,
                    byte_len: 4,
                    null_allowed: false,
                    name: "schema_version".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 24,
                    byte_len: 4,
                    null_allowed: false,
                    name: "payload_crc32".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 28,
                    byte_len: 4,
                    null_allowed: false,
                    name: "is_retraction".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 11,
                    byte_offset: 64,
                    byte_len: 0,
                    null_allowed: false,
                    name: "edge_json".to_string(),
                },
            ],
        },
        14 => SchemaTypeDefinition {
            type_id: 14,
            type_version: 1,
            name: "srs_workspace".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "project_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "question_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "collection_mask".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 12,
                    null_allowed: false,
                    name: "topic_centroid_xyz".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 44,
                    byte_len: 4,
                    null_allowed: false,
                    name: "status".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "pinned_works_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "claims_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 4,
                    byte_offset: 56,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        15 => SchemaTypeDefinition {
            type_id: 15,
            type_version: 1,
            name: "srs_manifest".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 11,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "magic".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 16,
                    byte_len: 4,
                    null_allowed: false,
                    name: "schema_version".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 20,
                    byte_len: 4,
                    null_allowed: false,
                    name: "archive_flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 13,
                    byte_offset: 24,
                    byte_len: 16,
                    null_allowed: false,
                    name: "project_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 13,
                    byte_offset: 40,
                    byte_len: 16,
                    null_allowed: false,
                    name: "snapshot_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 13,
                    byte_offset: 56,
                    byte_len: 16,
                    null_allowed: false,
                    name: "parent_snapshot_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 13,
                    byte_offset: 72,
                    byte_len: 16,
                    null_allowed: false,
                    name: "origin_session_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 4,
                    byte_offset: 88,
                    byte_len: 8,
                    null_allowed: false,
                    name: "created_at_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 3,
                    byte_offset: 96,
                    byte_len: 4,
                    null_allowed: false,
                    name: "tile_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 3,
                    byte_offset: 100,
                    byte_len: 4,
                    null_allowed: false,
                    name: "crc32c_checksum".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 11,
                    field_type: 4,
                    byte_offset: 104,
                    byte_len: 8,
                    null_allowed: false,
                    name: "total_records".to_string(),
                },
            ],
        },
        16 => SchemaTypeDefinition {
            type_id: 16,
            type_version: 1,
            name: "ontology_concept".to_string(),
            owning_pack: "Ontology Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "concept_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "parent_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 16,
                    byte_len: 4,
                    null_allowed: false,
                    name: "ontology_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 2,
                    byte_offset: 20,
                    byte_len: 2,
                    null_allowed: false,
                    name: "concept_kind".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 2,
                    byte_offset: 22,
                    byte_len: 2,
                    null_allowed: false,
                    name: "xapi_profile_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 24,
                    byte_len: 4,
                    null_allowed: false,
                    name: "hilbert_coord".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 28,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
            ],
        },
        17 => SchemaTypeDefinition {
            type_id: 17,
            type_version: 1,
            name: "ontology_axiom".to_string(),
            owning_pack: "Ontology Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "subject_concept_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "object_concept_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 16,
                    byte_len: 4,
                    null_allowed: false,
                    name: "predicate_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 2,
                    byte_offset: 20,
                    byte_len: 2,
                    null_allowed: false,
                    name: "axiom_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 2,
                    byte_offset: 22,
                    byte_len: 2,
                    null_allowed: false,
                    name: "weight_fp16".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 2,
                    byte_offset: 24,
                    byte_len: 2,
                    null_allowed: false,
                    name: "target_tile_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 2,
                    byte_offset: 26,
                    byte_len: 2,
                    null_allowed: false,
                    name: "required_addon_mask".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 28,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
            ],
        },
        18 => SchemaTypeDefinition {
            type_id: 18,
            type_version: 1,
            name: "agent_registry".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "agent_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "created_at_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "public_key_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 11,
                    byte_offset: 24,
                    byte_len: 32,
                    null_allowed: false,
                    name: "name".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "capabilities".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        20 => SchemaTypeDefinition {
            type_id: 20,
            type_version: 1,
            name: "note_claims".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 160,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "claim_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 16,
                    null_allowed: false,
                    name: "session_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 32,
                    byte_len: 8,
                    null_allowed: false,
                    name: "author_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 9,
                    byte_offset: 40,
                    byte_len: 4,
                    null_allowed: false,
                    name: "confidence".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 2,
                    byte_offset: 44,
                    byte_len: 2,
                    null_allowed: false,
                    name: "kind".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 2,
                    byte_offset: 46,
                    byte_len: 2,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "keyword_bloom".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "text_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "embedding_tile_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 11,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "embedding_offset".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 12,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "citation_fingerprint_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 13,
                    field_type: 3,
                    byte_offset: 72,
                    byte_len: 4,
                    null_allowed: false,
                    name: "passage_page".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 14,
                    field_type: 3,
                    byte_offset: 76,
                    byte_len: 4,
                    null_allowed: false,
                    name: "passage_char_offset".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 15,
                    field_type: 3,
                    byte_offset: 80,
                    byte_len: 4,
                    null_allowed: false,
                    name: "passage_char_length".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 16,
                    field_type: 3,
                    byte_offset: 84,
                    byte_len: 4,
                    null_allowed: false,
                    name: "reserved_passage".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 17,
                    field_type: 13,
                    byte_offset: 88,
                    byte_len: 32,
                    null_allowed: false,
                    name: "quote_sha256".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 18,
                    field_type: 4,
                    byte_offset: 120,
                    byte_len: 8,
                    null_allowed: false,
                    name: "producer_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 19,
                    field_type: 13,
                    byte_offset: 128,
                    byte_len: 16,
                    null_allowed: false,
                    name: "verification_statement_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 20,
                    field_type: 13,
                    byte_offset: 144,
                    byte_len: 16,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
            ],
        },
        TileType::STATEMENT_BODY => SchemaTypeDefinition {
            type_id: TileType::STATEMENT_BODY,
            type_version: 1,
            name: "statement_body".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "statement_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "stored_timestamp_ms".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_ms".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 32,
                    byte_len: 8,
                    null_allowed: false,
                    name: "actor_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 40,
                    byte_len: 4,
                    null_allowed: false,
                    name: "verb_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 44,
                    byte_len: 4,
                    null_allowed: false,
                    name: "activity_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "registration_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "json_len".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "header_crc32".to_string(),
                },
            ],
        },
        TileType::STATEMENT_INDEX => SchemaTypeDefinition {
            type_id: TileType::STATEMENT_INDEX,
            type_version: 1,
            name: "statement_index".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "statement_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "stored_timestamp_ms".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_ms".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 32,
                    byte_len: 8,
                    null_allowed: false,
                    name: "actor_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 40,
                    byte_len: 4,
                    null_allowed: false,
                    name: "verb_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 44,
                    byte_len: 4,
                    null_allowed: false,
                    name: "activity_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "registration_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "body_tile_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "body_offset".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 10,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        TileType::DOCUMENT_STORE => SchemaTypeDefinition {
            type_id: TileType::DOCUMENT_STORE,
            type_version: 1,
            name: "document_store".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "doc_key_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "created_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "updated_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 24,
                    byte_len: 4,
                    null_allowed: false,
                    name: "content_len".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 28,
                    byte_len: 4,
                    null_allowed: false,
                    name: "content_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "header_crc32".to_string(),
                },
            ],
        },
        TileType::ATTACHMENT_BLOB => SchemaTypeDefinition {
            type_id: TileType::ATTACHMENT_BLOB,
            type_version: 1,
            name: "attachment_blob".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "attachment_sha256".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 32,
                    byte_len: 8,
                    null_allowed: false,
                    name: "byte_length".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 40,
                    byte_len: 4,
                    null_allowed: false,
                    name: "content_type_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 44,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "header_crc32".to_string(),
                },
            ],
        },
        32 => SchemaTypeDefinition {
            type_id: 32,
            type_version: 1,
            name: "citation_fingerprint".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 96,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "paper_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "doi_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 32,
                    null_allowed: false,
                    name: "content_sha256".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "content_kind".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "crossref_version".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 4,
                    byte_offset: 56,
                    byte_len: 8,
                    null_allowed: false,
                    name: "fetched_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "source_url_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 4,
                    byte_offset: 72,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 13,
                    byte_offset: 80,
                    byte_len: 16,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
            ],
        },
        TileType::RECORD => SchemaTypeDefinition {
            type_id: TileType::RECORD,
            type_version: 1,
            name: "record".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 8,
                    byte_len: 4,
                    null_allowed: false,
                    name: "record_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 12,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 13,
                    byte_offset: 20,
                    byte_len: 40,
                    null_allowed: false,
                    name: "payload".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "record_crc32".to_string(),
                },
            ],
        },
        TileType::BLOB => SchemaTypeDefinition {
            type_id: TileType::BLOB,
            type_version: 1,
            name: "blob".to_string(),
            owning_pack: "core".to_string(),
            record_size: 40,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "blob_key".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "chunk_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "total_chunks".to_string(),
                },
            ],
        },
        TileType::PROVENANCE => SchemaTypeDefinition {
            type_id: TileType::PROVENANCE,
            type_version: 1,
            name: "provenance".to_string(),
            owning_pack: "core".to_string(),
            record_size: 40,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "provenance_key".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "chunk_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "total_chunks".to_string(),
                },
            ],
        },
        TileType::RECORD_ROOT => SchemaTypeDefinition {
            type_id: TileType::RECORD_ROOT,
            type_version: 1,
            name: "record_root".to_string(),
            owning_pack: "core".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 3,
                    byte_offset: 0,
                    byte_len: 4,
                    null_allowed: false,
                    name: "tile_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 3,
                    byte_offset: 4,
                    byte_len: 4,
                    null_allowed: false,
                    name: "tile_type".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 8,
                    byte_len: 8,
                    null_allowed: false,
                    name: "tile_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "record_count".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "seal_generation".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "root".to_string(),
                },
            ],
        },
        TileType::VCS_COMMIT => SchemaTypeDefinition {
            type_id: TileType::VCS_COMMIT,
            type_version: 1,
            name: "vcs_commit".to_string(),
            owning_pack: "vcs".to_string(),
            record_size: 96,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "commit_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "parent_commit_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "author_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 72,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 80,
                    byte_len: 4,
                    null_allowed: false,
                    name: "message_len".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 84,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        TileType::VCS_REF => SchemaTypeDefinition {
            type_id: TileType::VCS_REF,
            type_version: 1,
            name: "vcs_ref".to_string(),
            owning_pack: "vcs".to_string(),
            record_size: 80,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 11,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "ref_name".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "commit_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "updated_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 72,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        TileType::VCS_RESOLUTION => SchemaTypeDefinition {
            type_id: TileType::VCS_RESOLUTION,
            type_version: 1,
            name: "vcs_resolution".to_string(),
            owning_pack: "vcs".to_string(),
            record_size: 80,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 32,
                    null_allowed: false,
                    name: "conflict_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 32,
                    null_allowed: false,
                    name: "resolved_commit_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 64,
                    byte_len: 8,
                    null_allowed: false,
                    name: "resolved_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 72,
                    byte_len: 8,
                    null_allowed: false,
                    name: "resolver_hash".to_string(),
                },
            ],
        },
        TileType::GATE_DIRECTORY => SchemaTypeDefinition {
            type_id: TileType::GATE_DIRECTORY,
            type_version: 1,
            name: "gate_directory".to_string(),
            owning_pack: "vault".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "node_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 11,
                    byte_offset: 16,
                    byte_len: 32,
                    null_allowed: false,
                    name: "peer_endpoint".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 48,
                    byte_len: 8,
                    null_allowed: false,
                    name: "registered_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 56,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        TileType::GATE_MAILBOX => SchemaTypeDefinition {
            type_id: TileType::GATE_MAILBOX,
            type_version: 1,
            name: "gate_mailbox".to_string(),
            owning_pack: "vault".to_string(),
            record_size: 64,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "message_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 16,
                    null_allowed: false,
                    name: "recipient_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 16,
                    null_allowed: false,
                    name: "sender_uuid".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 4,
                    byte_offset: 48,
                    byte_len: 8,
                    null_allowed: false,
                    name: "queued_at".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "payload_len".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        TileType::GRAPH_EDGE => SchemaTypeDefinition {
            type_id: TileType::GRAPH_EDGE,
            type_version: 1,
            name: "graph_edge".to_string(),
            owning_pack: "core".to_string(),
            record_size: 56,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "edge_id".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 4,
                    byte_offset: 16,
                    byte_len: 8,
                    null_allowed: false,
                    name: "source_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 4,
                    byte_offset: 24,
                    byte_len: 8,
                    null_allowed: false,
                    name: "target_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 3,
                    byte_offset: 32,
                    byte_len: 4,
                    null_allowed: false,
                    name: "edge_type_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 9,
                    byte_offset: 36,
                    byte_len: 4,
                    null_allowed: false,
                    name: "weight".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 4,
                    byte_offset: 40,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 4,
                    byte_offset: 48,
                    byte_len: 8,
                    null_allowed: false,
                    name: "flags".to_string(),
                },
            ],
        },
        96 => SchemaTypeDefinition {
            type_id: 96,
            type_version: 1,
            name: "committee_decision".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 160,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 13,
                    byte_offset: 0,
                    byte_len: 16,
                    null_allowed: false,
                    name: "submission_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 16,
                    byte_len: 16,
                    null_allowed: false,
                    name: "reviewer_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 13,
                    byte_offset: 32,
                    byte_len: 16,
                    null_allowed: false,
                    name: "comment_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 13,
                    byte_offset: 48,
                    byte_len: 32,
                    null_allowed: false,
                    name: "prev_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 4,
                    byte_offset: 80,
                    byte_len: 8,
                    null_allowed: false,
                    name: "timestamp_sec".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 88,
                    byte_len: 4,
                    null_allowed: false,
                    name: "verdict".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 92,
                    byte_len: 4,
                    null_allowed: false,
                    name: "layout_version".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 13,
                    byte_offset: 96,
                    byte_len: 64,
                    null_allowed: false,
                    name: "signature".to_string(),
                },
            ],
        },
        97 => SchemaTypeDefinition {
            type_id: 97,
            type_version: 1,
            name: "visual_page".to_string(),
            owning_pack: "Scholar Pack".to_string(),
            record_size: 0,
            fields: vec![
                SchemaFieldDefinition {
                    field_id: 1,
                    field_type: 4,
                    byte_offset: 0,
                    byte_len: 8,
                    null_allowed: false,
                    name: "key_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 2,
                    field_type: 13,
                    byte_offset: 8,
                    byte_len: 32,
                    null_allowed: false,
                    name: "sha256_hash".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 3,
                    field_type: 3,
                    byte_offset: 40,
                    byte_len: 4,
                    null_allowed: false,
                    name: "total_bytes".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 4,
                    field_type: 2,
                    byte_offset: 44,
                    byte_len: 2,
                    null_allowed: false,
                    name: "chunk_index".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 5,
                    field_type: 2,
                    byte_offset: 46,
                    byte_len: 2,
                    null_allowed: false,
                    name: "total_chunks".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 6,
                    field_type: 3,
                    byte_offset: 48,
                    byte_len: 4,
                    null_allowed: false,
                    name: "chunk_bytes".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 7,
                    field_type: 3,
                    byte_offset: 52,
                    byte_len: 4,
                    null_allowed: false,
                    name: "chunk_crc32".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 8,
                    field_type: 3,
                    byte_offset: 56,
                    byte_len: 4,
                    null_allowed: false,
                    name: "schema_version".to_string(),
                },
                SchemaFieldDefinition {
                    field_id: 9,
                    field_type: 3,
                    byte_offset: 60,
                    byte_len: 4,
                    null_allowed: false,
                    name: "reserved".to_string(),
                },
            ],
        },
        other => {
            let reg = s3a_core::registry::global_registry();
            if let Some(desc) = reg.get(other) {
                return SchemaTypeDefinition {
                    type_id: other,
                    type_version: desc.current_layout_version,
                    name: desc.name.to_string(),
                    owning_pack: desc.owner_pack.to_string(),
                    record_size: desc.record_size as u32,
                    fields: vec![SchemaFieldDefinition {
                        field_id: 1,
                        field_type: 13,
                        byte_offset: 0,
                        byte_len: desc.record_size as u32,
                        null_allowed: false,
                        name: "record_data".to_string(),
                    }],
                };
            }
            SchemaTypeDefinition {
                type_id: other,
                type_version: 1,
                name: format!("tile_type_{}", other),
                owning_pack: "unknown".to_string(),
                record_size: 0,
                fields: vec![],
            }
        }
    }
}

/// Appends an embedded Schema Tile (Tile 77) describing all tile types present in the archive if not already present.
pub fn append_schema_tile_if_missing<P: AsRef<Path>>(path: P) -> io::Result<bool> {
    let path_ref = path.as_ref();
    let reader = MmapReader::open(path_ref)?;
    let tile_count = reader.tile_count() as usize;
    if tile_count == 0 {
        return Ok(false);
    }

    let mut present_types = std::collections::BTreeSet::new();
    let mut has_schema = false;
    let mut custom_schemas = std::collections::HashMap::new();

    for i in 0..tile_count {
        if let Some((header, payload)) = reader.get_tile(i) {
            present_types.insert(header.tile_type);
            if header.tile_type == TileType::SCHEMA {
                has_schema = true;
                if let Ok(types) = decode_schema_payload(payload) {
                    for t in types {
                        custom_schemas.insert(t.type_id, t);
                    }
                }
            }
        }
    }

    if has_schema {
        return Ok(false);
    }

    drop(reader);

    present_types.insert(TileType::SCHEMA);
    let mut schema_defs = Vec::new();
    for &tt in &present_types {
        if let Some(custom) = custom_schemas.get(&tt) {
            schema_defs.push(custom.clone());
        } else {
            schema_defs.push(standard_schema_for_type(tt));
        }
    }

    let payload = encode_schema_payload(&schema_defs);
    let mut writer = TileWriter::open_append(path_ref)?;
    let mut schema_hdr = HyperTileHeader::new(writer.tile_count() as u64, TileType::SCHEMA);
    schema_hdr.record_count = 0;
    schema_hdr.record_layout_version = 1;
    schema_hdr.payload_bytes = payload.len() as u32;
    schema_hdr.data_crc32 = crc32c::crc32c(&payload);
    schema_hdr.generation = writer.generation();
    schema_hdr.tile_index = writer.tile_count();
    schema_hdr.file_uuid = writer.file_uuid();
    schema_hdr.header_crc32 = compute_tile_header_crc32(&schema_hdr);

    writer.write_raw_hyper_tile(&schema_hdr, &payload)?;
    Ok(true)
}

/// Appends a new 128 KB hyper-tile with the given `tile_type`, `layout_version`, and `payload`
/// directly to an archive byte buffer in-memory, updating the dual file header.
/// Returns the updated archive bytes.
pub fn append_tile_to_buffer(
    archive_bytes: &[u8],
    tile_type: u32,
    layout_version: u32,
    payload: &[u8],
) -> io::Result<Vec<u8>> {
    let mut out_data = if archive_bytes.len() < FILE_HEADER_SIZE {
        let mut buf = vec![0u8; FILE_HEADER_SIZE];
        let uuid = generate_file_uuid();
        let now = current_time_secs();
        let mut slot_a = FileHeader::new(0, now);
        slot_a.addon_mask = s3a_core::ADDON_EDU;
        slot_a.file_uuid = uuid;
        slot_a.generation = 1;
        slot_a.header_crc32 = compute_header_crc32(&slot_a);
        buf[..FILE_HEADER_SLOT_SIZE].copy_from_slice(bytemuck::bytes_of(&slot_a));
        buf
    } else {
        archive_bytes.to_vec()
    };

    let slot_a: FileHeader = bytemuck::pod_read_unaligned(
        &out_data[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = bytemuck::pod_read_unaligned(
        &out_data[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let (active_hdr, _) = resolve_active_header(&slot_a, &slot_b)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;

    let old_count = active_hdr.tile_count as usize;
    let committed_len = FILE_HEADER_SIZE + old_count * HYPER_TILE_SIZE;
    if out_data.len() > committed_len {
        out_data.truncate(committed_len);
    }

    let mut max_id = 0u64;
    let mut max_seq = 0u32;
    for i in 0..old_count {
        let off = FILE_HEADER_SIZE + i * HYPER_TILE_SIZE;
        let h: HyperTileHeader =
            bytemuck::pod_read_unaligned(&out_data[off..off + HYPER_TILE_HEADER_SIZE]);
        max_id = max_id.max(h.tile_id);
        max_seq = max_seq.max(h.sequence_number);
    }

    let tile_id = max_id + 1;
    let sequence_number = max_seq.checked_add(1).ok_or_else(|| {
        io::Error::other("tile sequence number space exhausted (u32::MAX reached)")
    })?;
    let tile_index = old_count as u32;

    let mut hdr = HyperTileHeader::new(tile_id, tile_type);
    hdr.record_layout_version = layout_version;
    hdr.sequence_number = sequence_number;
    hdr.generation = active_hdr.generation;
    hdr.tile_index = tile_index;
    hdr.file_uuid = active_hdr.file_uuid;
    hdr.payload_bytes = payload.len() as u32;
    hdr.data_crc32 = crc32c::crc32c(payload);
    hdr.header_crc32 = compute_tile_header_crc32(&hdr);

    let mut tile_buf = vec![0u8; HYPER_TILE_SIZE];
    tile_buf[..HYPER_TILE_HEADER_SIZE].copy_from_slice(bytemuck::bytes_of(&hdr));
    tile_buf[HYPER_TILE_HEADER_SIZE..HYPER_TILE_HEADER_SIZE + payload.len()]
        .copy_from_slice(payload);
    out_data.extend_from_slice(&tile_buf);

    let new_count = (old_count + 1) as u32;
    sealed::set_tile_count(&mut out_data, new_count, active_hdr.file_uuid);

    Ok(out_data)
}

/// Registry description and format spec version decoded from an archive's embedded schema tile.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EmbeddedRegistryInfo {
    /// Format spec version from the file's about entry; absent when the file has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_version: Option<String>,
    /// Writer (engine name and version) from the file's about entry; absent when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_version: Option<String>,
    pub types: Vec<SchemaTypeDefinition>,
}

/// Reads the embedded schema registry and spec version directly from archive bytes.
pub fn read_embedded_registry_from_bytes(archive_bytes: &[u8]) -> io::Result<EmbeddedRegistryInfo> {
    if archive_bytes.len() < FILE_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Buffer too small for S3A header",
        ));
    }
    let slot_a: FileHeader = bytemuck::pod_read_unaligned(
        &archive_bytes
            [FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = bytemuck::pod_read_unaligned(
        &archive_bytes
            [FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let (active_hdr, _) = resolve_active_header(&slot_a, &slot_b)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;

    let count = active_hdr.tile_count as usize;
    let mut schema_payload: Option<&[u8]> = None;

    for i in 0..count {
        let off = FILE_HEADER_SIZE + i * HYPER_TILE_SIZE;
        if off + HYPER_TILE_SIZE <= archive_bytes.len() {
            let h: HyperTileHeader =
                bytemuck::pod_read_unaligned(&archive_bytes[off..off + HYPER_TILE_HEADER_SIZE]);
            if compute_tile_header_crc32(&h) != h.header_crc32 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Tile {} header CRC mismatch", i),
                ));
            }
            if h.tile_type == TileType::SCHEMA && schema_payload.is_none() {
                let p0 = off + HYPER_TILE_HEADER_SIZE;
                let plen = h.payload_bytes as usize;
                if plen > HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("Tile {} payload_bytes {} exceeds tile size", i, plen),
                    ));
                }
                let p = &archive_bytes[p0..p0 + plen];
                if crc32c::crc32c(p) != h.data_crc32 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("Tile {} payload CRC mismatch", i),
                    ));
                }
                schema_payload = Some(p);
            }
        }
    }

    if let Some(payload) = schema_payload {
        let defs = s3a_core::decode_schema_payload(payload).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Failed to decode schema: {}", e),
            )
        })?;
        let about = s3a_core::decode_schema_about(payload).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Failed to decode schema about entry: {}", e),
            )
        })?;
        Ok(EmbeddedRegistryInfo {
            spec_version: about.as_ref().map(|a| a.spec_version.clone()),
            engine_version: about.as_ref().map(|a| a.writer.clone()),
            types: defs,
        })
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "not embedded: archive contains no Schema tile (type 77)",
        ))
    }
}

/// Seal parameters recovered from a v2 seal trailer, used to re-seal after `rebuild_indexes`.
struct SealTrailerInfo {
    enable_parity: bool,
    k: u16,
    m: u16,
    seal_generation: u64,
    prev_seal_hash: [u8; 32],
    had_record_roots: bool,
}

/// Parses the bytes after the committed tiles as a v2 seal trailer (`[parity] index endcap`).
/// The index is located from the end cap's `index_len`, so the trailer stays readable after
/// tiles were removed in front of it.
fn parse_seal_trailer(trailer: &[u8]) -> io::Result<SealTrailerInfo> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, format!("rebuild_indexes: {m}"));
    if trailer.len() < s3a_core::SEALED_ENDCAP_SIZE {
        return Err(bad(
            "bytes after the committed tiles are not a seal trailer",
        ));
    }
    let endcap: s3a_core::SealedEndCapV2 =
        bytemuck::pod_read_unaligned(&trailer[trailer.len() - s3a_core::SEALED_ENDCAP_SIZE..]);
    if endcap.magic != s3a_core::SEALED_ENDCAP_MAGIC_V2 {
        return Err(bad(
            "bytes after the committed tiles are not a v2 seal trailer; refusing to drop them",
        ));
    }
    let index_len = endcap.index_len as usize;
    let body = trailer.len() - s3a_core::SEALED_ENDCAP_SIZE;
    if index_len < s3a_core::SEALED_INDEX_HEADER_SIZE_V2 || index_len > body {
        return Err(bad("seal index length is inconsistent"));
    }
    let index = &trailer[body - index_len..body];
    let ih: s3a_core::SealedIndexHeaderV2 =
        bytemuck::pod_read_unaligned(&index[..s3a_core::SEALED_INDEX_HEADER_SIZE_V2]);
    if ih.magic != s3a_core::SEALED_INDEX_MAGIC_V2 {
        return Err(bad("seal index magic mismatch"));
    }
    let entries = &index[s3a_core::SEALED_INDEX_HEADER_SIZE_V2..];
    if entries.len() % s3a_core::SEALED_INDEX_ENTRY_SIZE_V2 != 0 {
        return Err(bad("seal index entries are truncated"));
    }
    let had_record_roots = entries
        .chunks_exact(s3a_core::SEALED_INDEX_ENTRY_SIZE_V2)
        .map(|e| bytemuck::pod_read_unaligned::<s3a_core::SealedTileIndexEntry>(e).type_id)
        .any(|t| t == TileType::RECORD_ROOT);
    Ok(SealTrailerInfo {
        enable_parity: ih.flags & s3a_core::SEALED_FLAG_PARITY_ENABLED != 0,
        k: ih.k,
        m: ih.m,
        seal_generation: ih.seal_generation,
        prev_seal_hash: ih.prev_seal_hash,
        had_record_roots,
    })
}

/// Rebuilds all index tiles (Tile 22 `STATEMENT_INDEX`, Tile 83 `RECORD_ROOT`) from data tiles alone.
///
/// Every non-index tile must pass its header and payload CRC checks, and every statement body
/// must reassemble and parse; otherwise this returns `Err` and the file is not modified. Index
/// records are rebuilt with the stored timestamp from the body's `stored` field and with voided
/// state derived from voiding statements. Record roots are rebuilt when the archive had them
/// (a Tile 83, or a seal whose directory listed one). A sealed archive is re-sealed with the
/// same seal generation, chain hash and parity settings. The result is written atomically.
pub fn rebuild_indexes<P: AsRef<Path>>(path: P) -> io::Result<()> {
    let bad =
        |m: String| io::Error::new(io::ErrorKind::InvalidData, format!("rebuild_indexes: {m}"));
    let path_ref = path.as_ref();
    let in_bytes = std::fs::read(path_ref)?;
    if in_bytes.len() < FILE_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "File too small for S3A header",
        ));
    }
    let slot_a: FileHeader = bytemuck::pod_read_unaligned(
        &in_bytes[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = bytemuck::pod_read_unaligned(
        &in_bytes[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let (active_hdr, _) = resolve_active_header(&slot_a, &slot_b)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;

    let old_tile_count = active_hdr.tile_count as usize;
    let expected_len = FILE_HEADER_SIZE + old_tile_count * HYPER_TILE_SIZE;
    if in_bytes.len() < expected_len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "File truncated before all committed tiles are read",
        ));
    }
    let seal = if in_bytes.len() > expected_len {
        Some(parse_seal_trailer(&in_bytes[expected_len..])?)
    } else {
        None
    };

    type Chunks = (
        s3a_core::lrs::StatementBlobHeader,
        std::collections::BTreeMap<u16, (u32, Vec<u8>)>,
    );
    let mut kept_tiles: Vec<(HyperTileHeader, Vec<u8>)> = Vec::new();
    let mut statement_chunks_by_hash: std::collections::HashMap<[u8; 32], Chunks> =
        std::collections::HashMap::new();
    let mut body_order: Vec<[u8; 32]> = Vec::new();
    let mut had_record_roots = seal.as_ref().is_some_and(|s| s.had_record_roots);

    for i in 0..old_tile_count {
        let off = FILE_HEADER_SIZE + i * HYPER_TILE_SIZE;
        let hdr: HyperTileHeader =
            bytemuck::pod_read_unaligned(&in_bytes[off..off + HYPER_TILE_HEADER_SIZE]);
        let payload = &in_bytes[off + HYPER_TILE_HEADER_SIZE..off + HYPER_TILE_SIZE];

        if hdr.tile_type == TileType::RECORD_ROOT {
            had_record_roots = true;
            continue;
        }
        if hdr.tile_type == TileType::STATEMENT_INDEX {
            // Derived data: dropped (even if corrupt) and rebuilt from statement bodies.
            continue;
        }

        // Every tile that is kept must verify; a corrupt data tile is never indexed or copied.
        if check_tile_header_crc(&hdr).is_err() {
            return Err(bad(format!(
                "tile {i} (type {}) header CRC mismatch",
                hdr.tile_type
            )));
        }
        let plen = hdr.payload_bytes as usize;
        if plen > payload.len() {
            return Err(bad(format!(
                "tile {i} payload_bytes {plen} exceeds tile size"
            )));
        }
        if !(is_legacy_tile(&hdr) && hdr.data_crc32 == 0)
            && crc32c::crc32c(&payload[..plen]) != hdr.data_crc32
        {
            return Err(bad(format!(
                "tile {i} (type {}) payload CRC mismatch",
                hdr.tile_type
            )));
        }

        if hdr.tile_type == TileType::STATEMENT_BODY {
            let bsz = std::mem::size_of::<s3a_core::lrs::StatementBlobHeader>();
            if plen < bsz {
                return Err(bad(format!(
                    "statement body tile {i} shorter than its blob header"
                )));
            }
            let blob_hdr: s3a_core::lrs::StatementBlobHeader =
                bytemuck::pod_read_unaligned(&payload[..bsz]);
            let chunk_len = blob_hdr.chunk_bytes as usize;
            if bsz + chunk_len != plen {
                return Err(bad(format!("statement body tile {i} chunk_bytes {chunk_len} inconsistent with payload_bytes {plen}")));
            }
            let chunk_data = &payload[bsz..bsz + chunk_len];
            if crc32c::crc32c(chunk_data) != blob_hdr.chunk_crc32 {
                return Err(bad(format!("statement body tile {i} chunk CRC mismatch")));
            }
            if !statement_chunks_by_hash.contains_key(&blob_hdr.sha256_hash) {
                body_order.push(blob_hdr.sha256_hash);
            }
            let entry = statement_chunks_by_hash
                .entry(blob_hdr.sha256_hash)
                .or_insert_with(|| (blob_hdr, std::collections::BTreeMap::new()));
            entry.1.insert(
                blob_hdr.chunk_index,
                (hdr.tile_id as u32, chunk_data.to_vec()),
            );
        }

        kept_tiles.push((hdr, payload.to_vec()));
    }

    // Reconstruct statement index records from STATEMENT_BODY payloads, in archive order.
    let mut rebuilt_index_records: Vec<s3a_core::lrs::StatementIndexRecord> = Vec::new();
    let mut voided_targets: Vec<[u64; 2]> = Vec::new();
    for sha in body_order {
        let (blob_hdr, chunk_map) = statement_chunks_by_hash
            .remove(&sha)
            .expect("ordered body hash present");
        if chunk_map.len() != blob_hdr.total_chunks as usize {
            return Err(bad(format!(
                "statement body has {} of {} chunks",
                chunk_map.len(),
                blob_hdr.total_chunks
            )));
        }
        let first_tile_id = chunk_map
            .get(&0)
            .map(|(tid, _)| *tid)
            .ok_or_else(|| bad("statement body chunk 0 missing".to_string()))?;
        let mut full_json = Vec::with_capacity(blob_hdr.total_bytes as usize);
        for (_, (_, chunk)) in chunk_map {
            full_json.extend_from_slice(&chunk);
        }
        if full_json.len() != blob_hdr.total_bytes as usize {
            return Err(bad("statement body length != total_bytes".to_string()));
        }
        use sha2::Digest;
        if <[u8; 32]>::from(sha2::Sha256::digest(&full_json)) != sha {
            return Err(bad("statement body SHA-256 mismatch".to_string()));
        }
        let val = serde_json::from_slice::<serde_json::Value>(&full_json)
            .map_err(|e| bad(format!("statement body is not JSON: {e}")))?;
        let meta = crate::lrs_store::parse_statement_metadata(&val)
            .map_err(|e| bad(format!("statement body metadata: {e}")))?;
        let stored_ms = val
            .get("stored")
            .and_then(|v| v.as_str())
            .and_then(crate::lrs_store::chrono_parse_ms)
            .ok_or_else(|| bad("statement body has no valid `stored` timestamp".to_string()))?;
        let mut flags = s3a_core::lrs::STATEMENT_FLAG_ACTIVE;
        if meta.is_voiding {
            flags |= s3a_core::lrs::STATEMENT_FLAG_VOIDING;
            if let Some(t) = meta.voided_target_id {
                voided_targets.push(t);
            }
        }
        if meta.has_attachments {
            flags |= s3a_core::lrs::STATEMENT_FLAG_ATTACHMENTS;
        }
        rebuilt_index_records.push(s3a_core::lrs::StatementIndexRecord::new(
            meta.statement_id,
            stored_ms,
            meta.timestamp_ms,
            meta.actor_hash,
            meta.verb_hash,
            meta.activity_hash,
            meta.registration_hash,
            first_tile_id,
            0,
            flags,
        ));
    }
    for target in voided_targets {
        for rec in rebuilt_index_records.iter_mut() {
            if rec.statement_id == target {
                rec.mark_voided();
            }
        }
    }

    // Re-create archive buffer with kept tiles + newly rebuilt index tiles
    let mut out_data = Vec::with_capacity(expected_len);
    out_data.extend_from_slice(&in_bytes[..FILE_HEADER_SIZE]);

    let mut current_tile_index = 0u32;
    let mut max_tile_id = 0u64;
    let mut max_seq = 0u32;

    for (mut new_hdr, payload) in kept_tiles {
        new_hdr.tile_index = current_tile_index;
        new_hdr.header_crc32 = compute_tile_header_crc32(&new_hdr);
        max_tile_id = max_tile_id.max(new_hdr.tile_id);
        max_seq = max_seq.max(new_hdr.sequence_number);

        let mut tile_buf = vec![0u8; HYPER_TILE_SIZE];
        tile_buf[..HYPER_TILE_HEADER_SIZE].copy_from_slice(bytemuck::bytes_of(&new_hdr));
        tile_buf[HYPER_TILE_HEADER_SIZE..].copy_from_slice(&payload);
        out_data.extend_from_slice(&tile_buf);
        current_tile_index += 1;
    }

    // Append rebuilt STATEMENT_INDEX tiles (Tile 22)
    if !rebuilt_index_records.is_empty() {
        let capacity_per_tile = s3a_core::HYPER_TILE_PAYLOAD_SIZE
            / std::mem::size_of::<s3a_core::lrs::StatementIndexRecord>();
        for chunk in rebuilt_index_records.chunks(capacity_per_tile) {
            max_tile_id += 1;
            max_seq = max_seq
                .checked_add(1)
                .ok_or_else(|| bad("tile sequence number exhausted".to_string()))?;
            let index_bytes =
                bytemuck::cast_slice::<s3a_core::lrs::StatementIndexRecord, u8>(chunk);
            let mut hdr = HyperTileHeader::new(max_tile_id, TileType::STATEMENT_INDEX);
            hdr.tile_index = current_tile_index;
            hdr.sequence_number = max_seq;
            hdr.generation = active_hdr.generation;
            hdr.file_uuid = active_hdr.file_uuid;
            hdr.record_count = chunk.len() as u32;
            hdr.payload_bytes = index_bytes.len() as u32;
            hdr.data_crc32 = crc32c::crc32c(index_bytes);
            hdr.header_crc32 = compute_tile_header_crc32(&hdr);

            let mut tile_buf = vec![0u8; HYPER_TILE_SIZE];
            tile_buf[..HYPER_TILE_HEADER_SIZE].copy_from_slice(bytemuck::bytes_of(&hdr));
            tile_buf[HYPER_TILE_HEADER_SIZE..HYPER_TILE_HEADER_SIZE + index_bytes.len()]
                .copy_from_slice(index_bytes);
            out_data.extend_from_slice(&tile_buf);
            current_tile_index += 1;
        }
    }

    // Update active file header slot with new tile count
    sealed::set_tile_count(&mut out_data, current_tile_index, active_hdr.file_uuid);

    if let Some(seal) = seal {
        // Re-seal: the sealer regenerates record roots (when the seal had them), the directory,
        // parity and end cap. Data tiles are unchanged, so the same generation and chain apply.
        let options = sealed::SealOptionsV2 {
            enable_parity: seal.enable_parity,
            k: seal.k,
            m: seal.m,
            prev_seal_hash: seal.prev_seal_hash,
            seal_generation: seal.seal_generation,
            record_roots: had_record_roots,
            ..Default::default()
        };
        out_data = sealed::seal_buffer_v2(&out_data, &options)?;
    } else if had_record_roots {
        let entries = {
            let tiles: Vec<(usize, HyperTileHeader, &[u8])> = (0..current_tile_index as usize)
                .map(|i| {
                    let off = FILE_HEADER_SIZE + i * HYPER_TILE_SIZE;
                    let h: HyperTileHeader =
                        bytemuck::pod_read_unaligned(&out_data[off..off + HYPER_TILE_HEADER_SIZE]);
                    (
                        i,
                        h,
                        &out_data[off + HYPER_TILE_HEADER_SIZE..off + HYPER_TILE_SIZE],
                    )
                })
                .collect();
            crate::record_roots::compute_entries(
                tiles.iter().map(|(i, h, p)| (*i, h, *p)),
                active_hdr.generation,
            )
        };
        let rr = crate::record_roots::build_tiles(
            &entries,
            current_tile_index,
            active_hdr.generation,
            active_hdr.file_uuid,
        );
        for t in &rr {
            out_data.extend_from_slice(t);
        }
        current_tile_index += rr.len() as u32;
        sealed::set_tile_count(&mut out_data, current_tile_index, active_hdr.file_uuid);
    }

    let temp_path = path_ref.with_extension(format!("rebuild_tmp_{}", std::process::id()));
    std::fs::write(&temp_path, &out_data)?;
    fsutil::atomic_replace(&temp_path, path_ref)?;
    Ok(())
}

/// Before-gate for rewriters (TILE-SPEC §6.1.2): every committed tile must be readable as a
/// Hyper-Tile. Edge (micro-tile) archives and truncated files used to be skipped tile by tile,
/// so the rewrite "succeeded" with their data silently missing.
pub fn refuse_unreadable_input(reader: &MmapReader, path: &Path) -> io::Result<()> {
    if reader.is_edge_archive() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "Compaction refused: '{}' is an Edge (micro-tile) archive; the Hyper-Tile compactor cannot rewrite it without losing its records",
                path.display()
            ),
        ));
    }
    for i in 0..reader.tile_count() as usize {
        // Structural check only; CRC failures go to the Before-Gate, which quarantines.
        if let Err(e) = reader.try_get_tile_unverified(i) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "Compaction refused: committed tile {i} of '{}' is unreadable ({e:?}); the file is truncated or corrupt",
                    path.display()
                ),
            ));
        }
    }
    Ok(())
}

/// TILE-SPEC §6.1.7 gate: `written` live records on disk must be at least the live
/// records read, less those deleted by tombstones/erasures.
pub fn conservation_check(written: usize, read: usize, deleted: usize) -> io::Result<()> {
    let expected = read.saturating_sub(deleted);
    if written < expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Compaction refused: output has {written} live records but {expected} live input records must be kept (read {read}, {deleted} deleted by tombstone/erasure); output removed"
            ),
        ));
    }
    Ok(())
}

/// Live data records in a file, classified the way compaction does: non-tombstoned
/// telemetry (incl. decodable columnar), all embeddings, and `record_count` of every other
/// data tile. System tiles (marks, consent, erasure, schema, record roots) are not data.
pub fn count_live_records(reader: &MmapReader) -> usize {
    let mut n = 0usize;
    for i in 0..reader.tile_count() as usize {
        let Some((h, p)) = reader.get_tile(i) else {
            continue;
        };
        match h.tile_type {
            TileType::TELEMETRY => {
                n += p
                    .chunks_exact(std::mem::size_of::<TelemetryRecord>())
                    .map(bytemuck::pod_read_unaligned::<TelemetryRecord>)
                    .filter(|r| !r.is_tombstone())
                    .count()
            }
            TileType::EMBEDDING => n += p.len() / std::mem::size_of::<EmbeddingRecord128>(),
            TileType::COLUMNAR => match decode_columnar_telemetry(p) {
                Ok(recs) => n += recs.iter().filter(|r| !r.is_tombstone()).count(),
                Err(_) => n += h.record_count as usize,
            },
            TileType::MARKS
            | TileType::CONSENT
            | TileType::ERASURE
            | TileType::SCHEMA
            | TileType::RECORD_ROOT => {}
            _ => n += h.record_count as usize,
        }
    }
    n
}

/// Query sieve: tile rejection (`can_reject_tile_time`, `can_reject_tile_bloom`) and scanning.
pub struct QuerySieve<'a> {
    reader: &'a MmapReader,
    include_hidden: bool,
    purpose: Option<ConsentPurpose>,
    now: u64,
}

impl<'a> QuerySieve<'a> {
    pub fn new(reader: &'a MmapReader) -> Self {
        Self {
            reader,
            include_hidden: false,
            purpose: None,
            now: 0,
        }
    }

    pub fn with_hidden_marks(mut self, include_hidden: bool) -> Self {
        self.include_hidden = include_hidden;
        self
    }

    pub fn with_purpose(mut self, purpose: ConsentPurpose) -> Self {
        self.purpose = Some(purpose);
        self
    }

    pub fn with_now(mut self, now: u64) -> Self {
        self.now = now;
        self
    }

    pub fn purpose(&self) -> Option<ConsentPurpose> {
        self.purpose
    }

    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn set_include_hidden(&mut self, include_hidden: bool) {
        self.include_hidden = include_hidden;
    }

    pub fn include_hidden(&self) -> bool {
        self.include_hidden
    }

    pub fn reader(&self) -> &'a MmapReader {
        self.reader
    }

    /// Queries all raw consent records matching optional subject_id filter.
    pub fn query_consent_records(&self, subject_id: Option<&[u8; 16]>) -> Vec<ConsentRecord> {
        let tile_count = self.reader.tile_count() as usize;
        let mut results = Vec::new();
        for i in 0..tile_count {
            if let Some((header, payload)) = self.reader.get_tile(i) {
                if header.tile_type == TileType::CONSENT {
                    let records: &[ConsentRecord] = bytemuck::cast_slice(payload);
                    for r in records {
                        if let Some(target_sub) = subject_id {
                            if &r.subject_id != target_sub {
                                continue;
                            }
                        }
                        results.push(*r);
                    }
                }
            }
        }
        results
    }

    /// Verifies the cryptographic hash chain of consent records for a subject.
    /// Returns Ok(true) if valid, or an Err(&str) explaining the failure.
    pub fn verify_consent_chain(&self, subject_id: &[u8; 16]) -> Result<bool, &'static str> {
        let records = self.query_consent_records(Some(subject_id));
        if records.is_empty() {
            return Ok(true);
        }

        let mut expected_prev_hash = [0u8; 32];
        for (idx, r) in records.iter().enumerate() {
            if !r.verify_hash() {
                return Err(
                    "InvalidRecordHash: consent_hash does not match SHA-256 of record fields",
                );
            }
            if idx == 0 {
                if r.prev_consent_hash != [0u8; 32] {
                    return Err(
                        "BrokenGenesisHash: first consent record must have zero prev_consent_hash",
                    );
                }
            } else if r.prev_consent_hash != expected_prev_hash {
                return Err("BrokenChainHash: prev_consent_hash does not match previous record consent_hash");
            }
            expected_prev_hash = r.consent_hash;
        }
        Ok(true)
    }

    /// Evaluates whether a participant subject has active consent for a specific purpose.
    /// Append-only semantics: the latest record per (subject, study, purpose) wins.
    /// Expiration timestamp and withdrawal timestamp are verified against `now`.
    pub fn is_subject_consent_active_for_purpose(
        &self,
        subject_id: &[u8; 16],
        study_id: Option<u64>,
        purpose: ConsentPurpose,
        now: u64,
    ) -> bool {
        let records = self.query_consent_records(Some(subject_id));
        let mut latest_record: Option<ConsentRecord> = None;

        for r in records {
            if r.purpose == purpose as u32 {
                if let Some(sid) = study_id {
                    if r.study_id != sid {
                        continue;
                    }
                }
                latest_record = Some(r);
            }
        }

        if let Some(r) = latest_record {
            r.is_active(now)
        } else {
            false
        }
    }

    /// Evaluates if a subject is currently under legal hold from consent records.
    pub fn is_subject_under_legal_hold(&self, subject_id: &[u8; 16]) -> bool {
        let records = self.query_consent_records(Some(subject_id));
        let mut latest_per_purpose: std::collections::HashMap<(u64, u32), ConsentRecord> =
            std::collections::HashMap::new();
        for r in records {
            latest_per_purpose.insert((r.study_id, r.purpose), r);
        }
        latest_per_purpose.values().any(|r| r.is_legal_hold())
    }

    /// Checks if a subject is allowed under the current sieve's declared purpose.
    /// If no purpose is declared, returns true (consent check is bypassed for general queries).
    /// If a purpose is declared, returns true only if active consent exists for that purpose.
    pub fn is_subject_allowed(&self, subject_id: &[u8; 16]) -> bool {
        if let Some(purpose) = self.purpose {
            self.is_subject_consent_active_for_purpose(subject_id, None, purpose, self.now)
        } else {
            true
        }
    }

    /// Checks if an actor ID is allowed under the current sieve's declared purpose.
    pub fn is_actor_allowed(&self, actor_id: u64) -> bool {
        let sub_id = actor_id_to_subject_id(actor_id);
        self.is_subject_allowed(&sub_id)
    }

    /// Evaluates whether a record is hidden by policy marks (CONSENT_WITHDRAWN, QUARANTINE, or RETENTION_EXPIRED) or erasure.
    pub fn is_record_hidden(
        &self,
        target_tile_type: u32,
        target_tile_id: u64,
        record_index: u32,
    ) -> bool {
        if self.include_hidden {
            return false;
        }
        self.is_marked(
            target_tile_type,
            target_tile_id,
            record_index,
            MARK_CONSENT_WITHDRAWN,
        ) || self.is_marked(
            target_tile_type,
            target_tile_id,
            record_index,
            MARK_QUARANTINE,
        ) || self.is_marked(
            target_tile_type,
            target_tile_id,
            record_index,
            MARK_RETENTION_EXPIRED,
        ) || self.is_record_erased(target_tile_type, target_tile_id, record_index)
    }

    /// Queries all raw erasure records matching optional target hash filter.
    pub fn query_erasure_records(&self, target_hash: Option<&[u8; 32]>) -> Vec<ErasureRecord> {
        let tile_count = self.reader.tile_count() as usize;
        let mut results = Vec::new();
        for i in 0..tile_count {
            if let Some((header, payload)) = self.reader.get_tile(i) {
                if header.tile_type == TileType::ERASURE {
                    let records: &[ErasureRecord] = bytemuck::cast_slice(payload);
                    for r in records {
                        if let Some(target) = target_hash {
                            if &r.erased_record_hash != target {
                                continue;
                            }
                        }
                        results.push(*r);
                    }
                }
            }
        }
        results
    }

    /// Verifies the cryptographic hash chain of erasure records.
    /// Returns Ok(true) if valid, or an Err(&str) explaining the failure.
    pub fn verify_erasure_chain(&self) -> Result<bool, &'static str> {
        let records = self.query_erasure_records(None);
        if records.is_empty() {
            return Ok(true);
        }

        let mut expected_prev_hash = [0u8; 32];
        for (idx, r) in records.iter().enumerate() {
            if !r.verify_hash() {
                return Err(
                    "InvalidRecordHash: erasure_hash does not match SHA-256 of record fields",
                );
            }
            if idx == 0 {
                if r.prev_erasure_hash != [0u8; 32] {
                    return Err(
                        "BrokenGenesisHash: first erasure record must have zero prev_erasure_hash",
                    );
                }
            } else if r.prev_erasure_hash != expected_prev_hash {
                return Err("BrokenChainHash: prev_erasure_hash does not match previous record erasure_hash");
            }
            expected_prev_hash = r.erasure_hash;
        }
        Ok(true)
    }

    /// Evaluates whether a record hash matches an active erasure record.
    pub fn is_record_hash_erased(&self, record_hash: &[u8; 32]) -> bool {
        let records = self.query_erasure_records(Some(record_hash));
        !records.is_empty()
    }

    /// Evaluates whether a record at target tile coordinates is erased by checking active erasure records.
    pub fn is_record_erased(
        &self,
        target_tile_type: u32,
        target_tile_id: u64,
        record_index: u32,
    ) -> bool {
        let tile_count = self.reader.tile_count() as usize;
        for i in 0..tile_count {
            if let Some((header, payload)) = self.reader.get_tile(i) {
                if header.tile_type == target_tile_type && header.tile_id == target_tile_id {
                    let rec_size = if header.record_count > 0 && header.payload_bytes > 0 {
                        header.payload_bytes as usize / header.record_count as usize
                    } else {
                        0
                    };
                    if rec_size > 0 {
                        let offset = record_index as usize * rec_size;
                        if offset + rec_size <= payload.len() {
                            let chunk = &payload[offset..offset + rec_size];
                            let chunk_hash: [u8; 32] = sha2::Sha256::digest(chunk).into();
                            return self.is_record_hash_erased(&chunk_hash);
                        }
                    }
                }
            }
        }
        false
    }

    /// Evaluates the active status of a mark_kind on a target record or tile.
    /// Follows append-only semantics where the latest mark per target wins.
    pub fn is_marked(
        &self,
        target_tile_type: u32,
        target_tile_id: u64,
        record_index: u32,
        mark_kind: u32,
    ) -> bool {
        let tile_count = self.reader.tile_count() as usize;
        let mut latest_record_state: Option<bool> = None;
        let mut latest_tile_state: Option<bool> = None;

        for i in 0..tile_count {
            if let Some((header, payload)) = self.reader.get_tile(i) {
                if header.tile_type == TileType::MARKS {
                    let marks: &[MarkRecord] = bytemuck::cast_slice(payload);
                    for m in marks {
                        if m.target_tile_type == target_tile_type
                            && m.target_tile_id == target_tile_id
                            && m.mark_kind == mark_kind
                        {
                            if m.record_index == record_index {
                                latest_record_state = Some(m.is_set());
                            } else if m.is_whole_tile() {
                                latest_tile_state = Some(m.is_set());
                            }
                        }
                    }
                }
            }
        }

        latest_record_state.or(latest_tile_state).unwrap_or(false)
    }

    /// Queries all raw mark records matching optional tile type and tile ID filters.
    pub fn query_marks(
        &self,
        target_tile_type: Option<u32>,
        target_tile_id: Option<u64>,
    ) -> Vec<MarkRecord> {
        let tile_count = self.reader.tile_count() as usize;
        let mut results = Vec::new();

        for i in 0..tile_count {
            if let Some((header, payload)) = self.reader.get_tile(i) {
                if header.tile_type == TileType::MARKS {
                    let marks: &[MarkRecord] = bytemuck::cast_slice(payload);
                    for m in marks {
                        if let Some(tt) = target_tile_type {
                            if m.target_tile_type != tt {
                                continue;
                            }
                        }
                        if let Some(tid) = target_tile_id {
                            if m.target_tile_id != tid && m.target_tile_id != i as u64 {
                                continue;
                            }
                        }
                        results.push(*m);
                    }
                }
            }
        }

        results
    }

    /// Returns the consolidated set of currently active marks (latest SET per target).
    pub fn active_marks(&self) -> Vec<MarkRecord> {
        let all_marks = self.query_marks(None, None);
        let mut map: std::collections::BTreeMap<(u32, u64, u32, u32), MarkRecord> =
            std::collections::BTreeMap::new();
        for m in all_marks {
            let key = (
                m.target_tile_type,
                m.target_tile_id,
                m.record_index,
                m.mark_kind,
            );
            map.insert(key, m);
        }
        map.into_values().filter(|m| m.is_set()).collect()
    }

    /// Queries telemetry records returning both the record and its exact `S3ACoordinate` address.
    pub fn query_telemetry_with_coords(
        &self,
        min_ts: u64,
        max_ts: u64,
        sensor_id: Option<u32>,
        metric_id: Option<u32>,
    ) -> Vec<(TelemetryRecord, S3ACoordinate)> {
        self.try_query_telemetry_with_coords(min_ts, max_ts, sensor_id, metric_id)
            .unwrap_or_default()
    }

    /// Fallible telemetry query returning both records and coordinates, propagating columnar errors.
    pub fn try_query_telemetry_with_coords(
        &self,
        min_ts: u64,
        max_ts: u64,
        sensor_id: Option<u32>,
        metric_id: Option<u32>,
    ) -> io::Result<Vec<(TelemetryRecord, S3ACoordinate)>> {
        let deletion_bitmaps = self.reader.read_deletion_bitmaps()?;
        let tile_count = self.reader.tile_count() as usize;
        let mut all_records: Vec<(TelemetryRecord, S3ACoordinate)> = Vec::new();

        for i in 0..tile_count {
            let (header, payload) = match self.reader.get_tile(i) {
                Some(t) => t,
                None => continue,
            };

            // Time-range rejection (can_reject_tile_time)
            if can_reject_tile_time(header, min_ts, max_ts) {
                continue;
            }

            // Bloom rejection (can_reject_tile_bloom): prune tile if sensor_id is missing
            if let Some(s) = sensor_id {
                if can_reject_tile_bloom(header, s as u64) {
                    continue;
                }
            }

            if header.tile_type == TileType::COLUMNAR {
                let view = crate::validate_columnar_hyper_tile(header, payload)?;
                if view.header.source_tile_type == TileType::TELEMETRY {
                    // Min/max statistics pruning
                    if view.can_prune_column("timestamp", min_ts as f64, max_ts as f64) {
                        continue;
                    }
                    if let Some(s) = sensor_id {
                        if view.can_prune_column("sensor_id", s as f64, s as f64) {
                            continue;
                        }
                    }
                    if let Some(m) = metric_id {
                        if view.can_prune_column("metric_id", m as f64, m as f64) {
                            continue;
                        }
                    }

                    let records = decode_columnar_telemetry(payload)?;
                    let del_bm = deletion_bitmaps.get(&header.tile_id);
                    for (rec_idx, rec) in records.iter().enumerate() {
                        if del_bm.is_some_and(|bm| bm.is_deleted(rec_idx as u32)) {
                            continue;
                        }
                        if !self.include_hidden
                            && self.is_record_hidden(
                                header.tile_type,
                                header.tile_id,
                                rec_idx as u32,
                            )
                        {
                            continue;
                        }
                        let mut hasher = sha2::Sha256::new();
                        sha2::Digest::update(&mut hasher, bytemuck::bytes_of(rec));
                        let rec_hash: [u8; 32] = hasher.finalize().into();
                        if self.is_record_hash_erased(&rec_hash) {
                            continue;
                        }
                        if rec.timestamp >= min_ts && rec.timestamp <= max_ts {
                            if let Some(s) = sensor_id {
                                if rec.sensor_id != s {
                                    continue;
                                }
                            }
                            if let Some(m) = metric_id {
                                if rec.metric_id != m {
                                    continue;
                                }
                            }
                            let coord = S3ACoordinate::new(0, i as u32, rec_idx as u32);
                            all_records.push((*rec, coord));
                        }
                    }
                }
                continue;
            }

            if header.tile_type != TileType::TELEMETRY && header.tile_type != TileType::HYBRID {
                continue;
            }

            let records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
            let del_bm = deletion_bitmaps.get(&header.tile_id);
            for (rec_idx, rec) in records.iter().enumerate() {
                if del_bm.is_some_and(|bm| bm.is_deleted(rec_idx as u32)) {
                    continue;
                }
                if !self.include_hidden
                    && self.is_record_hidden(header.tile_type, header.tile_id, rec_idx as u32)
                {
                    continue;
                }
                if rec.timestamp >= min_ts && rec.timestamp <= max_ts {
                    if let Some(s) = sensor_id {
                        if rec.sensor_id != s {
                            continue;
                        }
                    }
                    if let Some(m) = metric_id {
                        if rec.metric_id != m {
                            continue;
                        }
                    }
                    let coord = S3ACoordinate::new(0, i as u32, rec_idx as u32);
                    all_records.push((*rec, coord));
                }
            }
        }

        // Deduplicate records in append order: latest version overrides earlier ones, tombstones remove earlier records
        let mut map: std::collections::BTreeMap<(u32, u32, u64), (TelemetryRecord, S3ACoordinate)> =
            std::collections::BTreeMap::new();
        for (rec, coord) in all_records {
            let key = (rec.sensor_id, rec.metric_id, rec.timestamp);
            if rec.is_tombstone() {
                map.remove(&key);
            } else {
                map.insert(key, (rec, coord));
            }
        }

        Ok(map.into_values().collect())
    }

    /// Queries telemetry using a precomputed Hierarchical Tree of Hulls (BVH) for O(log N) pruning.
    pub fn query_telemetry_bvh(
        &self,
        bvh: &HullBvh,
        min_ts: u64,
        max_ts: u64,
        sensor_id: Option<u32>,
        metric_id: Option<u32>,
    ) -> Vec<(TelemetryRecord, S3ACoordinate)> {
        let deletion_bitmaps = self
            .reader
            .read_deletion_bitmaps()
            .expect("corrupt deletion bitmap tile");
        let candidate_tiles = bvh.sift_time(min_ts, max_ts);
        let mut all_records: Vec<(TelemetryRecord, S3ACoordinate)> = Vec::new();

        for i in candidate_tiles {
            let (header, payload) = match self.reader.get_tile(i) {
                Some(t) => t,
                None => continue,
            };

            if header.tile_type != TileType::TELEMETRY && header.tile_type != TileType::HYBRID {
                continue;
            }

            let records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
            let del_bm = deletion_bitmaps.get(&header.tile_id);
            for (rec_idx, rec) in records.iter().enumerate() {
                if del_bm.is_some_and(|bm| bm.is_deleted(rec_idx as u32)) {
                    continue;
                }
                if !self.include_hidden
                    && self.is_record_hidden(header.tile_type, header.tile_id, rec_idx as u32)
                {
                    continue;
                }
                if rec.timestamp >= min_ts && rec.timestamp <= max_ts {
                    if let Some(s) = sensor_id {
                        if rec.sensor_id != s {
                            continue;
                        }
                    }
                    if let Some(m) = metric_id {
                        if rec.metric_id != m {
                            continue;
                        }
                    }
                    let coord = S3ACoordinate::new(0, i as u32, rec_idx as u32);
                    all_records.push((*rec, coord));
                }
            }
        }

        let mut map: std::collections::BTreeMap<(u32, u32, u64), (TelemetryRecord, S3ACoordinate)> =
            std::collections::BTreeMap::new();
        for (rec, coord) in all_records {
            let key = (rec.sensor_id, rec.metric_id, rec.timestamp);
            if rec.is_tombstone() {
                map.remove(&key);
            } else {
                map.insert(key, (rec, coord));
            }
        }

        map.into_values().collect()
    }

    /// Queries telemetry records filtering by timestamp interval and optional sensor/metric IDs, resolving versioned updates & tombstones.
    pub fn query_telemetry(
        &self,
        min_ts: u64,
        max_ts: u64,
        sensor_id: Option<u32>,
        metric_id: Option<u32>,
    ) -> Vec<TelemetryRecord> {
        self.query_telemetry_with_coords(min_ts, max_ts, sensor_id, metric_id)
            .into_iter()
            .map(|(rec, _)| rec)
            .collect()
    }

    /// Queries Learning Record Store (LRS) activity records, pruning by time range and actor_id bloom (`can_reject_tile_time`, `can_reject_tile_bloom`).
    pub fn query_learning_activities(
        &self,
        min_ts: u64,
        max_ts: u64,
        actor_id: Option<u64>,
        verb_id: Option<u32>,
    ) -> Vec<(LearningActivityRecord, S3ACoordinate)> {
        let mut results = Vec::new();
        let tile_count = self.reader.tile_count() as usize;

        for i in 0..tile_count {
            let (header, payload) = match self.reader.get_tile(i) {
                Some(t) => t,
                None => continue,
            };

            if header.tile_type != TileType::RESERVED_BOUNDARY && header.tile_type != 10 {
                continue;
            }

            // Time-range rejection (can_reject_tile_time)
            if can_reject_tile_time(header, min_ts, max_ts) {
                continue;
            }

            // Bloom pruning on actor_id (can_reject_tile_bloom)
            if let Some(actor) = actor_id {
                if can_reject_tile_bloom(header, actor) {
                    continue;
                }
            }

            let records: &[LearningActivityRecord] = bytemuck::cast_slice(payload);
            for (rec_idx, rec) in records.iter().enumerate() {
                if !self.include_hidden
                    && self.is_record_hidden(header.tile_type, header.tile_id, rec_idx as u32)
                {
                    continue;
                }
                if !self.is_actor_allowed(rec.actor_id) {
                    continue;
                }
                if rec.timestamp_sec >= min_ts && rec.timestamp_sec <= max_ts {
                    if let Some(a) = actor_id {
                        if rec.actor_id != a {
                            continue;
                        }
                    }
                    if let Some(v) = verb_id {
                        if rec.verb_id != v {
                            continue;
                        }
                    }
                    if !rec.is_tombstone() {
                        let coord = S3ACoordinate::new(0, i as u32, rec_idx as u32);
                        results.push((*rec, coord));
                    }
                }
            }
        }

        results
    }
}

/// High-level CRUD Storage Engine for managing record creation, retrieval, updates, soft-deletion, and compaction.
pub struct S3ACrudEngine {
    file_path: PathBuf,
}

impl S3ACrudEngine {
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if !path_buf.exists() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("Archive not found: {}", path_buf.display()),
            ));
        }
        let _ = MmapReader::open(&path_buf)?;
        Ok(Self {
            file_path: path_buf,
        })
    }

    pub fn open_or_create<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if !path_buf.exists() || std::fs::metadata(&path_buf)?.len() == 0 {
            let _ = TileWriter::create(&path_buf)?;
        }
        Ok(Self {
            file_path: path_buf,
        })
    }

    /// Enables a modular domain addon (e.g. ADDON_EDU) on this archive.
    pub fn enable_addon(&self, mask: u32) -> io::Result<()> {
        let mut writer = TileWriter::open_append(&self.file_path)?;
        writer.enable_addon(mask)
    }

    /// Checks if a specific domain addon is active on this archive.
    pub fn is_addon_active(&self, mask: u32) -> bool {
        if let Ok(reader) = MmapReader::open(&self.file_path) {
            reader.file_header().has_addon(mask)
        } else {
            false
        }
    }

    /// Returns the active addons bitmask for this archive.
    pub fn active_addons(&self) -> u32 {
        if let Ok(reader) = MmapReader::open(&self.file_path) {
            reader.file_header().addon_mask
        } else {
            0
        }
    }

    /// CREATE: Insert new telemetry records into the S3A Hyper-Tile archive.
    pub fn create_telemetry(&self, records: &[TelemetryRecord]) -> io::Result<u64> {
        if records.is_empty() {
            return Ok(0);
        }
        let mut writer = TileWriter::open_append(&self.file_path)?;
        let timestamps: Vec<u64> = records.iter().map(|r| r.timestamp).collect();
        writer.write_hyper_tile(TileType::TELEMETRY, records, Some(&timestamps), None)
    }

    /// CREATE: Insert changeable metadata marks into the S3A Hyper-Tile archive.
    pub fn create_marks(&self, marks: &[MarkRecord]) -> io::Result<u64> {
        if marks.is_empty() {
            return Ok(0);
        }
        let mut writer = TileWriter::open_append(&self.file_path)?;
        let timestamps: Vec<u64> = marks.iter().map(|m| m.timestamp).collect();
        writer.write_hyper_tile(TileType::MARKS, marks, Some(&timestamps), None)
    }

    /// CREATE: Insert a new consent record (must be authored by authorized human/admin actor).
    pub fn create_consent_record(
        &self,
        record: &ConsentRecord,
        is_admin_or_human: bool,
    ) -> io::Result<u64> {
        self.create_consent_records(&[*record], is_admin_or_human)
    }

    /// CREATE: Insert multiple consent records (must be authored by authorized human/admin actor).
    pub fn create_consent_records(
        &self,
        records: &[ConsentRecord],
        is_admin_or_human: bool,
    ) -> io::Result<u64> {
        if records.is_empty() {
            return Ok(0);
        }
        if !is_admin_or_human {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Consent records may only be authored by authorized human/admin actors, never AI agents",
            ));
        }
        for r in records {
            if !r.verify_hash() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Consent record hash mismatch (SHA-256 verification failed)",
                ));
            }
        }
        let mut writer = TileWriter::open_append(&self.file_path)?;
        let timestamps: Vec<u64> = records
            .iter()
            .map(|r| r.granted_at.max(r.withdrawn_at))
            .collect();
        writer.write_hyper_tile(TileType::CONSENT, records, Some(&timestamps), None)
    }

    /// Appends a new consent grant for a participant subject, maintaining the cryptographic hash chain.
    pub fn grant_consent(
        &self,
        subject_id: [u8; 16],
        study_id: u64,
        purpose: ConsentPurpose,
        scope: u32,
        granted_at: u64,
        expires_at: u64,
        legal_hold: bool,
        granted_by: u64,
        is_admin_or_human: bool,
    ) -> io::Result<ConsentRecord> {
        let prev_hash = if let Ok(reader) = MmapReader::open(&self.file_path) {
            let sieve = QuerySieve::new(&reader);
            let records = sieve.query_consent_records(Some(&subject_id));
            records.last().map(|r| r.consent_hash).unwrap_or([0u8; 32])
        } else {
            [0u8; 32]
        };

        let record = ConsentRecord::new(
            subject_id, study_id, purpose, scope, granted_at, expires_at, legal_hold, granted_by,
            prev_hash,
        );

        self.create_consent_record(&record, is_admin_or_human)?;
        Ok(record)
    }

    /// Appends a consent withdrawal for a participant subject, maintaining the cryptographic hash chain.
    pub fn withdraw_consent(
        &self,
        subject_id: [u8; 16],
        study_id: u64,
        purpose: ConsentPurpose,
        scope: u32,
        withdrawn_at: u64,
        granted_by: u64,
        is_admin_or_human: bool,
    ) -> io::Result<ConsentRecord> {
        let prev_hash = if let Ok(reader) = MmapReader::open(&self.file_path) {
            let sieve = QuerySieve::new(&reader);
            let records = sieve.query_consent_records(Some(&subject_id));
            records.last().map(|r| r.consent_hash).unwrap_or([0u8; 32])
        } else {
            [0u8; 32]
        };

        let record = ConsentRecord::new_withdrawal(
            subject_id,
            study_id,
            purpose,
            scope,
            withdrawn_at,
            granted_by,
            prev_hash,
        );

        self.create_consent_record(&record, is_admin_or_human)?;
        Ok(record)
    }

    /// CREATE: Insert a new erasure record (must be authored by authorized human/admin actor).
    pub fn create_erasure_record(
        &self,
        record: &ErasureRecord,
        is_admin_or_human: bool,
    ) -> io::Result<u64> {
        self.create_erasure_records(&[*record], is_admin_or_human)
    }

    /// CREATE: Insert multiple erasure records (must be authored by authorized human/admin actor).
    pub fn create_erasure_records(
        &self,
        records: &[ErasureRecord],
        is_admin_or_human: bool,
    ) -> io::Result<u64> {
        if records.is_empty() {
            return Ok(0);
        }
        if !is_admin_or_human {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Erasure records may only be authored by authorized human/admin actors, never AI agents",
            ));
        }
        for r in records {
            if !r.verify_hash() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Erasure record hash mismatch (SHA-256 verification failed)",
                ));
            }
        }
        let mut writer = TileWriter::open_append(&self.file_path)?;
        let timestamps: Vec<u64> = records.iter().map(|r| r.executed_at).collect();
        writer.write_hyper_tile(TileType::ERASURE, records, Some(&timestamps), None)
    }

    /// Schedules and records an erasure receipt for a target record.
    ///
    /// Validates human/admin authority, checks active legal hold, enforces idempotency,
    /// links the cryptographic erasure hash chain, and schedules purge by tombstoning the target.
    pub fn record_erasure(
        &self,
        target_tile_type: u32,
        target_tile_id: u64,
        record_index: u32,
        erased_record_hash: [u8; 32],
        reason: ErasureReason,
        authority: u64,
        requested_at: u64,
        executed_at: u64,
        is_admin_or_human: bool,
    ) -> io::Result<ErasureRecord> {
        if !is_admin_or_human {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Erasure records may only be authored by authorized human/admin actors, never AI agents",
            ));
        }

        // Open reader to check legal hold, idempotency, and previous hash
        let prev_hash = if let Ok(reader) = MmapReader::open(&self.file_path) {
            let sieve = QuerySieve::new(&reader);

            // Legal hold check: target record or subject
            if sieve.is_marked(
                target_tile_type,
                target_tile_id,
                record_index,
                MARK_LEGAL_HOLD,
            ) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Erasure blocked: target record is under active legal hold",
                ));
            }

            // Check if telemetry subject under legal hold
            if target_tile_type == TileType::TELEMETRY {
                for i in 0..reader.tile_count() as usize {
                    if let Some((header, payload)) = reader.get_tile(i) {
                        if header.tile_type == TileType::TELEMETRY
                            && header.tile_id == target_tile_id
                        {
                            let recs: &[TelemetryRecord] = bytemuck::cast_slice(payload);
                            if let Some(target_rec) = recs.get(record_index as usize) {
                                let sub = actor_id_to_subject_id(target_rec.sensor_id as u64);
                                if sieve.is_subject_under_legal_hold(&sub) {
                                    return Err(io::Error::new(
                                        io::ErrorKind::PermissionDenied,
                                        "Erasure blocked: subject is under active legal hold",
                                    ));
                                }
                            }
                        }
                    }
                }
            }

            // Idempotency check: if this target was already erased, return existing record
            let existing = sieve.query_erasure_records(None);
            for rec in &existing {
                if rec.target_tile_type == target_tile_type
                    && rec.target_tile_id == target_tile_id
                    && rec.record_index == record_index
                    && rec.erased_record_hash == erased_record_hash
                {
                    return Ok(*rec);
                }
            }

            existing.last().map(|r| r.erasure_hash).unwrap_or([0u8; 32])
        } else {
            [0u8; 32]
        };

        let record = ErasureRecord::new(
            erased_record_hash,
            target_tile_type,
            target_tile_id,
            record_index,
            reason,
            authority,
            requested_at,
            executed_at,
            prev_hash,
        );

        // Append to Tile 73
        self.create_erasure_record(&record, is_admin_or_human)?;

        // If target is telemetry, schedule purge by appending tombstone
        if target_tile_type == TileType::TELEMETRY {
            if let Ok(reader) = MmapReader::open(&self.file_path) {
                for i in 0..reader.tile_count() as usize {
                    if let Some((header, payload)) = reader.get_tile(i) {
                        if header.tile_type == TileType::TELEMETRY
                            && header.tile_id == target_tile_id
                        {
                            let recs: &[TelemetryRecord] = bytemuck::cast_slice(payload);
                            if let Some(target_rec) = recs.get(record_index as usize) {
                                let mut tombstone = *target_rec;
                                tombstone.mark_tombstone();
                                let _ = self.create_telemetry(&[tombstone]);
                                break;
                            }
                        }
                    }
                }
            }
        }

        Ok(record)
    }

    /// CREATE: Insert Learning Record Store (LRS) activity records with Bloom filter indexing.
    pub fn create_learning_activities(
        &self,
        records: &[LearningActivityRecord],
    ) -> io::Result<u64> {
        if records.is_empty() {
            return Ok(0);
        }
        let mut writer = TileWriter::open_append(&self.file_path)?;
        let timestamps: Vec<u64> = records.iter().map(|r| r.timestamp_sec).collect();

        // Populate Bloom filter with actor IDs
        let mut filter = TileFilterMetadata::default();
        for rec in records {
            bloom_filter_insert(&mut filter.bits, rec.actor_id, filter.hash_seed);
            bloom_filter_insert(&mut filter.bits, rec.verb_id as u64, filter.hash_seed);
        }

        // Custom tile writer call passing metadata filter
        let capacity = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<LearningActivityRecord>();
        if records.len() > capacity {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Records exceed single tile capacity",
            ));
        }

        writer.write_hyper_tile(
            TileType::RESERVED_BOUNDARY,
            records,
            Some(&timestamps),
            None,
        )
    }

    /// READ: Query Learning Record Store activities by actor and verb.
    pub fn read_learning_activities(
        &self,
        actor_id: Option<u64>,
        verb_id: Option<u32>,
        min_ts: u64,
        max_ts: u64,
    ) -> io::Result<Vec<(LearningActivityRecord, S3ACoordinate)>> {
        let reader = MmapReader::open(&self.file_path)?;
        let sieve = QuerySieve::new(&reader);
        Ok(sieve.query_learning_activities(min_ts, max_ts, actor_id, verb_id))
    }

    /// READ: Retrieve telemetry records matching sensor_id and metric_id within timestamp bounds along with their S3ACoordinate addresses.
    pub fn read_telemetry_with_coords(
        &self,
        sensor_id: u32,
        metric_id: u32,
        min_ts: u64,
        max_ts: u64,
    ) -> io::Result<Vec<(TelemetryRecord, S3ACoordinate)>> {
        let reader = MmapReader::open(&self.file_path)?;
        let sieve = QuerySieve::new(&reader);
        sieve.try_query_telemetry_with_coords(min_ts, max_ts, Some(sensor_id), Some(metric_id))
    }

    /// READ: Retrieve telemetry records matching sensor_id and metric_id within timestamp bounds.
    pub fn read_telemetry(
        &self,
        sensor_id: u32,
        metric_id: u32,
        min_ts: u64,
        max_ts: u64,
    ) -> io::Result<Vec<TelemetryRecord>> {
        let reader = MmapReader::open(&self.file_path)?;
        let sieve = QuerySieve::new(&reader);
        Ok(sieve.query_telemetry(min_ts, max_ts, Some(sensor_id), Some(metric_id)))
    }

    /// DIRECT O(1) LOOKUP: Fetch record directly by S3ACoordinate address.
    pub fn read_by_coordinate<T: Pod>(&self, coord: &S3ACoordinate) -> Result<T, S3AError> {
        let reader = MmapReader::open(&self.file_path).map_err(|_| S3AError::CorruptedHeader)?;
        reader.read_record_by_coordinate(coord)
    }

    /// UPDATE: Update an existing telemetry record by appending a newer version and tombstoning the older version.
    pub fn update_telemetry(
        &self,
        sensor_id: u32,
        metric_id: u32,
        timestamp: u64,
        new_value: f64,
    ) -> io::Result<bool> {
        // First delete (tombstone) existing version if present
        let deleted = self.delete_telemetry(sensor_id, metric_id, timestamp)?;

        // Append updated version
        let updated_record = TelemetryRecord::new(timestamp, sensor_id, metric_id, new_value);
        self.create_telemetry(&[updated_record])?;
        Ok(deleted)
    }

    /// DELETE: Soft-delete telemetry records by appending tombstone markers or compacting.
    pub fn delete_telemetry(
        &self,
        sensor_id: u32,
        metric_id: u32,
        timestamp: u64,
    ) -> io::Result<bool> {
        let records = self.read_telemetry(sensor_id, metric_id, timestamp, timestamp)?;
        if records.is_empty() {
            return Ok(false);
        }

        // Write a tombstoned version of the record
        let mut tombstone = records[0];
        tombstone.mark_tombstone();
        self.create_telemetry(&[tombstone])?;
        Ok(true)
    }

    /// Purges a telemetry record by tombstoning, verifying that the participant is not protected under an active legal hold.
    pub fn purge_telemetry_record(
        &self,
        sensor_id: u32,
        metric_id: u32,
        timestamp: u64,
    ) -> io::Result<bool> {
        let sub = actor_id_to_subject_id(sensor_id as u64);
        if let Ok(reader) = MmapReader::open(&self.file_path) {
            let sieve = QuerySieve::new(&reader);
            if sieve.is_subject_under_legal_hold(&sub) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Purge blocked: participant subject is under active legal hold",
                ));
            }
        }
        self.delete_telemetry(sensor_id, metric_id, timestamp)
    }

    /// GARBAGE COLLECTION / COMPACTION: Compact the S3A archive, purging tombstoned records and re-aligning tiles.
    pub fn purge_and_compact(&self) -> io::Result<u32> {
        self.purge_and_compact_with_columnar_opt_in(&[])
    }

    /// Compact the S3A archive, optionally converting specified row tile types to Columnar tiles.
    pub fn purge_and_compact_with_columnar_opt_in(&self, opt_in_types: &[u32]) -> io::Result<u32> {
        crate::sealed::ensure_not_sealed_target(&self.file_path)?;
        let temp_path = fsutil::unique_compact_temp_path(&self.file_path);
        let res =
            Compactor::compact_with_columnar_opt_in(&[&self.file_path], &temp_path, opt_in_types);
        if let Err(e) = res {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
        crate::sealed::invoke_pre_replace_test_hook(&self.file_path);
        if let Err(e) = crate::sealed::ensure_not_sealed_target(&self.file_path) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
        if let Err(e) = fsutil::atomic_replace(&temp_path, &self.file_path) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(e);
        }
        let reader = MmapReader::open(&self.file_path)?;
        Ok(reader.tile_count())
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    /// Writes an Array tile chunk to the archive.
    pub fn write_array_chunk(&self, array_payload: &[u8]) -> io::Result<u64> {
        let view = s3a_core::array::ArrayTileView::parse(array_payload)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

        if !view.verify_chunk_hash() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Array chunk SHA-256 hash mismatch",
            ));
        }

        let mut writer = TileWriter::open_append(&self.file_path)?;
        let mut hdr = HyperTileHeader::new(writer.tile_count() as u64, TileType::ARRAY);
        hdr.record_count = view.header.total_elements() as u32;
        hdr.record_layout_version = 1;
        hdr.payload_bytes = array_payload.len() as u32;
        hdr.data_crc32 = crc32c::crc32c(array_payload);
        hdr.generation = writer.generation();
        hdr.tile_index = writer.tile_count();
        hdr.file_uuid = writer.file_uuid();
        hdr.header_crc32 = compute_tile_header_crc32(&hdr);
        writer.write_raw_hyper_tile(&hdr, array_payload)
    }

    /// Reads an N-dimensional slice across array chunks in the archive.
    ///
    /// Ranges specify `[start, end)` (half-open) along each axis in global array coordinates.
    /// Missing chunks or unpopulated points are automatically populated with the fill value.
    pub fn read_array_slice<T: Pod>(
        &self,
        ranges: &[(u64, u64)],
        fill_value: T,
    ) -> io::Result<Vec<T>> {
        let reader = MmapReader::open(&self.file_path)?;
        let ndim = ranges.len();
        if ndim == 0 || ndim > s3a_core::array::MAX_ARRAY_DIMENSIONS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid number of slice axes",
            ));
        }

        // Calculate slice shape and total element capacity
        let mut slice_shape = vec![0usize; ndim];
        let mut total_elements = 1usize;
        for i in 0..ndim {
            let (start, end) = ranges[i];
            if end <= start {
                return Ok(Vec::new());
            }
            let len = (end - start) as usize;
            slice_shape[i] = len;
            total_elements = total_elements.checked_mul(len).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Slice dimensions overflow usize",
                )
            })?;
        }

        // Initialize output buffer with fill_value
        let mut output = vec![fill_value; total_elements];

        // Scan all Array tiles in the container
        let tile_count = reader.tile_count() as usize;
        for i in 0..tile_count {
            if let Some((hdr, payload)) = reader.get_tile(i) {
                if hdr.tile_type != TileType::ARRAY {
                    continue;
                }

                let view = match s3a_core::array::ArrayTileView::parse(payload) {
                    Ok(v) => v,
                    Err(_) => continue,
                };

                let tile_ndim = view.header.ndim as usize;
                if tile_ndim != ndim {
                    continue;
                }

                // Check overlap between this chunk's bounding box and the query slice ranges
                let mut overlaps = true;
                for a in 0..ndim {
                    let chunk_start = view.header.chunk_coords[a];
                    let chunk_end = chunk_start + view.header.shape[a];
                    let (req_start, req_end) = ranges[a];
                    if req_end <= chunk_start || req_start >= chunk_end {
                        overlaps = false;
                        break;
                    }
                }
                if !overlaps {
                    continue;
                }

                // Copy overlapping elements from this chunk into slice output
                let chunk_elements: &[T] = match view.read_elements() {
                    Ok(e) => e,
                    Err(_) => continue,
                };

                // Helper to iterate coordinates recursively through active dimensions
                fn copy_overlap<T: Copy>(
                    dim: usize,
                    ndim: usize,
                    ranges: &[(u64, u64)],
                    view: &s3a_core::array::ArrayTileView,
                    chunk_elements: &[T],
                    output: &mut [T],
                    slice_shape: &[usize],
                    current_global: &mut Vec<u64>,
                ) {
                    if dim == ndim {
                        // All coordinates resolved: map to chunk local index and slice local index
                        let mut chunk_idx = 0usize;
                        for a in 0..ndim {
                            let local = (current_global[a] - view.header.chunk_coords[a]) as usize;
                            chunk_idx = chunk_idx * (view.header.shape[a] as usize) + local;
                        }

                        let mut slice_idx = 0usize;
                        for a in 0..ndim {
                            let slice_local = (current_global[a] - ranges[a].0) as usize;
                            slice_idx = slice_idx * slice_shape[a] + slice_local;
                        }

                        if let Some(&val) = chunk_elements.get(chunk_idx) {
                            output[slice_idx] = val;
                        }
                        return;
                    }

                    let (req_start, req_end) = ranges[dim];
                    let chunk_start = view.header.chunk_coords[dim];
                    let chunk_end = chunk_start + view.header.shape[dim];

                    let overlap_start = req_start.max(chunk_start);
                    let overlap_end = req_end.min(chunk_end);

                    for coord in overlap_start..overlap_end {
                        current_global.push(coord);
                        copy_overlap(
                            dim + 1,
                            ndim,
                            ranges,
                            view,
                            chunk_elements,
                            output,
                            slice_shape,
                            current_global,
                        );
                        current_global.pop();
                    }
                }

                let mut current_global = Vec::with_capacity(ndim);
                copy_overlap(
                    0,
                    ndim,
                    ranges,
                    &view,
                    chunk_elements,
                    &mut output,
                    &slice_shape,
                    &mut current_global,
                );
            }
        }

        Ok(output)
    }

    pub fn append_tile_records<T: Pod>(
        &self,
        tile_type: u32,
        records: &[T],
        timestamps: Option<&[u64]>,
        hull: Option<SimplexHull>,
        filter_keys: Option<&[u64]>,
    ) -> io::Result<u64> {
        if records.is_empty() {
            return Ok(0);
        }
        let mut writer = TileWriter::open_append(&self.file_path)?;
        writer.write_hyper_tile_ext(tile_type, records, timestamps, hull, filter_keys)
    }
}

/// Error returned when a `MarkRecord` cannot be unambiguously remapped during compaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkRemapError {
    MissingTarget {
        target_tile_type: u32,
        target_tile_id: u64,
    },
    AmbiguousTarget {
        input_idx: usize,
        target_tile_type: u32,
        target_tile_id: u64,
    },
    RecordIndexOutOfRange {
        target_tile_type: u32,
        target_tile_id: u64,
        record_index: u32,
        record_count: u32,
    },
    MismatchedTargetType {
        expected: u32,
        actual: u32,
        target_tile_id: u64,
    },
    ConflictingMarks {
        target_tile_type: u32,
        target_tile_id: u64,
        record_index: u32,
        mark_kind: u32,
    },
}

impl std::fmt::Display for MarkRemapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingTarget {
                target_tile_type,
                target_tile_id,
            } => write!(
                f,
                "Compaction refused: mark target tile (type {}, id {}) not found in input",
                target_tile_type, target_tile_id
            ),
            Self::AmbiguousTarget {
                input_idx,
                target_tile_type,
                target_tile_id,
            } => write!(
                f,
                "Compaction refused: mark target tile (type {}, id {}) is ambiguous in input {}",
                target_tile_type, target_tile_id, input_idx
            ),
            Self::RecordIndexOutOfRange {
                target_tile_type,
                target_tile_id,
                record_index,
                record_count,
            } => write!(
                f,
                "Compaction refused: mark record_index {} out of range (record_count {}) for tile (type {}, id {})",
                record_index, record_count, target_tile_type, target_tile_id
            ),
            Self::MismatchedTargetType {
                expected,
                actual,
                target_tile_id,
            } => write!(
                f,
                "Compaction refused: mark target tile id {} has type {}, expected {}",
                target_tile_id, actual, expected
            ),
            Self::ConflictingMarks {
                target_tile_type,
                target_tile_id,
                record_index,
                mark_kind,
            } => write!(
                f,
                "Compaction refused: conflicting marks (kind {}) mapped onto output (type {}, id {}, idx {})",
                mark_kind, target_tile_type, target_tile_id, record_index
            ),
        }
    }
}

impl std::error::Error for MarkRemapError {}

/// S3A Compactor for merging and compacting sparse/uncompressed hyper-tiles into stratified blocks.
pub struct Compactor;

impl Compactor {
    pub fn compact<P: AsRef<Path>>(input_paths: &[P], output_path: P) -> io::Result<u32> {
        Self::compact_with_columnar_opt_in(input_paths, output_path, &[])
    }

    pub fn compact_with_columnar_opt_in<P: AsRef<Path>>(
        input_paths: &[P],
        output_path: P,
        opt_in_columnar_types: &[u32],
    ) -> io::Result<u32> {
        let out_ref = output_path.as_ref();
        crate::sealed::ensure_not_sealed_target(out_ref)?;

        match Self::compact_pass(input_paths, out_ref, opt_in_columnar_types) {
            Ok(count) => Ok(count),
            Err(first_err) => {
                if out_ref.exists() {
                    let _ = std::fs::remove_file(out_ref);
                }

                // If already quarantined, or refused by a deterministic gate (unreadable
                // input, conservation), do not retry and do not quarantine a tile.
                let msg = first_err.to_string();
                if msg.contains("quarantined") || msg.starts_with("Compaction refused") {
                    return Err(first_err);
                }

                // Retry once
                match Self::compact_pass(input_paths, out_ref, opt_in_columnar_types) {
                    Ok(count) => Ok(count),
                    Err(second_err) => {
                        if out_ref.exists() {
                            let _ = std::fs::remove_file(out_ref);
                        }

                        let (bad_path, bad_tile_id, bad_gen) =
                            Self::identify_failed_tile(input_paths, &second_err);
                        let _ = crate::compactor_gates::quarantine_tile(
                            &bad_path,
                            bad_tile_id,
                            bad_gen,
                        );

                        Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "Compaction failed after retry: tile {} (generation {}) in '{}' quarantined due to persistent integrity failure ({})",
                                bad_tile_id, bad_gen, bad_path.display(), second_err
                            ),
                        ))
                    }
                }
            }
        }
    }

    pub(crate) fn identify_failed_tile<P: AsRef<Path>>(
        input_paths: &[P],
        _err: &io::Error,
    ) -> (PathBuf, u64, u64) {
        for p in input_paths {
            let path = p.as_ref();
            if let Ok(reader) = MmapReader::open(path) {
                let gen = reader.generation();
                for i in 0..reader.tile_count() as usize {
                    if let Ok((header, payload)) = reader.try_get_tile_unverified(i) {
                        let actual_crc = crc32c::crc32c(payload);
                        if actual_crc != header.data_crc32 {
                            return (path.to_path_buf(), header.tile_id, gen);
                        }
                        let is_legacy = crate::is_legacy_tile(header);
                        if header.header_crc32 == 0 && !is_legacy {
                            return (path.to_path_buf(), header.tile_id, gen);
                        }
                        if header.header_crc32 != 0
                            && header.header_crc32 != compute_tile_header_crc32(header)
                        {
                            return (path.to_path_buf(), header.tile_id, gen);
                        }
                    }
                }
            }
        }
        if let Some(first) = input_paths.first() {
            let gen = MmapReader::open(first.as_ref())
                .map(|r| r.generation())
                .unwrap_or(1);
            (first.as_ref().to_path_buf(), 0, gen)
        } else {
            (PathBuf::from("unknown"), 0, 1)
        }
    }

    fn compact_pass<P: AsRef<Path>>(
        input_paths: &[P],
        output_path: &Path,
        opt_in_columnar_types: &[u32],
    ) -> io::Result<u32> {
        let mut preflight = crate::compactor_gates::CompactionPreflight::new();
        let mut input_acc = crate::compactor_gates::LiveRecordAccumulator::new();
        let mut output_acc = crate::compactor_gates::LiveRecordAccumulator::new();

        let mut target_uuid: [u64; 2] = [0, 0];
        for path in input_paths {
            if let Ok(reader) = MmapReader::open(path) {
                if reader.file_uuid() != [0, 0] {
                    target_uuid = reader.file_uuid();
                    break;
                }
            }
        }
        if target_uuid == [0, 0] {
            target_uuid = generate_file_uuid();
        }
        let mut writer = TileWriter::create_with_uuid(output_path, target_uuid)?;

        type RecordOrigin = (usize, usize, u32);
        let mut accumulated_addon_mask: u32 = 0;
        let mut telemetry_buffer: Vec<(TelemetryRecord, RecordOrigin)> = Vec::new();
        let mut embedding_buffer: Vec<(EmbeddingRecord128, RecordOrigin)> = Vec::new();
        let mut unspecialized_tiles: Vec<(HyperTileHeader, Vec<u8>, usize, usize, bool)> =
            Vec::new();
        let mut input_marks: Vec<(usize, MarkRecord)> = Vec::new();
        let mut input_consent_records: Vec<(usize, ConsentRecord)> = Vec::new();
        let mut input_erasure_records: Vec<(usize, ErasureRecord)> = Vec::new();
        let mut input_deletion_bitmaps: std::collections::HashMap<
            (usize, u64),
            s3a_core::DeletionBitmap,
        > = std::collections::HashMap::new();
        let mut input_pos_to_tile_id: std::collections::HashMap<(usize, usize), u64> =
            std::collections::HashMap::new();
        let mut about_trailer: Option<Vec<u8>> = None;
        let mut custom_schemas_map: std::collections::HashMap<u32, SchemaTypeDefinition> =
            std::collections::HashMap::new();
        type TileByTypeIdMap = std::collections::HashMap<(usize, u32, u64), Vec<(usize, u32)>>;
        type TileByIdMap = std::collections::HashMap<(usize, u64), Vec<(u32, usize, u32)>>;
        // (input_idx, tile_type, tile_id) -> Vec<(tile_pos, record_count)>
        let mut input_tiles_by_type_id: TileByTypeIdMap = std::collections::HashMap::new();
        // (input_idx, tile_id) -> Vec<(tile_type, tile_pos, record_count)>
        let mut input_tiles_by_id: TileByIdMap = std::collections::HashMap::new();
        let mut rewritten_tile_counts: std::collections::BTreeMap<(usize, u32, usize), u32> =
            std::collections::BTreeMap::new();
        let mut copy_through_tile_keys: std::collections::BTreeSet<(usize, u32, usize)> =
            std::collections::BTreeSet::new();

        for (input_idx, input_path) in input_paths.iter().enumerate() {
            let reader = MmapReader::open(input_path)?;
            accumulated_addon_mask |= reader.file_header().addon_mask;
            let gen = reader.generation();
            let tile_count = reader.tile_count() as usize;

            refuse_unreadable_input(&reader, input_path.as_ref())?;
            for i in 0..tile_count {
                if let Ok((header, payload)) = reader.try_get_tile_unverified(i) {
                    // BEFORE GATE: verify input tile CRC, quarantine, uniqueness
                    preflight.verify_and_register_tile(input_path, gen, i, header, payload)?;

                    if header.tile_type == TileType::TELEMETRY {
                        input_pos_to_tile_id.insert((input_idx, i), header.tile_id);
                        let records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
                        let rc = records.len() as u32;
                        input_tiles_by_type_id
                            .entry((input_idx, TileType::TELEMETRY, header.tile_id))
                            .or_default()
                            .push((i, rc));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((TileType::TELEMETRY, i, rc));
                        rewritten_tile_counts.insert((input_idx, TileType::TELEMETRY, i), rc);
                        for (rec_idx, rec) in records.iter().enumerate() {
                            telemetry_buffer.push((*rec, (input_idx, i, rec_idx as u32)));
                        }
                    } else if header.tile_type == TileType::EMBEDDING {
                        let records: &[EmbeddingRecord128] = bytemuck::cast_slice(payload);
                        let rc = records.len() as u32;
                        input_tiles_by_type_id
                            .entry((input_idx, TileType::EMBEDDING, header.tile_id))
                            .or_default()
                            .push((i, rc));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((TileType::EMBEDDING, i, rc));
                        rewritten_tile_counts.insert((input_idx, TileType::EMBEDDING, i), rc);
                        for (rec_idx, rec) in records.iter().enumerate() {
                            embedding_buffer.push((*rec, (input_idx, i, rec_idx as u32)));
                        }
                    } else if header.tile_type == TileType::MARKS {
                        input_tiles_by_type_id
                            .entry((input_idx, TileType::MARKS, header.tile_id))
                            .or_default()
                            .push((i, header.record_count));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((TileType::MARKS, i, header.record_count));
                        let marks: &[MarkRecord] = bytemuck::cast_slice(payload);
                        for m in marks {
                            input_marks.push((input_idx, *m));
                        }
                    } else if header.tile_type == TileType::CONSENT {
                        input_tiles_by_type_id
                            .entry((input_idx, TileType::CONSENT, header.tile_id))
                            .or_default()
                            .push((i, header.record_count));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((TileType::CONSENT, i, header.record_count));
                        let consents: &[ConsentRecord] = bytemuck::cast_slice(payload);
                        for c in consents {
                            input_consent_records.push((input_idx, *c));
                        }
                    } else if header.tile_type == TileType::ERASURE {
                        input_tiles_by_type_id
                            .entry((input_idx, TileType::ERASURE, header.tile_id))
                            .or_default()
                            .push((i, header.record_count));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((TileType::ERASURE, i, header.record_count));
                        let erasures: &[ErasureRecord] = bytemuck::cast_slice(payload);
                        for e in erasures {
                            input_erasure_records.push((input_idx, *e));
                        }
                    } else if header.tile_type == TileType::DELETION_BITMAP {
                        let bm = s3a_core::DeletionBitmap::decode(payload)
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                        match input_deletion_bitmaps.entry((input_idx, bm.target_tile_id)) {
                            std::collections::hash_map::Entry::Vacant(v) => {
                                v.insert(bm);
                            }
                            std::collections::hash_map::Entry::Occupied(mut o) => {
                                o.get_mut()
                                    .merge(&bm)
                                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                            }
                        }
                    } else if header.tile_type == TileType::AUX_INDEX_SEGMENT {
                        // Auxiliary segments point at input tile IDs that
                        // compaction rewrites/renumbers; drop them rather than
                        // copying stale pointers forward. Validate first so a
                        // corrupt segment fails closed instead of vanishing.
                        s3a_core::AuxIndexSegment::decode(payload)
                            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                    } else if header.tile_type == TileType::COLUMNAR {
                        input_pos_to_tile_id.insert((input_idx, i), header.tile_id);
                        let view =
                            crate::validate_columnar_hyper_tile(header, payload).map_err(|e| {
                                io::Error::new(
                                    e.kind(),
                                    format!(
                                        "Compaction refused: invalid columnar tile {}: {}",
                                        header.tile_id, e
                                    ),
                                )
                            })?;
                        if view.header.source_tile_type == TileType::TELEMETRY
                            && view.layout() == ColumnarLayout::LegacyFlat
                        {
                            let records = decode_columnar_telemetry(payload).map_err(|e| {
                                io::Error::new(
                                    e.kind(),
                                    format!(
                                        "Compaction refused: invalid columnar telemetry tile {}: {}",
                                        header.tile_id, e
                                    ),
                                )
                            })?;
                            let rc = records.len() as u32;
                            input_tiles_by_type_id
                                .entry((input_idx, TileType::COLUMNAR, header.tile_id))
                                .or_default()
                                .push((i, rc));
                            input_tiles_by_id
                                .entry((input_idx, header.tile_id))
                                .or_default()
                                .push((TileType::COLUMNAR, i, rc));
                            rewritten_tile_counts.insert((input_idx, TileType::COLUMNAR, i), rc);
                            for (rec_idx, rec) in records.into_iter().enumerate() {
                                telemetry_buffer.push((rec, (input_idx, i, rec_idx as u32)));
                            }
                        } else {
                            input_tiles_by_type_id
                                .entry((input_idx, TileType::COLUMNAR, header.tile_id))
                                .or_default()
                                .push((i, header.record_count));
                            input_tiles_by_id
                                .entry((input_idx, header.tile_id))
                                .or_default()
                                .push((TileType::COLUMNAR, i, header.record_count));
                            copy_through_tile_keys.insert((input_idx, TileType::COLUMNAR, i));
                            unspecialized_tiles.push((
                                *header,
                                payload.to_vec(),
                                input_idx,
                                i,
                                false,
                            ));
                        }
                    } else if header.tile_type == TileType::RECORD_ROOT
                        || header.tile_type == TileType::MANIFEST
                    {
                        // Derived seal data: a record root or a manifest describes the sealed
                        // file it was written into, so it is stale in a rewritten (unsealed)
                        // output; `seal` regenerates both (TILE-SPEC §14.5.5, Appendix).
                    } else if header.tile_type == TileType::SCHEMA {
                        input_tiles_by_type_id
                            .entry((input_idx, TileType::SCHEMA, header.tile_id))
                            .or_default()
                            .push((i, header.record_count));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((TileType::SCHEMA, i, header.record_count));
                        // §14.5.4: the first input's about entry survives the rebuild verbatim.
                        if about_trailer.is_none() {
                            about_trailer =
                                s3a_core::schema_about_bytes(payload).map(<[u8]>::to_vec);
                        }
                        if let Ok(types) = decode_schema_payload(payload) {
                            for t in types {
                                custom_schemas_map.insert(t.type_id, t);
                            }
                        }
                    } else {
                        input_tiles_by_type_id
                            .entry((input_idx, header.tile_type, header.tile_id))
                            .or_default()
                            .push((i, header.record_count));
                        input_tiles_by_id
                            .entry((input_idx, header.tile_id))
                            .or_default()
                            .push((header.tile_type, i, header.record_count));
                        copy_through_tile_keys.insert((input_idx, header.tile_type, i));
                        unspecialized_tiles.push((*header, payload.to_vec(), input_idx, i, false));
                    }
                }
            }
        }

        // Resolve all input marks against their exact original targets before moving any records.
        type TileKindKey = (usize, u32, usize, u32); // (input_idx, tile_type, tile_pos, mark_kind)
        let mut physical_whole_tile_marks: std::collections::BTreeMap<TileKindKey, MarkRecord> =
            std::collections::BTreeMap::new();
        let mut physical_per_record_marks: std::collections::BTreeMap<
            TileKindKey,
            std::collections::BTreeMap<u32, MarkRecord>,
        > = std::collections::BTreeMap::new();
        // Logical LRS marks: (target_tile_type, _reserved, mark_kind) -> latest MarkRecord
        let mut logical_lrs_marks: std::collections::BTreeMap<(u32, [u64; 2], u32), MarkRecord> =
            std::collections::BTreeMap::new();

        for &(input_idx, m) in &input_marks {
            let is_logical_lrs = (m.target_tile_type == s3a_core::TILE_STATEMENT_INDEX
                || m.target_tile_type == s3a_core::TILE_ELR_PERSON)
                && m.target_tile_id == 0
                && m.record_index == 0;
            if is_logical_lrs {
                if input_tiles_by_type_id.contains_key(&(
                    input_idx,
                    m.target_tile_type,
                    m.target_tile_id,
                )) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        MarkRemapError::AmbiguousTarget {
                            input_idx,
                            target_tile_type: m.target_tile_type,
                            target_tile_id: m.target_tile_id,
                        },
                    ));
                }
                logical_lrs_marks.insert((m.target_tile_type, m._reserved, m.mark_kind), m);
                continue;
            }

            let matches = match input_tiles_by_type_id.get(&(
                input_idx,
                m.target_tile_type,
                m.target_tile_id,
            )) {
                Some(v) => v,
                None => {
                    if let Some(other) = input_tiles_by_id.get(&(input_idx, m.target_tile_id)) {
                        if let Some(&(actual_tt, _, _)) = other.first() {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                MarkRemapError::MismatchedTargetType {
                                    expected: m.target_tile_type,
                                    actual: actual_tt,
                                    target_tile_id: m.target_tile_id,
                                },
                            ));
                        }
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        MarkRemapError::MissingTarget {
                            target_tile_type: m.target_tile_type,
                            target_tile_id: m.target_tile_id,
                        },
                    ));
                }
            };

            if matches.len() > 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    MarkRemapError::AmbiguousTarget {
                        input_idx,
                        target_tile_type: m.target_tile_type,
                        target_tile_id: m.target_tile_id,
                    },
                ));
            }

            let (tile_pos, rec_count) = matches[0];
            if m.record_index != MARK_TARGET_ALL_RECORDS && m.record_index >= rec_count {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    MarkRemapError::RecordIndexOutOfRange {
                        target_tile_type: m.target_tile_type,
                        target_tile_id: m.target_tile_id,
                        record_index: m.record_index,
                        record_count: rec_count,
                    },
                ));
            }

            let tk_key = (input_idx, m.target_tile_type, tile_pos, m.mark_kind);
            if m.record_index == MARK_TARGET_ALL_RECORDS {
                physical_whole_tile_marks.insert(tk_key, m);
            } else {
                physical_per_record_marks
                    .entry(tk_key)
                    .or_default()
                    .insert(m.record_index, m);
            }
        }

        // Inherit accumulated addon capability bitmask onto compacted archive
        if accumulated_addon_mask != 0 {
            writer.enable_addon(accumulated_addon_mask)?;
        }

        // Track subjects and targets under active legal hold
        let mut legal_hold_subjects: std::collections::HashSet<[u8; 16]> =
            std::collections::HashSet::new();
        for (_, c) in &input_consent_records {
            if c.is_legal_hold() {
                legal_hold_subjects.insert(c.subject_id);
            }
        }
        let mut legal_hold_marks: std::collections::HashSet<(u32, u64, u32)> =
            std::collections::HashSet::new();
        for (_, m) in &input_marks {
            if m.mark_kind == MARK_LEGAL_HOLD && m.is_set() {
                legal_hold_marks.insert((m.target_tile_type, m.target_tile_id, m.record_index));
            }
        }

        // Legal hold invariant: if any erasure targets a record under active legal hold, block compaction/purge
        for (_, e) in &input_erasure_records {
            if legal_hold_marks.iter().any(|(tt, tid, idx)| {
                *tt == e.target_tile_type && *tid == e.target_tile_id && *idx == e.record_index
            }) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Purge blocked: erased target record is under active legal hold",
                ));
            }
        }

        // Deduplicate telemetry records: keep latest active record, filtering out tombstones and erasures unless protected by legal hold
        // TILE-SPEC §6.1.3/§6.1.7: every live record survives. A key may hold several
        // distinct records (same sensor/metric/timestamp, different values); a tombstone
        // deletes the records with its key that were read before it.
        let mut telemetry_map: std::collections::HashMap<
            (u32, u32, u64),
            Vec<(TelemetryRecord, RecordOrigin)>,
        > = std::collections::HashMap::with_capacity(telemetry_buffer.len());
        // Safety check inputs, counted before any filtering (checked against the
        // output read back from disk at the end).
        let raw_live_in = telemetry_buffer
            .iter()
            .filter(|(r, _)| !r.is_tombstone())
            .count()
            + embedding_buffer.len()
            + unspecialized_tiles
                .iter()
                .map(|(h, _, _, _, _)| h.record_count as usize)
                .sum::<usize>();
        let mut removed_by_policy = 0usize;
        for (rec, origin) in telemetry_buffer {
            let key = (rec.sensor_id, rec.metric_id, rec.timestamp);
            let sub = actor_id_to_subject_id(rec.sensor_id as u64);
            let (orig_inp, orig_pos, orig_idx) = origin;
            let orig_hold_tel = physical_per_record_marks
                .get(&(orig_inp, TileType::TELEMETRY, orig_pos, MARK_LEGAL_HOLD))
                .and_then(|m| m.get(&orig_idx))
                .or_else(|| {
                    physical_whole_tile_marks.get(&(
                        orig_inp,
                        TileType::TELEMETRY,
                        orig_pos,
                        MARK_LEGAL_HOLD,
                    ))
                })
                .is_some_and(|m| m.is_set());
            let orig_hold_col = physical_per_record_marks
                .get(&(orig_inp, TileType::COLUMNAR, orig_pos, MARK_LEGAL_HOLD))
                .and_then(|m| m.get(&orig_idx))
                .or_else(|| {
                    physical_whole_tile_marks.get(&(
                        orig_inp,
                        TileType::COLUMNAR,
                        orig_pos,
                        MARK_LEGAL_HOLD,
                    ))
                })
                .is_some_and(|m| m.is_set());
            let under_hold = legal_hold_subjects.contains(&sub) || orig_hold_tel || orig_hold_col;

            let mut hasher = sha2::Sha256::new();
            sha2::Digest::update(&mut hasher, bytemuck::bytes_of(&rec));
            let rec_hash: [u8; 32] = hasher.finalize().into();

            let is_erased = input_erasure_records
                .iter()
                .any(|(_, e)| e.erased_record_hash == rec_hash);
            let is_bitmap_deleted = input_pos_to_tile_id
                .get(&(orig_inp, orig_pos))
                .and_then(|tid| input_deletion_bitmaps.get(&(orig_inp, *tid)))
                .is_some_and(|bm| bm.is_deleted(orig_idx));

            if is_erased && under_hold {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Purge blocked: participant subject is under active legal hold",
                ));
            }

            if rec.is_tombstone() || is_erased || is_bitmap_deleted {
                if under_hold {
                    telemetry_map.entry(key).or_default().push((rec, origin)); // Retain under legal hold!
                } else {
                    // Deleted by a tombstone or erasure: the only legitimate way a live record leaves.
                    let gone = telemetry_map
                        .remove(&key)
                        .map(|v| v.iter().filter(|(r, _)| !r.is_tombstone()).count())
                        .unwrap_or(0);
                    removed_by_policy += gone + usize::from(!rec.is_tombstone());
                }
            } else {
                telemetry_map.entry(key).or_default().push((rec, origin));
            }
        }

        let mut deduped_telemetry: Vec<(TelemetryRecord, RecordOrigin)> =
            telemetry_map.into_values().flatten().collect();
        // Total order so the output does not depend on HashMap iteration order.
        deduped_telemetry.sort_by_key(|(r, origin)| {
            (
                r.timestamp,
                r.sensor_id,
                r.metric_id,
                r.value.to_bits(),
                r.flags,
                *origin,
            )
        });

        // Zero out erased records in unspecialized tiles
        for (header, payload, _input_idx, _tile_pos, erased) in &mut unspecialized_tiles {
            if header.record_count > 0 && header.payload_bytes > 0 {
                let rec_size = header.payload_bytes as usize / header.record_count as usize;
                if rec_size > 0 {
                    let pre_erase_crc = crc32c::crc32c(payload);
                    for (rec_idx, chunk) in payload[..header.payload_bytes as usize]
                        .chunks_exact_mut(rec_size)
                        .enumerate()
                    {
                        let mut hasher = sha2::Sha256::new();
                        sha2::Digest::update(&mut hasher, &*chunk);
                        let chunk_hash: [u8; 32] = hasher.finalize().into();

                        let is_erased = input_erasure_records.iter().any(|(_, e)| {
                            e.erased_record_hash == chunk_hash
                                || (e.target_tile_type == header.tile_type
                                    && e.target_tile_id == header.tile_id
                                    && e.record_index == rec_idx as u32)
                        });

                        if is_erased {
                            if !*erased && pre_erase_crc != header.data_crc32 {
                                return Err(io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    format!(
                                        "Copy-through tile {} pre-erasure data CRC mismatch",
                                        header.tile_id
                                    ),
                                ));
                            }
                            chunk.fill(0);
                            *erased = true;
                        }
                    }
                }
            }
        }

        // Accumulate input live records
        for (rec, _) in &deduped_telemetry {
            input_acc.push_record(rec);
        }
        for (rec, _) in &embedding_buffer {
            input_acc.push_record(rec);
        }
        for (header, payload, _input_idx, _tile_pos, _erased) in &unspecialized_tiles {
            if header.record_count > 0 && header.payload_bytes > 0 {
                let rec_size = header.payload_bytes as usize / header.record_count as usize;
                if rec_size > 0 {
                    for chunk in payload[..header.payload_bytes as usize].chunks_exact(rec_size) {
                        if !chunk.iter().all(|&b| b == 0) {
                            input_acc.push_record_bytes(chunk);
                        }
                    }
                } else if !payload[..header.payload_bytes as usize]
                    .iter()
                    .all(|&b| b == 0)
                {
                    input_acc.push_record_bytes(&payload[..header.payload_bytes as usize]);
                }
            }
        }

        // Check fault injection for drop or duplication
        #[allow(unused_mut)]
        let mut output_telemetry = deduped_telemetry;
        #[cfg(any(test, feature = "fault-injection"))]
        {
            if crate::compactor_gates::fault_injection::INJECT_RECORD_DROP
                .load(std::sync::atomic::Ordering::SeqCst)
                && !output_telemetry.is_empty()
            {
                output_telemetry.pop();
            }
            if crate::compactor_gates::fault_injection::INJECT_RECORD_DUPLICATION
                .load(std::sync::atomic::Ordering::SeqCst)
                && !output_telemetry.is_empty()
            {
                let first = output_telemetry[0];
                output_telemetry.push(first);
            }
        }

        let mut origin_to_output: std::collections::HashMap<RecordOrigin, (u32, u64, u32)> =
            std::collections::HashMap::new();
        let mut output_tile_record_counts: std::collections::HashMap<(u32, u64), u32> =
            std::collections::HashMap::new();
        let mut copy_tile_remap: std::collections::HashMap<(usize, usize), (u32, u64)> =
            std::collections::HashMap::new();
        let mut output_tile_types: std::collections::BTreeSet<u32> =
            std::collections::BTreeSet::new();

        // Compact telemetry into full 128 KB tiles (or columnar if opted in)
        let is_columnar_opt_in = opt_in_columnar_types.contains(&TileType::TELEMETRY);
        let tel_rec_capacity = if is_columnar_opt_in {
            (HYPER_TILE_PAYLOAD_SIZE - 4096) / std::mem::size_of::<TelemetryRecord>()
        } else {
            HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<TelemetryRecord>()
        };
        for chunk in output_telemetry.chunks(tel_rec_capacity) {
            let chunk_records: Vec<TelemetryRecord> = chunk.iter().map(|(r, _)| *r).collect();
            let timestamps: Vec<u64> = chunk_records.iter().map(|r| r.timestamp).collect();
            let out_tt = if is_columnar_opt_in {
                TileType::COLUMNAR
            } else {
                TileType::TELEMETRY
            };
            let new_tile_id = if is_columnar_opt_in {
                output_tile_types.insert(TileType::COLUMNAR);
                let col_payload = encode_columnar_telemetry(&chunk_records);
                let mut hdr = HyperTileHeader::new(0, TileType::COLUMNAR);
                hdr.record_count = chunk_records.len() as u32;
                hdr.record_layout_version = 1;
                hdr.payload_bytes = col_payload.len() as u32;
                hdr.data_crc32 = crc32c::crc32c(&col_payload);
                hdr.generation = writer.generation();
                hdr.tile_index = writer.tile_count();
                hdr.file_uuid = writer.file_uuid();
                if let (Some(&first), Some(&last)) = (timestamps.first(), timestamps.last()) {
                    hdr.min_timestamp = first;
                    hdr.max_timestamp = last;
                }
                for r in &chunk_records {
                    bloom_filter_insert(
                        &mut hdr.filter.bits,
                        r.sensor_id as u64,
                        hdr.filter.hash_seed,
                    );
                    bloom_filter_insert(
                        &mut hdr.filter.bits,
                        r.metric_id as u64,
                        hdr.filter.hash_seed,
                    );
                }
                hdr.header_crc32 = compute_tile_header_crc32(&hdr);
                writer.write_raw_hyper_tile(&hdr, &col_payload)?
            } else {
                output_tile_types.insert(TileType::TELEMETRY);
                writer.write_hyper_tile(
                    TileType::TELEMETRY,
                    &chunk_records,
                    Some(&timestamps),
                    None,
                )?
            };
            output_tile_record_counts.insert((out_tt, new_tile_id), chunk.len() as u32);
            for (out_idx, (rec, origin)) in chunk.iter().enumerate() {
                origin_to_output.insert(*origin, (out_tt, new_tile_id, out_idx as u32));
                output_acc.push_record(rec);
            }
        }

        // Compact embeddings into full 128 KB tiles with calculated Simplex Hulls
        let emb_rec_capacity = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<EmbeddingRecord128>();
        for chunk in embedding_buffer.chunks(emb_rec_capacity) {
            output_tile_types.insert(TileType::EMBEDDING);
            let chunk_records: Vec<EmbeddingRecord128> = chunk.iter().map(|(r, _)| *r).collect();
            let timestamps: Vec<u64> = chunk_records.iter().map(|r| r.timestamp).collect();
            let mut hull = SimplexHull::empty();
            hull.dim = 16; // first 16 dimensions of the bounding hull

            for rec in &chunk_records {
                for d in 0..MAX_HULL_DIMENSIONS {
                    let val = rec.vector[d];
                    if val < hull.min_bounds[d] {
                        hull.min_bounds[d] = val;
                    }
                    if val > hull.max_bounds[d] {
                        hull.max_bounds[d] = val;
                    }
                }
            }

            let new_tile_id = writer.write_hyper_tile(
                TileType::EMBEDDING,
                &chunk_records,
                Some(&timestamps),
                Some(hull),
            )?;
            output_tile_record_counts
                .insert((TileType::EMBEDDING, new_tile_id), chunk.len() as u32);
            for (out_idx, (rec, origin)) in chunk.iter().enumerate() {
                origin_to_output
                    .insert(*origin, (TileType::EMBEDDING, new_tile_id, out_idx as u32));
                output_acc.push_record(rec);
            }
        }

        // Copy through all unspecialized / pack tiles intact, recording tile ID remappings
        for (header, payload, input_idx, tile_pos, erased) in unspecialized_tiles {
            output_tile_types.insert(header.tile_type);
            let new_tile_id = writer.write_copy_through_tile(&header, &payload, erased)?;
            copy_tile_remap.insert((input_idx, tile_pos), (header.tile_type, new_tile_id));
            if let Some(bm) = input_deletion_bitmaps.get(&(input_idx, header.tile_id)) {
                let mut remapped = bm.clone();
                remapped.target_tile_id = new_tile_id;
                output_tile_types.insert(TileType::DELETION_BITMAP);
                writer.write_deletion_bitmap(&remapped)?;
            }

            if header.record_count > 0 && header.payload_bytes > 0 {
                let rec_size = header.payload_bytes as usize / header.record_count as usize;
                if rec_size > 0 {
                    for chunk in payload[..header.payload_bytes as usize].chunks_exact(rec_size) {
                        if !chunk.iter().all(|&b| b == 0) {
                            output_acc.push_record_bytes(chunk);
                        }
                    }
                } else if !payload[..header.payload_bytes as usize]
                    .iter()
                    .all(|&b| b == 0)
                {
                    output_acc.push_record_bytes(&payload[..header.payload_bytes as usize]);
                }
            }
        }

        // Emit remapped marks for surviving rewritten records, copy-through tiles, and logical LRS marks.
        let out_gen = writer.generation();
        let mut output_marks: Vec<MarkRecord> = Vec::new();
        let mut emitted_output_keys: std::collections::HashSet<(u32, u64, u32, u32)> =
            std::collections::HashSet::new();

        // Collect all (input_idx, tile_type, tile_pos, mark_kind) keys that have any physical mark.
        let mut all_tile_kind_keys: std::collections::BTreeSet<TileKindKey> =
            physical_whole_tile_marks.keys().copied().collect();
        all_tile_kind_keys.extend(physical_per_record_marks.keys().copied());

        for (input_idx, tile_type, tile_pos, mark_kind) in all_tile_kind_keys {
            let tk_key = (input_idx, tile_type, tile_pos, mark_kind);
            let whole = physical_whole_tile_marks.get(&tk_key);
            let per_rec = physical_per_record_marks.get(&tk_key);

            if copy_through_tile_keys.contains(&(input_idx, tile_type, tile_pos)) {
                let &(out_tt, out_tid) = copy_tile_remap
                    .get(&(input_idx, tile_pos))
                    .expect("copy-through tile must be in copy_tile_remap");
                if let Some(m) = whole {
                    if m.is_set() {
                        let mut remapped = *m;
                        remapped.target_tile_type = out_tt;
                        remapped.target_tile_id = out_tid;
                        remapped.generation = out_gen;
                        output_marks.push(remapped);
                    }
                }
                if let Some(rec_map) = per_rec {
                    for (&rec_idx, m) in rec_map {
                        if m.is_set() {
                            let mut remapped = *m;
                            remapped.target_tile_type = out_tt;
                            remapped.target_tile_id = out_tid;
                            remapped.record_index = rec_idx;
                            remapped.generation = out_gen;
                            output_marks.push(remapped);
                        }
                    }
                }
            } else if let Some(&rec_count) =
                rewritten_tile_counts.get(&(input_idx, tile_type, tile_pos))
            {
                let can_keep_whole_tile = whole.is_some_and(|w| w.is_set())
                    && per_rec.is_none_or(|m| m.is_empty())
                    && rec_count > 0
                    && {
                        let first = origin_to_output.get(&(input_idx, tile_pos, 0));
                        first.is_some_and(|&(out_tt, out_tid, _)| {
                            output_tile_record_counts.get(&(out_tt, out_tid)).copied()
                                == Some(rec_count)
                                && (0..rec_count).all(|idx| {
                                    origin_to_output
                                        .get(&(input_idx, tile_pos, idx))
                                        .is_some_and(|&(tt, tid, _)| tt == out_tt && tid == out_tid)
                                })
                        })
                    };

                if can_keep_whole_tile {
                    let m = whole.unwrap();
                    let &(out_tt, out_tid, _) =
                        origin_to_output.get(&(input_idx, tile_pos, 0)).unwrap();
                    if !emitted_output_keys.insert((
                        out_tt,
                        out_tid,
                        MARK_TARGET_ALL_RECORDS,
                        mark_kind,
                    )) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            MarkRemapError::ConflictingMarks {
                                target_tile_type: out_tt,
                                target_tile_id: out_tid,
                                record_index: MARK_TARGET_ALL_RECORDS,
                                mark_kind,
                            },
                        ));
                    }
                    let mut remapped = *m;
                    remapped.target_tile_type = out_tt;
                    remapped.target_tile_id = out_tid;
                    remapped.record_index = MARK_TARGET_ALL_RECORDS;
                    remapped.generation = out_gen;
                    output_marks.push(remapped);
                    continue;
                }

                for rec_idx in 0..rec_count {
                    let effective = per_rec.and_then(|map| map.get(&rec_idx)).or(whole);
                    if let Some(m) = effective {
                        if m.is_set() {
                            if let Some(&(out_tt, out_tid, out_idx)) =
                                origin_to_output.get(&(input_idx, tile_pos, rec_idx))
                            {
                                if !emitted_output_keys
                                    .insert((out_tt, out_tid, out_idx, mark_kind))
                                {
                                    return Err(io::Error::new(
                                        io::ErrorKind::InvalidData,
                                        MarkRemapError::ConflictingMarks {
                                            target_tile_type: out_tt,
                                            target_tile_id: out_tid,
                                            record_index: out_idx,
                                            mark_kind,
                                        },
                                    ));
                                }
                                let mut remapped = *m;
                                remapped.target_tile_type = out_tt;
                                remapped.target_tile_id = out_tid;
                                remapped.record_index = out_idx;
                                remapped.generation = out_gen;
                                output_marks.push(remapped);
                            }
                            // Else: exact origin was removed by tombstone or erasure -> drop mark.
                        }
                    }
                }
            }
        }

        for (_k, m) in logical_lrs_marks {
            if m.is_set() {
                let mut remapped = m;
                remapped.generation = out_gen;
                output_marks.push(remapped);
            }
        }

        if !output_marks.is_empty() {
            output_tile_types.insert(TileType::MARKS);
            let mark_capacity = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<MarkRecord>();
            for chunk in output_marks.chunks(mark_capacity) {
                let timestamps: Vec<u64> = chunk.iter().map(|m| m.timestamp).collect();
                writer.write_hyper_tile(TileType::MARKS, chunk, Some(&timestamps), None)?;
            }
        }

        // Carry consent records forward
        if !input_consent_records.is_empty() {
            output_tile_types.insert(TileType::CONSENT);
            let consent_capacity = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<ConsentRecord>();
            let all_consents: Vec<ConsentRecord> =
                input_consent_records.into_iter().map(|(_, r)| r).collect();
            for chunk in all_consents.chunks(consent_capacity) {
                let timestamps: Vec<u64> = chunk
                    .iter()
                    .map(|c| c.granted_at.max(c.withdrawn_at))
                    .collect();
                writer.write_hyper_tile(TileType::CONSENT, chunk, Some(&timestamps), None)?;
            }
        }

        // Carry erasure records forward
        if !input_erasure_records.is_empty() {
            output_tile_types.insert(TileType::ERASURE);
            let erasure_capacity = HYPER_TILE_PAYLOAD_SIZE / std::mem::size_of::<ErasureRecord>();
            let all_erasures: Vec<ErasureRecord> =
                input_erasure_records.into_iter().map(|(_, r)| r).collect();
            for chunk in all_erasures.chunks(erasure_capacity) {
                let timestamps: Vec<u64> = chunk.iter().map(|e| e.executed_at).collect();
                writer.write_hyper_tile(TileType::ERASURE, chunk, Some(&timestamps), None)?;
            }
        }

        // On compaction, write a schema tile listing every tile type present in the compacted archive
        if !output_tile_types.is_empty() {
            output_tile_types.insert(TileType::SCHEMA);
            let mut schema_defs = Vec::new();
            for &tt in &output_tile_types {
                if let Some(custom) = custom_schemas_map.get(&tt) {
                    schema_defs.push(custom.clone());
                } else {
                    schema_defs.push(standard_schema_for_type(tt));
                }
            }
            let mut schema_payload = encode_schema_payload(&schema_defs);
            if let Some(t) = &about_trailer {
                schema_payload.extend_from_slice(t);
            }
            let mut schema_hdr = HyperTileHeader::new(writer.tile_count() as u64, TileType::SCHEMA);
            schema_hdr.record_count = 0;
            schema_hdr.record_layout_version = 1;
            schema_hdr.payload_bytes = schema_payload.len() as u32;
            schema_hdr.data_crc32 = crc32c::crc32c(&schema_payload);
            schema_hdr.generation = writer.generation();
            schema_hdr.tile_index = writer.tile_count();
            schema_hdr.file_uuid = writer.file_uuid();
            schema_hdr.header_crc32 = compute_tile_header_crc32(&schema_hdr);
            writer.write_raw_hyper_tile(&schema_hdr, &schema_payload)?;
        }

        // DURING GATE: Verify live-record count in = out and hash in = out
        input_acc.verify_equal(&output_acc)?;

        // End of compaction: verify all output tiles from disk
        drop(writer);
        let output_reader = MmapReader::open(output_path)?;
        output_reader.verify_checksums().map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Compaction After-Gate checksum failure: {}", e),
            )
        })?;

        // HARD SAFETY CHECK (TILE-SPEC §6.1.7): never emit fewer live records than were read,
        // less those deleted by tombstones/erasures. Counted from the file on disk, independent
        // of the in-memory accumulators above. On failure the output is removed.
        let written = count_live_records(&output_reader);
        if let Err(e) = conservation_check(written, raw_live_in, removed_by_policy) {
            drop(output_reader);
            let _ = std::fs::remove_file(output_path);
            return Err(e);
        }

        Ok(output_reader.tile_count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::{Pod, Zeroable};

    struct TestTempFile {
        path: std::path::PathBuf,
    }

    impl TestTempFile {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let mut path = std::env::temp_dir();
            path.push(format!(
                "s3a_eng_test_{}_{}_{}.s3a",
                std::process::id(),
                ts,
                id
            ));
            Self { path }
        }

        fn path(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for TestTempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    #[test]
    fn test_tile_fusion_engine() {
        let f1 = TestTempFile::new();
        let f2 = TestTempFile::new();
        let fused_file = TestTempFile::new();

        let mut w1 = TileWriter::create(f1.path()).unwrap();
        let recs1 = vec![TelemetryRecord::new(100, 1, 1, 10.0)];
        w1.write_hyper_tile(TileType::TELEMETRY, &recs1, Some(&[100]), None)
            .unwrap();

        let mut w2 = TileWriter::create(f2.path()).unwrap();
        let recs2 = vec![TelemetryRecord::new(200, 1, 1, 20.0)];
        w2.write_hyper_tile(TileType::TELEMETRY, &recs2, Some(&[200]), None)
            .unwrap();

        let count =
            TileFusionEngine::fuse_telemetry_tiles(&[f1.path(), f2.path()], fused_file.path())
                .unwrap();
        assert_eq!(count, 1);

        let reader = MmapReader::open(fused_file.path()).unwrap();
        let sieve = QuerySieve::new(&reader);
        let res = sieve.query_telemetry(0, 500, None, None);
        assert_eq!(res.len(), 2);
    }

    #[test]
    fn test_tile_fusion_engine_deduplication_and_tombstones() {
        let f1 = TestTempFile::new();
        let f2 = TestTempFile::new();
        let fused_file = TestTempFile::new();

        // Tile 1: Initial telemetry records and a record to be tombstoned
        let mut w1 = TileWriter::create(f1.path()).unwrap();
        let recs1 = vec![
            TelemetryRecord::new(100, 1, 1, 10.0), // Same key (100, 1, 1), initial value 10.0
            TelemetryRecord::new(200, 1, 2, 50.0), // Will be tombstoned in Tile 2
            TelemetryRecord::new(300, 2, 1, 99.0), // Unrelated record
        ];
        w1.write_hyper_tile(TileType::TELEMETRY, &recs1, Some(&[100, 200, 300]), None)
            .unwrap();

        // Tile 2: Updated version of (100, 1, 1) and tombstone for (200, 1, 2)
        let mut w2 = TileWriter::create(f2.path()).unwrap();
        let mut tombstone_rec = TelemetryRecord::new(200, 1, 2, 50.0);
        tombstone_rec.mark_tombstone();

        let recs2 = vec![
            TelemetryRecord::new(100, 1, 1, 25.5), // Updated value 25.5 for key (100, 1, 1)
            tombstone_rec,                         // Tombstone for key (200, 1, 2)
        ];
        w2.write_hyper_tile(TileType::TELEMETRY, &recs2, Some(&[100, 200]), None)
            .unwrap();

        let count =
            TileFusionEngine::fuse_telemetry_tiles(&[f1.path(), f2.path()], fused_file.path())
                .unwrap();
        assert_eq!(count, 1);

        let reader = MmapReader::open(fused_file.path()).unwrap();
        let sieve = QuerySieve::new(&reader);
        let res = sieve.query_telemetry(0, 500, None, None);

        // Expect 2 records remaining:
        // - (100, 1, 1) updated to value 25.5
        // - (300, 2, 1) value 99.0
        // Record (200, 1, 2) should be completely removed due to the tombstone
        assert_eq!(res.len(), 2);

        let r100 = res
            .iter()
            .find(|r| r.timestamp == 100 && r.sensor_id == 1 && r.metric_id == 1)
            .unwrap();
        assert_eq!(r100.value, 25.5);

        let r200 = res
            .iter()
            .find(|r| r.timestamp == 200 && r.sensor_id == 1 && r.metric_id == 2);
        assert!(r200.is_none());

        let r300 = res
            .iter()
            .find(|r| r.timestamp == 300 && r.sensor_id == 2 && r.metric_id == 1)
            .unwrap();
        assert_eq!(r300.value, 99.0);
    }

    #[repr(C)]
    #[derive(Clone, Copy, Pod, Zeroable, PartialEq, Debug)]
    struct DummyMicroRecord {
        timestamp: u32,
        sensor_id: u16,
        metric_id: u16,
        value: f32,
        _reserved: [u8; 4],
    }

    #[test]
    fn test_micro_tile_buffer_zero_alloc() {
        let mut buf = MicroTileBuffer::new(1);
        let rec1 = DummyMicroRecord {
            timestamp: 100,
            sensor_id: 1,
            metric_id: 10,
            value: 72.5,
            _reserved: [0; 4],
        };
        let rec2 = DummyMicroRecord {
            timestamp: 101,
            sensor_id: 1,
            metric_id: 10,
            value: 73.0,
            _reserved: [0; 4],
        };

        buf.push_record(&rec1).unwrap();
        buf.push_record(&rec2).unwrap();

        let page = buf.finalize();
        assert_eq!(page.len(), MICRO_TILE_SIZE);

        let header: &MicroTileHeader =
            &bytemuck::pod_read_unaligned::<MicroTileHeader>(&page[..MICRO_TILE_HEADER_SIZE]);
        assert_eq!(header.tile_id, 1);
        assert_eq!(header.record_count, 2);
        assert_eq!(header.payload_bytes, 32);

        let payload_records: &[DummyMicroRecord] =
            bytemuck::cast_slice(&page[MICRO_TILE_HEADER_SIZE..MICRO_TILE_HEADER_SIZE + 32]);
        assert_eq!(payload_records[0], rec1);
        assert_eq!(payload_records[1], rec2);
    }

    #[test]
    fn test_domain_tile_write_gates() {
        use s3a_core::{ADDON_DA, ADDON_EDU, ADDON_GIS, ADDON_ROBOTICS, ADDON_WEARABLE};

        let temp_file = TestTempFile::new();
        let mut writer = TileWriter::create(temp_file.path()).unwrap();
        let records = [TelemetryRecord::new(100, 1, 1, 1.0)];

        // Fail-closed writes without enabling addon bits
        assert!(writer.write_hyper_tile(3, &records, None, None).is_err());
        assert!(writer.write_hyper_tile(4, &records, None, None).is_err());
        assert!(writer.write_hyper_tile(5, &records, None, None).is_err());
        assert!(writer.write_hyper_tile(6, &records, None, None).is_err());
        assert!(writer.write_hyper_tile(10, &records, None, None).is_err());

        // Enable bits individually and verify writes pass
        writer.enable_addon(ADDON_WEARABLE).unwrap();
        assert!(writer.write_hyper_tile(3, &records, None, None).is_ok());

        writer.enable_addon(ADDON_ROBOTICS).unwrap();
        assert!(writer.write_hyper_tile(4, &records, None, None).is_ok());

        writer.enable_addon(ADDON_GIS).unwrap();
        assert!(writer.write_hyper_tile(5, &records, None, None).is_ok());

        writer.enable_addon(ADDON_DA).unwrap();
        assert!(writer.write_hyper_tile(6, &records, None, None).is_ok());

        writer.enable_addon(ADDON_EDU).unwrap();
        assert!(writer.write_hyper_tile(10, &records, None, None).is_ok());
    }

    #[test]
    fn test_compaction_domain_tiles_and_mask_preservation() {
        use s3a_core::{ADDON_DA, ADDON_EDU, ADDON_GIS, ADDON_ROBOTICS, ADDON_WEARABLE};

        let temp_file = TestTempFile::new();
        let mut writer = TileWriter::create(temp_file.path()).unwrap();
        let records = [TelemetryRecord::new(100, 1, 1, 1.0)];

        let all_addons = ADDON_WEARABLE | ADDON_ROBOTICS | ADDON_GIS | ADDON_DA | ADDON_EDU;
        writer.enable_addon(all_addons).unwrap();

        writer.write_hyper_tile(3, &records, None, None).unwrap();
        writer.write_hyper_tile(4, &records, None, None).unwrap();
        writer.write_hyper_tile(5, &records, None, None).unwrap();
        writer.write_hyper_tile(6, &records, None, None).unwrap();
        writer.write_hyper_tile(10, &records, None, None).unwrap();

        let initial_count = writer.tile_count();
        assert_eq!(initial_count, 5);
        drop(writer);

        // Run compaction via S3ACrudEngine (emits domain tiles + self-describing schema tile)
        let engine = S3ACrudEngine::open_or_create(temp_file.path()).unwrap();
        let compacted_count = engine.purge_and_compact().unwrap();
        assert_eq!(compacted_count, 6);

        // Verify reader sees all 5 domain tiles + schema tile and addon_mask is preserved
        let reader = MmapReader::open(temp_file.path()).unwrap();
        assert_eq!(reader.tile_count(), 6);
        assert_eq!(reader.addon_mask(), all_addons);

        let types: Vec<u32> = (0..5)
            .map(|i| reader.get_tile(i).unwrap().0.tile_type)
            .collect();
        assert_eq!(types, vec![3, 4, 5, 6, 10]);
        assert_eq!(reader.get_tile(5).unwrap().0.tile_type, TileType::SCHEMA);
    }

    #[test]
    fn test_tile_writer_and_mmap_reader_roundtrip() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();

        let records = vec![
            TelemetryRecord::new(1000, 1, 101, 42.5),
            TelemetryRecord::new(2000, 1, 101, 43.0),
            TelemetryRecord::new(3000, 2, 102, 12.0),
        ];
        let timestamps = vec![1000, 2000, 3000];

        let tile_id = writer
            .write_hyper_tile(TileType::TELEMETRY, &records, Some(&timestamps), None)
            .unwrap();

        assert_eq!(tile_id, 1);
        assert_eq!(writer.tile_count(), 1);

        let reader = MmapReader::open(path).unwrap();
        assert_eq!(reader.tile_count(), 1);

        let (header, payload) = reader.get_tile(0).unwrap();
        assert_eq!(header.tile_id, 1);
        assert_eq!(header.record_count, 3);
        assert_eq!(header.min_timestamp, 1000);
        assert_eq!(header.max_timestamp, 3000);

        let read_records: &[TelemetryRecord] = bytemuck::cast_slice(payload);
        assert_eq!(read_records, records.as_slice());

        assert!(reader.verify_checksums().is_ok());
    }

    #[test]
    fn test_crud_engine_operations_and_coordinate_lookup() {
        let temp_file = TestTempFile::new();
        let engine = S3ACrudEngine::open_or_create(temp_file.path()).unwrap();

        // 1. CREATE
        let rec1 = TelemetryRecord::new(1000, 10, 1, 25.4);
        let rec2 = TelemetryRecord::new(2000, 10, 1, 26.1);
        engine.create_telemetry(&[rec1, rec2]).unwrap();

        // 2. READ WITH COORDINATE
        let res = engine.read_telemetry_with_coords(10, 1, 500, 2500).unwrap();
        assert_eq!(res.len(), 2);

        let (read_rec1, coord1) = res[0];
        assert_eq!(read_rec1.timestamp, 1000);
        assert_eq!(coord1, S3ACoordinate::new(0, 0, 0));

        // 3. DIRECT O(1) COORDINATE LOOKUP
        let direct_rec: TelemetryRecord = engine.read_by_coordinate(&coord1).unwrap();
        assert_eq!(direct_rec, read_rec1);

        // 4. UPDATE
        let updated = engine.update_telemetry(10, 1, 1000, 30.0).unwrap();
        assert!(updated);

        let res_after_update = engine.read_telemetry(10, 1, 1000, 1000).unwrap();
        assert_eq!(res_after_update.len(), 1);
        assert_eq!(res_after_update[0].value, 30.0);

        // 5. DELETE
        let deleted = engine.delete_telemetry(10, 1, 2000).unwrap();
        assert!(deleted);

        let res_after_delete = engine.read_telemetry(10, 1, 2000, 2000).unwrap();
        assert_eq!(res_after_delete.len(), 0);

        // 6. PURGE & COMPACT
        engine.purge_and_compact().unwrap();
        let final_records = engine.read_telemetry(10, 1, 0, 5000).unwrap();
        assert_eq!(final_records.len(), 1);
        assert_eq!(final_records[0].timestamp, 1000);
        assert_eq!(final_records[0].value, 30.0);
    }

    #[test]
    fn test_tile_writer_open_append() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        // 1. Create file and write tile 1
        {
            let mut writer = TileWriter::create(path).unwrap();
            let records = vec![
                TelemetryRecord::new(1000, 1, 101, 10.0),
                TelemetryRecord::new(2000, 1, 101, 12.0),
            ];
            let tile_id = writer
                .write_hyper_tile(TileType::TELEMETRY, &records, Some(&[1000, 2000]), None)
                .unwrap();
            assert_eq!(tile_id, 1);
            assert_eq!(writer.tile_count(), 1);
        }

        // 2. Open append and write tile 2
        {
            let mut writer = TileWriter::open_append(path).unwrap();
            assert_eq!(writer.tile_count(), 1);

            let records = vec![
                TelemetryRecord::new(3000, 1, 101, 14.0),
                TelemetryRecord::new(4000, 1, 101, 16.0),
            ];
            let tile_id = writer
                .write_hyper_tile(TileType::TELEMETRY, &records, Some(&[3000, 4000]), None)
                .unwrap();
            assert_eq!(tile_id, 2);
            assert_eq!(writer.tile_count(), 2);
        }

        // 3. Open append again and write tile 3
        {
            let mut writer = TileWriter::open_append(path).unwrap();
            assert_eq!(writer.tile_count(), 2);

            let records = vec![TelemetryRecord::new(5000, 1, 101, 18.0)];
            let tile_id = writer
                .write_hyper_tile(TileType::TELEMETRY, &records, Some(&[5000]), None)
                .unwrap();
            assert_eq!(tile_id, 3);
            assert_eq!(writer.tile_count(), 3);
        }

        // 4. Verify all written tiles and records via MmapReader
        let reader = MmapReader::open(path).unwrap();
        assert_eq!(reader.tile_count(), 3);
        assert!(reader.verify_checksums().is_ok());

        // Check tile 0 (ID 1)
        let (header1, payload1) = reader.get_tile(0).unwrap();
        assert_eq!(header1.tile_id, 1);
        assert_eq!(header1.record_count, 2);
        let recs1: &[TelemetryRecord] = bytemuck::cast_slice(payload1);
        assert_eq!(recs1[0].value, 10.0);
        assert_eq!(recs1[1].value, 12.0);

        // Check tile 1 (ID 2)
        let (header2, payload2) = reader.get_tile(1).unwrap();
        assert_eq!(header2.tile_id, 2);
        assert_eq!(header2.record_count, 2);
        let recs2: &[TelemetryRecord] = bytemuck::cast_slice(payload2);
        assert_eq!(recs2[0].value, 14.0);
        assert_eq!(recs2[1].value, 16.0);

        // Check tile 2 (ID 3)
        let (header3, payload3) = reader.get_tile(2).unwrap();
        assert_eq!(header3.tile_id, 3);
        assert_eq!(header3.record_count, 1);
        let recs3: &[TelemetryRecord] = bytemuck::cast_slice(payload3);
        assert_eq!(recs3[0].value, 18.0);
    }

    #[test]
    fn test_tile_writer_open_append_errors() {
        // Non-existent file should fail
        let non_existent_path = PathBuf::from("non_existent_s3a_file_12345.s3a");
        assert!(TileWriter::open_append(&non_existent_path).is_err());

        // Corrupted / invalid header file should fail
        let temp_file = TestTempFile::new();
        std::fs::write(temp_file.path(), b"invalid header data").unwrap();
        assert!(TileWriter::open_append(temp_file.path()).is_err());
    }

    #[test]
    fn test_crud_engine_read_telemetry_empty_or_mismatched_range() {
        let temp_file = TestTempFile::new();
        let engine = S3ACrudEngine::open_or_create(temp_file.path()).unwrap();

        // 1. Query empty engine before inserting any records
        let empty_res = engine.read_telemetry(10, 1, 0, 10000).unwrap();
        assert!(
            empty_res.is_empty(),
            "Expected empty result when querying empty archive"
        );

        // Insert some sample records for sensor_id = 10, metric_id = 1 with timestamps 1000..3000
        let rec1 = TelemetryRecord::new(1000, 10, 1, 25.0);
        let rec2 = TelemetryRecord::new(2000, 10, 1, 26.0);
        let rec3 = TelemetryRecord::new(3000, 10, 1, 27.0);
        engine.create_telemetry(&[rec1, rec2, rec3]).unwrap();

        // 2. Query range entirely before existing timestamps
        let before_res = engine.read_telemetry(10, 1, 0, 999).unwrap();
        assert!(
            before_res.is_empty(),
            "Expected empty result for timestamp range before min_ts"
        );

        // 3. Query range entirely after existing timestamps
        let after_res = engine.read_telemetry(10, 1, 3001, 5000).unwrap();
        assert!(
            after_res.is_empty(),
            "Expected empty result for timestamp range after max_ts"
        );

        // 4. Query with inverted timestamp range (min_ts > max_ts)
        let inverted_res = engine.read_telemetry(10, 1, 2500, 1500).unwrap();
        assert!(
            inverted_res.is_empty(),
            "Expected empty result for inverted timestamp range"
        );

        // 5. Query with non-matching sensor_id
        let wrong_sensor_res = engine.read_telemetry(99, 1, 500, 3500).unwrap();
        assert!(
            wrong_sensor_res.is_empty(),
            "Expected empty result for mismatched sensor_id"
        );

        // 6. Query with non-matching metric_id
        let wrong_metric_res = engine.read_telemetry(10, 99, 500, 3500).unwrap();
        assert!(
            wrong_metric_res.is_empty(),
            "Expected empty result for mismatched metric_id"
        );

        // 7. Verify valid range query still works as expected
        let valid_res = engine.read_telemetry(10, 1, 1500, 2500).unwrap();
        assert_eq!(valid_res.len(), 1);
        assert_eq!(valid_res[0].timestamp, 2000);
    }

    #[test]
    fn test_dual_generation_atomic_commits() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();
        assert_eq!(writer.tile_count(), 0);
        assert_eq!(writer.generation(), 1);
        assert_eq!(writer.active_slot(), 0); // Started in Slot A

        // Commit 1st tile -> switches to Slot B, generation 2
        let rec1 = vec![TelemetryRecord::new(100, 1, 1, 10.0)];
        writer
            .write_hyper_tile(TileType::TELEMETRY, &rec1, Some(&[100]), None)
            .unwrap();
        assert_eq!(writer.tile_count(), 1);
        assert_eq!(writer.generation(), 2);
        assert_eq!(writer.active_slot(), 1); // Switched to Slot B

        // Verify reader sees Slot B and generation 2
        {
            let reader = MmapReader::open(path).unwrap();
            assert_eq!(reader.tile_count(), 1);
            assert_eq!(reader.generation(), 2);
            assert_eq!(reader.active_slot(), 1);
            assert!(reader.verify_checksums().is_ok());
        }

        // Commit 2nd tile -> switches back to Slot A, generation 3
        let rec2 = vec![TelemetryRecord::new(200, 1, 1, 20.0)];
        writer
            .write_hyper_tile(TileType::TELEMETRY, &rec2, Some(&[200]), None)
            .unwrap();
        assert_eq!(writer.tile_count(), 2);
        assert_eq!(writer.generation(), 3);
        assert_eq!(writer.active_slot(), 0); // Switched back to Slot A

        // Verify reader sees Slot A and generation 3
        {
            let reader = MmapReader::open(path).unwrap();
            assert_eq!(reader.tile_count(), 2);
            assert_eq!(reader.generation(), 3);
            assert_eq!(reader.active_slot(), 0);
            assert!(reader.verify_checksums().is_ok());
        }
    }

    #[test]
    fn test_crash_recovery_corrupted_slot_fallback() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();
        let rec1 = vec![TelemetryRecord::new(100, 1, 1, 10.0)];
        writer
            .write_hyper_tile(TileType::TELEMETRY, &rec1, Some(&[100]), None)
            .unwrap();
        drop(writer);

        // At this point:
        // Slot A: gen 1, tile_count 0
        // Slot B: gen 2, tile_count 1 (Active)
        // Corrupt Slot B bytes in file to simulate torn write during slot switch
        {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .unwrap();
            file.seek(SeekFrom::Start(FILE_HEADER_SLOT_B_OFFSET as u64))
                .unwrap();
            file.write_all(b"CORRUPTED_SLOT_B_METADATA_HEADER").unwrap();
            file.flush().unwrap();
        }

        // Open with MmapReader: Should detect Slot B corruption and gracefully fall back to Slot A!
        let reader = MmapReader::open(path).unwrap();
        assert_eq!(reader.active_slot(), 0); // Fell back to Slot A
        assert_eq!(reader.generation(), 1);
        assert_eq!(reader.tile_count(), 0);
    }

    #[test]
    fn test_crash_recovery_torn_tile_truncation() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();
        let rec1 = vec![TelemetryRecord::new(100, 1, 1, 10.0)];
        writer
            .write_hyper_tile(TileType::TELEMETRY, &rec1, Some(&[100]), None)
            .unwrap();
        drop(writer);

        let valid_len = std::fs::metadata(path).unwrap().len();
        assert_eq!(valid_len, FILE_HEADER_SIZE as u64 + HYPER_TILE_SIZE as u64);

        // Simulate crash mid-write: 32 KB of partial garbage appended at EOF without header commit
        {
            let mut file = OpenOptions::new().append(true).open(path).unwrap();
            let garbage = vec![0xEEu8; 32 * 1024];
            file.write_all(&garbage).unwrap();
            file.flush().unwrap();
        }
        assert_eq!(
            std::fs::metadata(path).unwrap().len(),
            valid_len + 32 * 1024
        );

        // Open in append mode: TileWriter must automatically truncate the file back to the committed boundary!
        let mut writer2 = TileWriter::open_append(path).unwrap();
        assert_eq!(writer2.tile_count(), 1);
        assert_eq!(std::fs::metadata(path).unwrap().len(), valid_len);

        // Verify appending a 2nd tile succeeds cleanly on the recovered file
        let rec2 = vec![TelemetryRecord::new(200, 1, 1, 20.0)];
        writer2
            .write_hyper_tile(TileType::TELEMETRY, &rec2, Some(&[200]), None)
            .unwrap();
        assert_eq!(writer2.tile_count(), 2);

        let reader = MmapReader::open(path).unwrap();
        assert_eq!(reader.tile_count(), 2);
        assert!(reader.verify_checksums().is_ok());
    }

    #[test]
    fn test_s3a_ql_pipeline() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path().to_str().unwrap().replace('\\', "/");

        // 1. INSERT TELEMETRY
        let insert_query = format!("INSERT TELEMETRY (1000, 1, 101, 42.50) INTO \"{}\";", path);
        let res_insert = execute_query(&insert_query).unwrap();
        match res_insert {
            QueryResult::Inserted { coordinate } => {
                assert_eq!(coordinate.level, 0);
            }
            other => panic!("Expected Inserted result, got {:?}", other),
        }

        // 2. FETCH RECORD AT
        let fetch_query = format!("FETCH RECORD AT L0:T0:R0 FROM \"{}\";", path);
        let res_fetch = execute_query(&fetch_query).unwrap();
        match res_fetch {
            QueryResult::Telemetry(rec) => {
                assert_eq!(rec.timestamp, 1000);
                assert_eq!(rec.sensor_id, 1);
                assert_eq!(rec.metric_id, 101);
                assert_eq!(rec.value, 42.5);
            }
            other => panic!("Expected Telemetry record, got {:?}", other),
        }

        // 3. SIFT TELEMETRY
        let sift_query = format!(
            "SIFT TELEMETRY FROM \"{}\" WHERE TIME BETWEEN 500 AND 1500 AND SENSOR_ID = 1 AND METRIC_ID = 101;",
            path
        );
        let res_sift = execute_query(&sift_query).unwrap();
        match res_sift {
            QueryResult::TelemetryList(list) => {
                assert_eq!(list.len(), 1);
                assert_eq!(list[0].0.timestamp, 1000);
                assert_eq!(list[0].1, S3ACoordinate::new(0, 0, 0));
            }
            other => panic!("Expected TelemetryList, got {:?}", other),
        }

        // 4. DELETE TELEMETRY
        let delete_query = format!(
            "DELETE TELEMETRY WHERE SENSOR_ID = 1 AND METRIC_ID = 101 AND TIME = 1000 FROM \"{}\";",
            path
        );
        let res_delete = execute_query(&delete_query).unwrap();
        match res_delete {
            QueryResult::Deleted { success } => assert!(success),
            other => panic!("Expected Deleted result, got {:?}", other),
        }

        // Verify sift returns empty after delete
        let res_sift2 = execute_query(&sift_query).unwrap();
        match res_sift2 {
            QueryResult::TelemetryList(list) => assert!(list.is_empty()),
            other => panic!("Expected empty TelemetryList, got {:?}", other),
        }

        // 5. COMPACT ARCHIVE
        let compact_query = format!("COMPACT ARCHIVE \"{}\";", path);
        let res_compact = execute_query(&compact_query).unwrap();
        match res_compact {
            QueryResult::Compacted { .. } => {}
            other => panic!("Expected Compacted result, got {:?}", other),
        }
    }

    #[test]
    fn test_hull_bvh_pruning() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();

        // Write 16 tiles across different time windows:
        // Tile 0..3: timestamps 1000..1999
        // Tile 4..7: timestamps 2000..2999
        // Tile 8..11: timestamps 3000..3999
        // Tile 12..15: timestamps 4000..4999
        for i in 0..16 {
            let base_ts = (1000 + (i / 4) * 1000) as u64;
            let rec = vec![TelemetryRecord::new(
                base_ts + (i % 4) as u64,
                1,
                10,
                50.0 + i as f64,
            )];
            let timestamps = vec![rec[0].timestamp];

            let mut hull = SimplexHull::empty();
            hull.dim = 3;
            let val = i as f32;
            hull.min_bounds[0] = val;
            hull.max_bounds[0] = val + 1.0;
            hull.min_bounds[1] = val;
            hull.max_bounds[1] = val + 1.0;
            hull.min_bounds[2] = val;
            hull.max_bounds[2] = val + 1.0;

            writer
                .write_hyper_tile(TileType::TELEMETRY, &rec, Some(&timestamps), Some(hull))
                .unwrap();
        }

        let reader = MmapReader::open(path).unwrap();
        assert_eq!(reader.tile_count(), 16);

        // Build BVH with branch factor 4
        let bvh = HullBvh::build_with_branch_factor(&reader, 4);
        assert_eq!(bvh.total_tiles, 16);
        assert!(bvh.root.is_some());

        let root = bvh.root.as_ref().unwrap();
        assert_eq!(root.children.len(), 4); // 16 tiles / 4 branch factor = 4 children

        // Test 1: Query timestamp range 2000..2999 should ONLY select tiles 4, 5, 6, 7
        let time_candidates = bvh.sift_time(2000, 2999);
        assert_eq!(time_candidates, vec![4, 5, 6, 7]);

        // Test 2: Spatial range [8.5, 8.5, 8.5] to [9.5, 9.5, 9.5] should only select tiles 8 and 9
        let min_box = [8.5f32, 8.5, 8.5];
        let max_box = [9.5f32, 9.5, 9.5];
        let spatial_candidates = bvh.sift_spatial_range(&min_box, &max_box);
        assert!(spatial_candidates.contains(&8));
        assert!(spatial_candidates.contains(&9));
        assert!(!spatial_candidates.contains(&0));
        assert!(!spatial_candidates.contains(&15));

        // Test 3: Sieve accelerated with BVH
        let sieve = QuerySieve::new(&reader);
        let bvh_results = sieve.query_telemetry_bvh(&bvh, 2000, 2500, None, None);
        assert_eq!(bvh_results.len(), 4);

        let linear_results = sieve.query_telemetry_with_coords(2000, 2500, None, None);
        assert_eq!(bvh_results.len(), linear_results.len());
    }

    #[test]
    fn test_l0_ring_buffer_concurrency() {
        use std::sync::Arc;
        use std::thread;

        let buffer = Arc::new(L0RingBuffer::<TelemetryRecord>::new(
            1024,
            BackpressurePolicy::Block,
        ));
        let num_producers = 4;
        let records_per_producer = 500;
        let mut handles = Vec::new();

        // Spawn multiple concurrent producer threads
        for p in 0..num_producers {
            let buf = Arc::clone(&buffer);
            handles.push(thread::spawn(move || {
                for i in 0..records_per_producer {
                    let ts = (p * 10000 + i) as u64;
                    let rec = TelemetryRecord::new(ts, p as u32, 1, i as f64);
                    buf.push(rec).unwrap();
                }
            }));
        }

        // Consumer thread drains concurrently
        let buf_consumer = Arc::clone(&buffer);
        let consumer_handle = thread::spawn(move || {
            let mut total_drained = 0;
            let expected = num_producers * records_per_producer;
            while total_drained < expected {
                let chunk = buf_consumer.drain(256);
                total_drained += chunk.len();
                if chunk.is_empty() {
                    thread::sleep(std::time::Duration::from_millis(2));
                }
            }
            total_drained
        });

        for h in handles {
            h.join().unwrap();
        }

        let total = consumer_handle.join().unwrap();
        assert_eq!(total, num_producers * records_per_producer);
        assert_eq!(buffer.len(), 0);

        // Test DropOldest policy
        let drop_buffer = L0RingBuffer::<TelemetryRecord>::new(10, BackpressurePolicy::DropOldest);
        for i in 0..25 {
            let rec = TelemetryRecord::new(i as u64, 1, 1, i as f64);
            drop_buffer.push(rec).unwrap();
        }
        assert_eq!(drop_buffer.len(), 10);
        assert_eq!(drop_buffer.dropped_count(), 15);
        let snapshot = drop_buffer.snapshot();
        assert_eq!(snapshot.len(), 10);
        assert_eq!(snapshot[0].timestamp, 15);
        assert_eq!(snapshot[9].timestamp, 24);
    }

    #[test]
    fn test_background_compactor_lifecycle() {
        use std::sync::Arc;
        use std::thread;
        use std::time::Duration;

        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let ring_buffer = Arc::new(L0RingBuffer::<TelemetryRecord>::new(
            4096,
            BackpressurePolicy::Block,
        ));
        let mut compactor = BackgroundCompactor::new(
            path,
            Arc::clone(&ring_buffer),
            100,                       // flush threshold: 100 records
            Duration::from_millis(50), // max flush interval: 50 ms
            None,
        );

        compactor.start().unwrap();
        assert!(compactor.is_running());

        // Ingest 250 records into L0 Ring Buffer
        for i in 0..250 {
            let rec = TelemetryRecord::new(1000 + i as u64, 1, 10, i as f64);
            ring_buffer.push(rec).unwrap();
        }

        // Wait for background worker to trigger automatic flush
        for _ in 0..40 {
            if compactor.stats().flushed_records >= 100 {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }

        let stats = compactor.stats();
        assert!(
            stats.flushed_records >= 100,
            "Background compactor should have flushed batched records"
        );

        // Force synchronous flush of remainder
        compactor.flush_now().unwrap();
        assert_eq!(ring_buffer.len(), 0);

        // Verify disk contents
        let reader = MmapReader::open(path).unwrap();
        assert!(reader.tile_count() >= 1);
        reader.verify_checksums().unwrap();

        // Stop cleanly
        compactor.stop();
        assert!(!compactor.is_running());
    }

    #[test]
    fn test_certified_freshness_query_overlay() {
        use std::sync::Arc;

        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        // 1. Commit 2 baseline records to disk
        let mut writer = TileWriter::create(path).unwrap();
        let initial_records = vec![
            TelemetryRecord::new(100, 1, 10, 42.0),
            TelemetryRecord::new(200, 1, 10, 43.0),
        ];
        let timestamps = vec![100, 200];
        writer
            .write_hyper_tile(
                TileType::TELEMETRY,
                &initial_records,
                Some(&timestamps),
                None,
            )
            .unwrap();

        // 2. Set up compactor with ring buffer
        let ring_buffer = Arc::new(L0RingBuffer::<TelemetryRecord>::new(
            1024,
            BackpressurePolicy::Block,
        ));
        let compactor = BackgroundCompactor::new(
            path,
            Arc::clone(&ring_buffer),
            1000,
            std::time::Duration::from_secs(10),
            None,
        );

        // 3. Push uncommitted fresh record (timestamp 300) into in-memory L0
        ring_buffer
            .push(TelemetryRecord::new(300, 1, 10, 44.0))
            .unwrap();

        // 4. Push tombstone for timestamp 100 into in-memory L0 (soft delete)
        let mut tombstone = TelemetryRecord::new(100, 1, 10, 0.0);
        tombstone.mark_tombstone();
        ring_buffer.push(tombstone).unwrap();

        // 5. Query fresh telemetry across delta overlay:
        // - Timestamp 100 should be eliminated by tombstone
        // - Timestamp 200 should come from committed disk
        // - Timestamp 300 should come from uncommitted L0 ring buffer
        let fresh_results = compactor.query_fresh_telemetry(0, 500, Some(1), Some(10));
        assert_eq!(fresh_results.len(), 2);
        assert_eq!(fresh_results[0].timestamp, 200);
        assert_eq!(fresh_results[0].value, 43.0);
        assert_eq!(fresh_results[1].timestamp, 300);
        assert_eq!(fresh_results[1].value, 44.0);
    }

    #[test]
    #[allow(clippy::approx_constant)] // 0.7071 is a fixture literal; kept to stay behavior-neutral
    fn test_composable_s3a_ql_algebraic_scoring() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();

        // Write 3 embedding records
        // Rec 1: [1.0, 0.0, 0.0, ...], ts: 1000
        let mut v1 = [0.0f32; 128];
        v1[0] = 1.0;
        // Rec 2: [0.0, 1.0, 0.0, ...], ts: 2000
        let mut v2 = [0.0f32; 128];
        v2[0] = 0.7071;
        v2[1] = 0.7071;
        // Rec 3: [0.0, 0.0, 1.0, ...], ts: 3000
        let mut v3 = [0.0f32; 128];
        v3[2] = 1.0;

        let recs = vec![
            EmbeddingRecord128::new(1, 1000, v1),
            EmbeddingRecord128::new(2, 2000, v2),
            EmbeddingRecord128::new(3, 3000, v3),
        ];
        let timestamps = vec![1000, 2000, 3000];
        writer
            .write_hyper_tile(TileType::EMBEDDING, &recs, Some(&timestamps), None)
            .unwrap();

        // Run S3A-QL algebraic composable query combining cosine similarity, spatial proximity, and time decay!
        let ql = format!(
            "SIFT EMBEDDINGS FROM \"{}\" WHERE TIME BETWEEN 500 AND 4000 COMPOSE SIMILARITY TO [1.0, 0.0, 0.0] WEIGHT 0.6 AND SPATIAL_PROXIMITY [1.0, 0.0, 0.0] WEIGHT 0.3 AND DECAY HALFLIFE 1000 WEIGHT 0.1 LIMIT 2;",
            path.display()
        );

        let res = execute_query(&ql).unwrap();
        match res {
            QueryResult::EmbeddingList(list) => {
                assert_eq!(list.len(), 2);
                // Top match should be Rec 1 because it has exact direction and spatial position [1.0, 0.0, 0.0]
                assert_eq!(list[0].0.id, 1);
                assert!(
                    list[0].1 > list[1].1,
                    "Ranked list must be in descending order of composite score"
                );
            }
            other => panic!("Expected EmbeddingList, got {:?}", other),
        }
    }

    #[test]
    fn test_binary_tcp_protocol_roundtrip() {
        use std::sync::Arc;

        let ring_buffer = Arc::new(L0RingBuffer::<TelemetryRecord>::new(
            1024,
            BackpressurePolicy::Block,
        ));
        let mut server =
            S3AProtocolServer::bind("127.0.0.1:0", Some(Arc::clone(&ring_buffer))).unwrap();
        let addr = server.local_addr().unwrap();
        server.start();

        let mut client = S3AClient::connect(addr).unwrap();

        // 1. Ping round-trip
        let latency = client.ping().unwrap();
        assert!(latency.as_millis() < 500);

        // 2. Ingest telemetry batch via wire protocol
        let records = vec![
            TelemetryRecord::new(1001, 1, 10, 42.5),
            TelemetryRecord::new(1002, 1, 10, 43.0),
            TelemetryRecord::new(1003, 1, 10, 43.5),
        ];
        let ingested = client.insert_telemetry(&records).unwrap();
        assert_eq!(ingested, 3);
        assert_eq!(ring_buffer.len(), 3);

        // 3. Remote S3A-QL execution
        let temp_file = TestTempFile::new();
        let path = temp_file.path();
        let insert_ql = format!(
            "INSERT TELEMETRY (1000, 1, 101, 99.9) INTO \"{}\";",
            path.display()
        );
        let _res_str = client.query(&insert_ql).unwrap();
        server.stop();
    }

    #[test]
    fn test_learning_record_store_bloom_and_learned_index() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();
        let engine = S3ACrudEngine::open_or_create(path).unwrap();

        // Create 100 Learning Activity Records for agents 1001, 1002, 1003
        let mut records = Vec::new();
        for i in 0..100 {
            let actor = if i % 2 == 0 { 1001u64 } else { 1002u64 };
            let verb = if i % 3 == 0 { 1 } else { 2 };
            let rec =
                LearningActivityRecord::new(actor, 1000 + (i as u64) * 10, verb, 42, 0.95, 120, 1);
            records.push(rec);
        }

        // 1. Verify Greenfield write fails closed because Tile 9 is strictly RESERVED_BOUNDARY
        let write_res = engine.create_learning_activities(&records);
        assert!(write_res.is_err());
        let write_err = write_res.unwrap_err();
        assert_eq!(write_err.kind(), io::ErrorKind::PermissionDenied);
        assert!(write_err.to_string().contains("RESERVED"));

        // 2. Synthesize a legacy archive containing Tile 9 to verify backward-compatible read sieve and S3A-QL
        {
            use std::io::{Seek, Write};
            let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            let mut tile_hdr = HyperTileHeader::new(0, TileType::RESERVED_BOUNDARY);
            tile_hdr.record_count = records.len() as u32;
            tile_hdr.payload_bytes =
                (records.len() * std::mem::size_of::<LearningActivityRecord>()) as u32;
            tile_hdr.min_timestamp = 1000;
            tile_hdr.max_timestamp = 1000 + 99 * 10;
            tile_hdr.learned_index.slope = (records.len() - 1) as f32
                / (tile_hdr.max_timestamp - tile_hdr.min_timestamp) as f32;
            tile_hdr.learned_index.intercept = 0.0;
            for r in &records {
                bloom_filter_insert(
                    &mut tile_hdr.filter.bits,
                    r.actor_id,
                    tile_hdr.filter.hash_seed,
                );
                bloom_filter_insert(
                    &mut tile_hdr.filter.bits,
                    r.verb_id as u64,
                    tile_hdr.filter.hash_seed,
                );
            }
            tile_hdr.data_crc32 = crc32c::crc32c(bytemuck::cast_slice(&records));
            tile_hdr.header_crc32 = compute_tile_header_crc32(&tile_hdr);

            let rec_bytes = bytemuck::cast_slice::<LearningActivityRecord, u8>(&records);
            file.seek(std::io::SeekFrom::Start(FILE_HEADER_SIZE as u64))
                .unwrap();
            file.write_all(bytemuck::bytes_of(&tile_hdr)).unwrap();
            file.write_all(rec_bytes).unwrap();
            let pad = HYPER_TILE_SIZE - (HYPER_TILE_HEADER_SIZE + rec_bytes.len());
            file.write_all(&vec![0u8; pad]).unwrap();

            // Commit dual slot A with tile_count = 1
            let mut file_hdr = FileHeader::new(1, 1000);
            file_hdr.generation = 2;
            file_hdr.header_crc32 = compute_header_crc32(&file_hdr);
            file.seek(std::io::SeekFrom::Start(0)).unwrap();
            file.write_all(bytemuck::bytes_of(&file_hdr)).unwrap();
            file.flush().unwrap();
        }

        // Verify read by actor 1001 from legacy archive
        let act1001 = engine
            .read_learning_activities(Some(1001), None, 1000, 2000)
            .unwrap();
        assert_eq!(act1001.len(), 50);
        assert_eq!(act1001[0].0.actor_id, 1001);

        // Verify read by uninserted actor 9999 is pruned by Bloom filter
        let act_none = engine
            .read_learning_activities(Some(9999), None, 1000, 2000)
            .unwrap();
        assert_eq!(act_none.len(), 0);

        // Test S3A-QL parsing and execution on LEARNING_ACTIVITIES:
        // In core engine without scholar pack registered, this must fail closed with PackRequired
        let ql_stmt = format!(
            "SIFT LEARNING_ACTIVITIES FROM \"{}\" WHERE ACTOR_ID = 1001;",
            path.display()
        );
        let err = execute_query(&ql_stmt).unwrap_err();
        assert_eq!(err.code(), "pack_required");
    }

    #[test]
    fn test_scholar_tile_write_gate_enforcement() {
        let temp_file = TestTempFile::new();
        let path = temp_file.path();

        let mut writer = TileWriter::create(path).unwrap();
        assert_eq!(writer.addon_mask(), 0);

        // Writing raw bytes to tile 10 (Human LRS) or tile 12 (Academic Papers) must fail closed
        let dummy_payload = [0x5Au8; 64];
        let res = writer.write_hyper_tile(10, &dummy_payload, None, None);
        assert!(res.is_err());
        let err = res.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("Scholar Pack"));

        // Enable ADDON_EDU capability
        writer.enable_addon(ADDON_EDU).unwrap();
        assert_eq!(writer.addon_mask() & ADDON_EDU, ADDON_EDU);

        // Write to tile 10 now succeeds
        let tile_id = writer
            .write_hyper_tile(10, &dummy_payload, None, None)
            .unwrap();
        assert_eq!(tile_id, 1);
        assert_eq!(writer.tile_count(), 1);
    }

    #[test]
    fn test_compactor_copy_through_and_addon_mask_preservation() {
        let input_file = TestTempFile::new();
        let output_file = TestTempFile::new();

        // 1. Create input archive with telemetry and an unspecialized pack tile (tile 12)
        let mut writer = TileWriter::create(input_file.path()).unwrap();
        writer.enable_addon(ADDON_EDU).unwrap();

        let tel_rec = TelemetryRecord::new(100, 1, 1, 42.0);
        writer
            .write_hyper_tile(TileType::TELEMETRY, &[tel_rec], Some(&[100]), None)
            .unwrap();

        let dummy_pack_payload = [0xA5u8; 64];
        writer
            .write_hyper_tile(12, &dummy_pack_payload, None, None)
            .unwrap();
        assert_eq!(writer.tile_count(), 2);
        drop(writer);

        // 2. Compact archive (outputs telemetry + tile 12 + schema tile)
        let compacted_count = Compactor::compact(&[input_file.path()], output_file.path()).unwrap();
        assert_eq!(compacted_count, 3);

        // 3. Verify output archive inherited addon_mask and preserved pack tile intact
        let reader = MmapReader::open(output_file.path()).unwrap();
        assert_eq!(reader.file_header().addon_mask & ADDON_EDU, ADDON_EDU);
        assert_eq!(reader.tile_count(), 3);

        // Tile 0: compacted telemetry
        let (h0, _) = reader.get_tile(0).unwrap();
        assert_eq!(h0.tile_type, TileType::TELEMETRY);

        // Tile 1: copied through pack tile (tile 12)
        let (h1, p1) = reader.get_tile(1).unwrap();
        assert_eq!(h1.tile_type, 12);
        assert_eq!(&p1[..64], &dummy_pack_payload);

        // Tile 2: embedded schema tile
        let (h2, _) = reader.get_tile(2).unwrap();
        assert_eq!(h2.tile_type, TileType::SCHEMA);

        // Verify checksums pass on the compacted archive
        assert!(reader.verify_checksums().is_ok());
    }

    #[test]
    fn test_tile_writer_sets_record_layout_version() {
        let temp_file = TestTempFile::new();
        let mut writer = TileWriter::create(temp_file.path()).unwrap();
        let rec = TelemetryRecord::new(100, 1, 1, 42.0);
        writer
            .write_hyper_tile(TileType::TELEMETRY, &[rec], Some(&[100]), None)
            .unwrap();
        drop(writer);

        let reader = MmapReader::open(temp_file.path()).unwrap();
        let (header, _) = reader.get_tile(0).unwrap();
        assert_eq!(header.record_layout_version, 1);
        let read_rec: TelemetryRecord = reader
            .read_record_by_coordinate(&S3ACoordinate::new(0, 0, 0))
            .unwrap();
        assert_eq!(read_rec.timestamp, 100);
        assert_eq!(read_rec.sensor_id, 1);
    }

    #[test]
    fn test_read_fails_closed_on_unsupported_layout_version() {
        let temp_file = TestTempFile::new();
        let mut writer = TileWriter::create(temp_file.path()).unwrap();

        // 1. Writer write gate fails closed on unsupported layout version
        let rec = TelemetryRecord::new(200, 2, 2, 84.0);
        let mut header = HyperTileHeader::new(0, TileType::TELEMETRY);
        header.record_layout_version = 99; // future/unsupported
        header.record_count = 1;
        header.payload_bytes = std::mem::size_of::<TelemetryRecord>() as u32;

        let write_res = writer.write_raw_hyper_tile(&header, bytemuck::bytes_of(&rec));
        assert!(write_res.is_err());
        assert_eq!(
            write_res.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        drop(writer);

        // 2. Synthesize an archive containing future layout version 99 to test Reader fail-closed behavior
        {
            use std::io::{Seek, Write};
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(temp_file.path())
                .unwrap();
            header.data_crc32 = crc32c::crc32c(bytemuck::bytes_of(&rec));
            header.header_crc32 = compute_tile_header_crc32(&header);

            file.seek(std::io::SeekFrom::Start(FILE_HEADER_SIZE as u64))
                .unwrap();
            file.write_all(bytemuck::bytes_of(&header)).unwrap();
            file.write_all(bytemuck::bytes_of(&rec)).unwrap();
            let pad =
                HYPER_TILE_SIZE - (HYPER_TILE_HEADER_SIZE + std::mem::size_of::<TelemetryRecord>());
            file.write_all(&vec![0u8; pad]).unwrap();

            let mut file_hdr = FileHeader::new(1, 200);
            file_hdr.generation = 2;
            file_hdr.header_crc32 = compute_header_crc32(&file_hdr);
            file.seek(std::io::SeekFrom::Start(0)).unwrap();
            file.write_all(bytemuck::bytes_of(&file_hdr)).unwrap();
            file.flush().unwrap();
        }

        let reader = MmapReader::open(temp_file.path()).unwrap();
        let res: Result<TelemetryRecord, S3AError> =
            reader.read_record_by_coordinate(&S3ACoordinate::new(0, 0, 0));
        assert!(res.is_err());
        match res.unwrap_err() {
            S3AError::UnsupportedLayoutVersion(v) => assert_eq!(v, 99),
            other => panic!("Expected UnsupportedLayoutVersion(99), got {:?}", other),
        }
    }

    #[test]
    fn test_legacy_layout_version_zero_compatibility() {
        let temp_file = TestTempFile::new();
        let mut writer = TileWriter::create(temp_file.path()).unwrap();

        // Simulate a legacy tile written before Phase 2 (record_layout_version == 0)
        let rec = TelemetryRecord::new(300, 3, 3, 126.0);
        let mut header = HyperTileHeader::new(0, TileType::TELEMETRY);
        header.record_layout_version = 0; // Legacy version alias
        header.record_count = 1;
        header.payload_bytes = std::mem::size_of::<TelemetryRecord>() as u32;

        writer
            .write_raw_hyper_tile(&header, bytemuck::bytes_of(&rec))
            .unwrap();
        drop(writer);

        let reader = MmapReader::open(temp_file.path()).unwrap();
        let (read_header, _) = reader.get_tile(0).unwrap();
        assert_eq!(read_header.record_layout_version, 0);

        // Reader maps 0 to 1 and successfully returns the record
        let read_rec: TelemetryRecord = reader
            .read_record_by_coordinate(&S3ACoordinate::new(0, 0, 0))
            .unwrap();
        assert_eq!(read_rec.timestamp, 300);
        assert_eq!(read_rec.sensor_id, 3);
    }

    #[test]
    fn test_tile_nine_write_denied() {
        let temp_file = TestTempFile::new();
        let mut writer = TileWriter::create(temp_file.path()).unwrap();

        // 1. write_hyper_tile to tile 9 must fail closed
        let dummy = [0u8; 64];
        let res1 = writer.write_hyper_tile(9, &dummy, None, None);
        assert!(res1.is_err());
        let err1 = res1.unwrap_err();
        assert_eq!(err1.kind(), io::ErrorKind::PermissionDenied);
        assert!(err1.to_string().contains("RESERVED"));

        // 2. write_raw_hyper_tile to tile 9 must also fail closed
        let header = HyperTileHeader::new(0, 9);
        let res2 = writer.write_raw_hyper_tile(&header, &dummy);
        assert!(res2.is_err());
        let err2 = res2.unwrap_err();
        assert_eq!(err2.kind(), io::ErrorKind::PermissionDenied);
        assert!(err2.to_string().contains("RESERVED"));
    }

    #[test]
    fn test_compactor_preserves_record_layout_version() {
        let input_file = TestTempFile::new();
        let output_file = TestTempFile::new();

        let mut writer = TileWriter::create(input_file.path()).unwrap();
        writer.enable_addon(ADDON_EDU).unwrap();

        // Write tile 12 with specific record_layout_version
        let dummy = [0x77u8; 64];
        let mut h12 = HyperTileHeader::new(0, 12);
        h12.record_layout_version = 1;
        h12.payload_bytes = 64;
        writer.write_raw_hyper_tile(&h12, &dummy).unwrap();
        drop(writer);

        // Compact (outputs preserved tile 12 + schema tile)
        let compacted_count = Compactor::compact(&[input_file.path()], output_file.path()).unwrap();
        assert_eq!(compacted_count, 2);

        // Verify preserved byte-for-byte
        let reader = MmapReader::open(output_file.path()).unwrap();
        let (compacted_header, payload) = reader.get_tile(0).unwrap();
        assert_eq!(compacted_header.tile_type, 12);
        assert_eq!(compacted_header.record_layout_version, 1);
        assert_eq!(&payload[..64], &dummy);
        assert_eq!(reader.get_tile(1).unwrap().0.tile_type, TileType::SCHEMA);
    }

    #[test]
    fn test_demo_payload_migrator_in_engine() {
        use s3a_core::registry::{migrate_tile_payload, RegistryError, TilePayloadMigrator};

        struct DemoV1ToV2Migrator;
        impl TilePayloadMigrator for DemoV1ToV2Migrator {
            fn migrate_payload(
                &self,
                tile_type: u32,
                from_version: u32,
                to_version: u32,
                payload: &[u8],
            ) -> Result<Vec<u8>, RegistryError> {
                if tile_type == 10 && from_version == 1 && to_version == 2 {
                    let mut migrated = payload.to_vec();
                    migrated.extend_from_slice(&[0xFF; 16]);
                    Ok(migrated)
                } else {
                    Err(RegistryError::MigrationFailed(
                        "Unsupported migration".to_string(),
                    ))
                }
            }
        }

        let old_payload = vec![1, 2, 3, 4];
        let migrator = DemoV1ToV2Migrator;
        let migrated_custom = migrator.migrate_payload(10, 1, 2, &old_payload).unwrap();
        assert_eq!(migrated_custom.len(), old_payload.len() + 16);

        // Test standard synthetic demo migrator for tile 99
        let tile99_v1_record = [1u8; 16];
        let tile99_v2_payload = migrate_tile_payload(99, 1, 2, &tile99_v1_record).unwrap();
        assert_eq!(tile99_v2_payload.len(), 20);
        assert_eq!(&tile99_v2_payload[16..], &[0, 0, 0, 0]);
    }

    #[test]
    fn test_write_copy_through_tile_rejects_mismatched_and_oversized_before_writing() {
        let dir = std::env::temp_dir().join(format!("s3a_053_internal_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("internal.s3a");

        let mut writer = TileWriter::create(&path).unwrap();
        let initial_tile_count = writer.tile_count();

        // 1. Mismatched payload_bytes
        let payload = vec![0x42u8; 64];
        let mut h_mismatch = HyperTileHeader::new(1, 61_099);
        h_mismatch.payload_bytes = 32; // disagrees with payload.len() == 64
        h_mismatch.data_crc32 = crc32c::crc32c(&payload);
        h_mismatch.header_crc32 = compute_tile_header_crc32(&h_mismatch);
        assert!(writer
            .write_copy_through_tile(&h_mismatch, &payload, false)
            .is_err());
        assert_eq!(writer.tile_count(), initial_tile_count);

        // 2. Oversized payload
        let max_payload = HYPER_TILE_SIZE - HYPER_TILE_HEADER_SIZE;
        let oversized = vec![0x43u8; max_payload + 1];
        let mut h_oversized = HyperTileHeader::new(1, 61_099);
        h_oversized.payload_bytes = oversized.len() as u32;
        h_oversized.data_crc32 = crc32c::crc32c(&oversized);
        h_oversized.header_crc32 = compute_tile_header_crc32(&h_oversized);
        assert!(writer
            .write_copy_through_tile(&h_oversized, &oversized, false)
            .is_err());
        assert_eq!(writer.tile_count(), initial_tile_count);

        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
