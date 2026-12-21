//! NA-20 cold-reader point-lookup benchmark harness for S3A archives.
//!
//! Measures cold-process point lookup stages (open, descriptor/zonemap/Bloom skip,
//! selective slab extract, integrity verification, consent check, return) alongside
//! labeled baselines (`full_unpack`, `jsonl_scan`, optional native `sqlite3` CLI).
//!
//! Honesty boundaries:
//! - `range_sim` is a byte-range simulation measuring request counts and bytes, NOT network
//!   latency or real object storage.
//! - Cold process != cold OS page cache when `drop_caches` is unavailable; receipts label
//!   the exact cache state measured.
//! - Sub-millisecond is an external vendor article's bar, not an S3A claim unless a receipt
//!   on stated hardware earns it.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use bytemuck::{bytes_of, cast_slice, pod_read_unaligned};
use s3a_core::{
    packed_slot_size, FileHeader, HyperTileHeader, MarkRecord, SealedTileIndexEntry, TileType,
    ADDON_EDU, FILE_HEADER_SIZE, FILE_HEADER_SLOT_A_OFFSET, FILE_HEADER_SLOT_B_OFFSET,
    FILE_HEADER_SLOT_SIZE, FLAG_MANIFEST_SLOTS, FLAG_PACKED_SLOTS, HYPER_TILE_HEADER_SIZE,
    HYPER_TILE_SIZE, MANIFEST_POINTER_OFFSET, MANIFEST_POINTER_SIZE, MANIFEST_SLOT_A_OFFSET,
    MANIFEST_SLOT_B_OFFSET, MANIFEST_SLOT_SIZE, MARK_CLEAR, MARK_CONSENT_WITHDRAWN, MARK_SET,
    MARK_TARGET_ALL_RECORDS,
};
use s3a_engine::sealed::{read_sealed_index_v2, seal_buffer_v2, SealOptionsV2};
use s3a_engine::{
    check_tile_header_crc, compute_header_crc32, compute_manifest_pointer_crc32,
    compute_manifest_slot_crc32, compute_tile_header_crc32, verify_header_slot,
    verify_manifest_slot, ManifestRecoveryStatus, TileWriter,
};
use s3a_pack_scholar::pack::ScholarTileType;
use s3a_pack_scholar::records::CitationFingerprintRecord;
use s3a_pack_scholar::xapi::hash_iri;
use s3a_simd::{can_reject_tile_bloom, can_reject_tile_time};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const RECEIPT_SCHEMA: &str = "s3a.cold-reader-benchmark/v1";
pub const RECEIPT_SCHEMA_VERSION: u32 = 1;
const FIXED_DETERMINISTIC_TS: u64 = 1_700_000_000;
const CONTENT_KIND_PDF: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveLayout {
    StrideUnsealed,
    StrideSealedV2,
    PackedUnsealed,
    PackedSealedV2,
    ManifestSlotsUnsealed,
    ManifestSlotsPackedSealedV2,
}

impl ArchiveLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StrideUnsealed => "stride_unsealed",
            Self::StrideSealedV2 => "stride_sealed_v2",
            Self::PackedUnsealed => "packed_unsealed",
            Self::PackedSealedV2 => "packed_sealed_v2",
            Self::ManifestSlotsUnsealed => "manifest_slots_unsealed",
            Self::ManifestSlotsPackedSealedV2 => "manifest_slots_packed_sealed_v2",
        }
    }

    pub fn is_packed(self) -> bool {
        matches!(
            self,
            Self::PackedUnsealed | Self::PackedSealedV2 | Self::ManifestSlotsPackedSealedV2
        )
    }

    pub fn is_sealed(self) -> bool {
        matches!(
            self,
            Self::StrideSealedV2 | Self::PackedSealedV2 | Self::ManifestSlotsPackedSealedV2
        )
    }

    pub fn uses_manifest_slots(self) -> bool {
        matches!(
            self,
            Self::ManifestSlotsUnsealed | Self::ManifestSlotsPackedSealedV2
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureOptions {
    pub seed: u64,
    pub record_count: usize,
    pub records_per_tile: usize,
    pub layout: ArchiveLayout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureInfo {
    pub archive_path: PathBuf,
    pub jsonl_path: PathBuf,
    pub archive_bytes: u64,
    pub jsonl_bytes: u64,
    pub first_record: (u64, String),
    pub middle_record: (u64, String),
    pub last_record: (u64, String),
    pub withheld_key: u64,
    pub withheld_doi: String,
    pub data_tile_count: usize,
    pub total_tile_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookupMode {
    LocalFile,
    RangeSim,
    FullUnpack,
    JsonlScan,
}

impl LookupMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LocalFile => "local_file",
            Self::RangeSim => "range_sim",
            Self::FullUnpack => "full_unpack",
            Self::JsonlScan => "jsonl_scan",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupKey {
    PaperId(u64),
    Doi(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookupOutcome {
    Found,
    NotFound,
    Withheld,
    VerifyFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookupResult {
    pub ok: bool,
    pub outcome: LookupOutcome,
    pub matched_paper_id: Option<u64>,
    pub recovered_generation: Option<u64>,
    pub open_us: u64,
    pub skip_us: u64,
    pub extract_us: u64,
    pub verify_us: u64,
    pub internal_total_us: u64,
    pub archive_bytes: u64,
    pub bytes_read: u64,
    pub range_requests: usize,
    pub slabs_total: usize,
    pub slabs_touched: usize,
    pub slabs_skipped: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PercentileSummary {
    pub trials: usize,
    pub min_us: u64,
    pub median_us: u64,
    pub p90_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineInfo {
    pub os: String,
    pub arch: String,
    pub cpu_model: String,
    pub cpu_cores: usize,
    pub filesystem: String,
    pub storage_note: String,
    pub build_profile: String,
    pub rustc_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheStateReport {
    pub label: String,
    pub drop_caches_available: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenchConfigEntry {
    pub name: String,
    pub category: String,
    pub layout: String,
    pub access_path: String,
    pub lookup_by: String,
    pub position: String,
    pub verify: bool,
    pub cache_mode: String,
    pub record_count: usize,
    pub archive_bytes: u64,
    pub trials: usize,
    pub failed_trials: usize,
    pub bytes_read: u64,
    pub range_requests: usize,
    pub slabs_total: usize,
    pub slabs_touched: usize,
    pub slabs_skipped: usize,
    pub wall_process_us: PercentileSummary,
    pub internal_total_us: PercentileSummary,
    pub open_us: Option<PercentileSummary>,
    pub skip_us: Option<PercentileSummary>,
    pub extract_us: Option<PercentileSummary>,
    pub verify_us: Option<PercentileSummary>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenchReceipt {
    pub schema: String,
    pub schema_version: u32,
    pub generated_utc: String,
    pub machine: MachineInfo,
    pub cache_state: CacheStateReport,
    pub sqlite_baseline_note: String,
    pub entries: Vec<BenchConfigEntry>,
}

/// Deterministic SplitMix64 PRNG (zero external dependencies).
#[derive(Debug, Clone)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_bytes_32(&mut self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for chunk in out.as_chunks_mut::<8>().0 {
            chunk.copy_from_slice(&self.next_u64().to_le_bytes());
        }
        out
    }
}

/// Range-read wrapper standing in for object-storage byte-range GETs.
///
/// Simulation only: counts requests and bytes served, NOT network latency.
pub struct RangeReader {
    file: File,
    file_len: u64,
    pos: u64,
    range_requests: usize,
    bytes_read: u64,
}

impl RangeReader {
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let file = File::open(path)?;
        let file_len = file.metadata()?.len();
        Ok(Self {
            file,
            file_len,
            pos: 0,
            range_requests: 0,
            bytes_read: 0,
        })
    }

    pub fn file_len(&self) -> u64 {
        self.file_len
    }

    pub fn range_requests(&self) -> usize {
        self.range_requests
    }

    pub fn bytes_read(&self) -> u64 {
        self.bytes_read
    }

    /// True iff strictly fewer bytes than the full file were read.
    pub fn is_selective(&self) -> bool {
        self.bytes_read < self.file_len
    }

    /// Issues one logical byte-range read and increments request/byte counters.
    pub fn read_range(&mut self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let end = offset
            .checked_add(len as u64)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "range overflow"))?;
        if end > self.file_len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("range [{offset}..{end}) exceeds file len {}", self.file_len),
            ));
        }
        self.file.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; len];
        self.file.read_exact(&mut buf)?;
        self.pos = end;
        self.range_requests += 1;
        self.bytes_read += len as u64;
        Ok(buf)
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        if n > 0 {
            self.pos += n as u64;
            self.range_requests += 1;
            self.bytes_read += n as u64;
        }
        Ok(n)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let new_pos = self.file.seek(pos)?;
        self.pos = new_pos;
        Ok(new_pos)
    }
}

/// Computes nearest-rank percentiles with explicit trial count denominator.
pub fn compute_percentiles(samples_us: &[u64]) -> Option<PercentileSummary> {
    if samples_us.is_empty() {
        return None;
    }
    let mut sorted = samples_us.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let at = |pct: usize| -> u64 {
        let rank = (pct * n).div_ceil(100);
        sorted[rank.saturating_sub(1).min(n - 1)]
    };
    Some(PercentileSummary {
        trials: n,
        min_us: sorted[0],
        median_us: at(50),
        p90_us: at(90),
        p99_us: at(99),
        max_us: sorted[n - 1],
    })
}

/// Computes lowercase hex SHA-256 of a file.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

#[derive(Serialize, Deserialize)]
struct JsonlRow {
    paper_id: u64,
    doi: String,
    doi_hash: u64,
    content_sha256: String,
    fetched_at: u64,
    withheld: bool,
}

fn normalize_unsealed_header_timestamps(path: &Path, ts: u64) -> io::Result<()> {
    let mut buf = fs::read(path)?;
    if buf.len() < FILE_HEADER_SIZE {
        return Ok(());
    }
    for off in [FILE_HEADER_SLOT_A_OFFSET, FILE_HEADER_SLOT_B_OFFSET] {
        let mut h: FileHeader = pod_read_unaligned(&buf[off..off + FILE_HEADER_SLOT_SIZE]);
        if h.magic == s3a_core::S3A_MAGIC {
            h.created_timestamp = ts;
            h.commit_timestamp = ts;
            h.header_crc32 = compute_header_crc32(&h);
            buf[off..off + FILE_HEADER_SLOT_SIZE].copy_from_slice(bytes_of(&h));
        }
    }
    let has_mnf = {
        let a: FileHeader = pod_read_unaligned(
            &buf[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
        );
        let b: FileHeader = pod_read_unaligned(
            &buf[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
        );
        (verify_header_slot(&a) && a.has_manifest_slots())
            || (verify_header_slot(&b) && b.has_manifest_slots())
    };
    if has_mnf {
        for off in [MANIFEST_SLOT_A_OFFSET, MANIFEST_SLOT_B_OFFSET] {
            let mut ms: s3a_core::ManifestSlot =
                pod_read_unaligned(&buf[off..off + MANIFEST_SLOT_SIZE]);
            if ms.magic == s3a_core::MANIFEST_SLOT_MAGIC {
                ms.commit_timestamp = ts;
                ms.slot_crc32 = compute_manifest_slot_crc32(&ms);
                buf[off..off + MANIFEST_SLOT_SIZE].copy_from_slice(bytes_of(&ms));
            }
        }
        let mut ptr: s3a_core::ManifestSlotPointer = pod_read_unaligned(
            &buf[MANIFEST_POINTER_OFFSET..MANIFEST_POINTER_OFFSET + MANIFEST_POINTER_SIZE],
        );
        if ptr.magic == s3a_core::MANIFEST_POINTER_MAGIC {
            ptr.commit_timestamp = ts;
            ptr.pointer_crc32 = compute_manifest_pointer_crc32(&ptr);
            buf[MANIFEST_POINTER_OFFSET..MANIFEST_POINTER_OFFSET + MANIFEST_POINTER_SIZE]
                .copy_from_slice(bytes_of(&ptr));
        }
    }
    fs::write(path, buf)
}

fn write_record_tile(
    writer: &mut TileWriter,
    packed: bool,
    records: &[CitationFingerprintRecord],
    keys: &[u64],
    filter_keys: &[u64],
    tile_id: u64,
    file_uuid: [u64; 2],
) -> io::Result<()> {
    let payload = cast_slice::<CitationFingerprintRecord, u8>(records);
    let mut hdr = HyperTileHeader::new(tile_id, ScholarTileType::ACADEMIC_PAPERS);
    hdr.record_count = records.len() as u32;
    hdr.payload_bytes = payload.len() as u32;
    hdr.min_timestamp = *keys.iter().min().unwrap_or(&0);
    hdr.max_timestamp = *keys.iter().max().unwrap_or(&0);
    hdr.data_crc32 = crc32c::crc32c(payload);
    hdr.file_uuid = file_uuid;
    hdr.sequence_number = tile_id as u32;
    for &k in filter_keys {
        s3a_simd::bloom_filter_insert(&mut hdr.filter.bits, k, hdr.filter.hash_seed);
    }
    hdr.header_crc32 = compute_tile_header_crc32(&hdr);
    if packed {
        writer.write_packed_hyper_tile(&hdr, payload)?;
    } else {
        writer.write_raw_hyper_tile(&hdr, payload)?;
    }
    Ok(())
}

fn write_mark_tile(
    writer: &mut TileWriter,
    packed: bool,
    marks: &[MarkRecord],
    tile_id: u64,
    file_uuid: [u64; 2],
) -> io::Result<()> {
    let payload = cast_slice::<MarkRecord, u8>(marks);
    let mut hdr = HyperTileHeader::new(tile_id, TileType::MARKS);
    hdr.record_count = marks.len() as u32;
    hdr.payload_bytes = payload.len() as u32;
    hdr.min_timestamp = FIXED_DETERMINISTIC_TS;
    hdr.max_timestamp = FIXED_DETERMINISTIC_TS;
    hdr.data_crc32 = crc32c::crc32c(payload);
    hdr.file_uuid = file_uuid;
    hdr.sequence_number = tile_id as u32;
    hdr.header_crc32 = compute_tile_header_crc32(&hdr);
    if packed {
        writer.write_packed_hyper_tile(&hdr, payload)?;
    } else {
        writer.write_raw_hyper_tile(&hdr, payload)?;
    }
    Ok(())
}

/// Generates a deterministic S3A archive and matching JSONL baseline from `opts.seed`.
pub fn generate_fixture(out_dir: &Path, opts: &FixtureOptions) -> io::Result<FixtureInfo> {
    if opts.record_count == 0 || opts.records_per_tile == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "record_count and records_per_tile must be >= 1",
        ));
    }
    fs::create_dir_all(out_dir)?;

    let archive_path = out_dir.join(format!(
        "bench_{}_{}_{}.s3a",
        opts.layout.as_str(),
        opts.record_count,
        opts.seed
    ));
    let jsonl_path = out_dir.join(format!("bench_{}_{}.jsonl", opts.record_count, opts.seed));

    let mut rng = SplitMix64(opts.seed);
    let file_uuid = [rng.next_u64() | 1, rng.next_u64() | 1];

    let mut writer = if opts.layout.uses_manifest_slots() {
        TileWriter::create_with_manifest_slots_and_uuid(&archive_path, file_uuid)?
    } else {
        TileWriter::create_with_uuid(&archive_path, file_uuid)?
    };
    writer.enable_addon(ADDON_EDU)?;

    let withheld_idx = (opts.record_count / 4).max(1).min(opts.record_count - 2);
    let middle_idx = opts.record_count / 2;
    let last_idx = opts.record_count - 1;

    let mut first_record = (0u64, String::new());
    let mut middle_record = (0u64, String::new());
    let mut last_record = (0u64, String::new());
    let mut withheld_key = 0u64;
    let mut withheld_doi = String::new();
    let mut withheld_target: Option<(u64, u32)> = None;

    let mut jsonl_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&jsonl_path)?;

    let mut tile_recs = Vec::with_capacity(opts.records_per_tile);
    let mut tile_keys = Vec::with_capacity(opts.records_per_tile);
    let mut tile_dois = Vec::with_capacity(opts.records_per_tile);
    let mut next_tile_id = 1u64;
    let mut data_tile_count = 0usize;

    for i in 0..opts.record_count {
        let paper_id = 1_000 + i as u64;
        let doi = format!("10.5555/s3a.{:08x}.{:06}", opts.seed as u32, i);
        let doi_hash = hash_iri(&doi);
        let digest = rng.next_bytes_32();
        let fetched_at = FIXED_DETERMINISTIC_TS + i as u64;
        let rec = CitationFingerprintRecord::new(
            paper_id,
            doi_hash,
            digest,
            CONTENT_KIND_PDF,
            1,
            fetched_at,
            doi_hash ^ 0xA5A5,
        );
        let rec_idx_in_tile = tile_recs.len() as u32;
        tile_recs.push(rec);
        tile_keys.push(paper_id);
        tile_dois.push(doi_hash);

        let is_withheld = i == withheld_idx;
        if i == 0 {
            first_record = (paper_id, doi.clone());
        }
        if i == middle_idx {
            middle_record = (paper_id, doi.clone());
        }
        if i == last_idx {
            last_record = (paper_id, doi.clone());
        }
        if is_withheld {
            withheld_key = paper_id;
            withheld_doi = doi.clone();
            withheld_target = Some((next_tile_id, rec_idx_in_tile));
        }

        let row = JsonlRow {
            paper_id,
            doi,
            doi_hash,
            content_sha256: hex::encode(digest),
            fetched_at,
            withheld: is_withheld,
        };
        serde_json::to_writer(&mut jsonl_file, &row)
            .map_err(|e| io::Error::other(e.to_string()))?;
        jsonl_file.write_all(b"\n")?;

        if tile_recs.len() == opts.records_per_tile || i + 1 == opts.record_count {
            write_record_tile(
                &mut writer,
                opts.layout.is_packed(),
                &tile_recs,
                &tile_keys,
                &tile_dois,
                next_tile_id,
                file_uuid,
            )?;
            next_tile_id += 1;
            data_tile_count += 1;
            tile_recs.clear();
            tile_keys.clear();
            tile_dois.clear();
        }
    }
    jsonl_file.flush()?;

    if let Some((target_tile_id, rec_idx)) = withheld_target {
        let mark = MarkRecord::new(
            ScholarTileType::ACADEMIC_PAPERS,
            target_tile_id,
            rec_idx,
            writer.generation(),
            MARK_CONSENT_WITHDRAWN,
            MARK_SET,
            FIXED_DETERMINISTIC_TS,
            0xC05E_0001,
        );
        write_mark_tile(
            &mut writer,
            opts.layout.is_packed(),
            &[mark],
            next_tile_id,
            file_uuid,
        )?;
    }
    drop(writer);

    normalize_unsealed_header_timestamps(&archive_path, FIXED_DETERMINISTIC_TS)?;

    if opts.layout.is_sealed() {
        let raw = fs::read(&archive_path)?;
        let seal_opts = SealOptionsV2 {
            enable_parity: false,
            k: 16,
            m: 2,
            prev_seal_hash: [0u8; 32],
            seal_generation: 1,
            write_manifest: false,
            embed_spec: false,
            title: None,
            creator: None,
            record_roots: false,
            about: false,
        };
        let sealed = seal_buffer_v2(&raw, &seal_opts)?;
        fs::write(&archive_path, sealed)?;
    }

    let archive_bytes = fs::metadata(&archive_path)?.len();
    let jsonl_bytes = fs::metadata(&jsonl_path)?.len();
    Ok(FixtureInfo {
        archive_path,
        jsonl_path,
        archive_bytes,
        jsonl_bytes,
        first_record,
        middle_record,
        last_record,
        withheld_key,
        withheld_doi,
        data_tile_count,
        total_tile_count: data_tile_count + 1,
    })
}

fn resolve_active_header_with_recovery(
    header_buf: &[u8],
) -> Result<(FileHeader, Option<u64>), String> {
    let slot_a: FileHeader = pod_read_unaligned(
        &header_buf[FILE_HEADER_SLOT_A_OFFSET..FILE_HEADER_SLOT_A_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let slot_b: FileHeader = pod_read_unaligned(
        &header_buf[FILE_HEADER_SLOT_B_OFFSET..FILE_HEADER_SLOT_B_OFFSET + FILE_HEADER_SLOT_SIZE],
    );
    let has_mnf = (verify_header_slot(&slot_a) && slot_a.has_manifest_slots())
        || (verify_header_slot(&slot_b) && slot_b.has_manifest_slots())
        || (&header_buf[MANIFEST_SLOT_A_OFFSET..MANIFEST_SLOT_A_OFFSET + 8]
            == s3a_core::MANIFEST_SLOT_MAGIC.as_slice())
        || (&header_buf[MANIFEST_SLOT_B_OFFSET..MANIFEST_SLOT_B_OFFSET + 8]
            == s3a_core::MANIFEST_SLOT_MAGIC.as_slice());

    if has_mnf {
        let (ms, status) =
            s3a_engine::resolve_manifest_slots(header_buf).map_err(|e| e.to_string())?;
        let mut h = if verify_header_slot(&slot_a) {
            slot_a
        } else if verify_header_slot(&slot_b) {
            slot_b
        } else {
            FileHeader::with_commit(
                ms.tile_count,
                ms.generation,
                ms.commit_timestamp,
                ms.commit_timestamp,
            )
        };
        h.generation = ms.generation;
        h.tile_count = ms.tile_count;
        h.flags |= FLAG_MANIFEST_SLOTS;
        if ms.is_packed() {
            h.flags |= FLAG_PACKED_SLOTS;
        }
        h.check_layout_fields().map_err(|e| e.to_string())?;
        let recovered = match status {
            ManifestRecoveryStatus::RecoveredToPreviousGeneration {
                recovered_generation,
                ..
            } => Some(recovered_generation),
            ManifestRecoveryStatus::NotEnabled | ManifestRecoveryStatus::Active { .. } => None,
        };
        let _ = verify_manifest_slot(&ms);
        return Ok((h, recovered));
    }

    let (h, _) = s3a_engine::resolve_active_header(&slot_a, &slot_b).map_err(|e| e.to_string())?;
    Ok((h, None))
}

fn verify_tile_bytes(
    hdr: &HyperTileHeader,
    payload: &[u8],
    expected_sha256: Option<&[u8; 32]>,
) -> Result<(), String> {
    check_tile_header_crc(hdr).map_err(|e| e.to_string())?;
    let actual_crc = crc32c::crc32c(payload);
    if actual_crc != hdr.data_crc32 {
        return Err(format!(
            "data CRC mismatch: expected 0x{:08x}, got 0x{:08x}",
            hdr.data_crc32, actual_crc
        ));
    }
    if let Some(exp) = expected_sha256 {
        let got: [u8; 32] = Sha256::digest(payload).into();
        if &got != exp {
            return Err("sealed payload SHA-256 mismatch".to_string());
        }
    }
    Ok(())
}

fn is_record_withheld(marks: &[MarkRecord], tile_type: u32, tile_id: u64, record_idx: u32) -> bool {
    let mut withheld = false;
    for m in marks {
        if m.mark_kind == MARK_CONSENT_WITHDRAWN
            && m.target_tile_type == tile_type
            && m.target_tile_id == tile_id
            && (m.record_index == record_idx || m.record_index == MARK_TARGET_ALL_RECORDS)
        {
            if m.set_or_clear == MARK_SET {
                withheld = true;
            } else if m.set_or_clear == MARK_CLEAR {
                withheld = false;
            }
        }
    }
    withheld
}

fn load_marks_from_ranges(
    rr: &mut RangeReader,
    mark_spans: &[(u64, u64)],
    verify: bool,
) -> Result<(Vec<MarkRecord>, u64), String> {
    let mut marks = Vec::new();
    let mut verify_us = 0u64;
    for &(off, len) in mark_spans {
        let tile = rr
            .read_range(off, len as usize)
            .map_err(|e| e.to_string())?;
        if tile.len() < HYPER_TILE_HEADER_SIZE {
            return Err("mark tile truncated".to_string());
        }
        let hdr: HyperTileHeader = pod_read_unaligned(&tile[..HYPER_TILE_HEADER_SIZE]);
        let plen = hdr.payload_bytes as usize;
        let payload = &tile[HYPER_TILE_HEADER_SIZE..HYPER_TILE_HEADER_SIZE + plen];
        if verify {
            let tv = Instant::now();
            verify_tile_bytes(&hdr, payload, None)?;
            verify_us += tv.elapsed().as_micros() as u64;
        }
        let recs: &[MarkRecord] = cast_slice(payload);
        marks.extend_from_slice(recs);
    }
    Ok((marks, verify_us))
}

fn match_record_in_payload(payload: &[u8], key: &LookupKey) -> Option<(u32, u64)> {
    let recs: &[CitationFingerprintRecord] = cast_slice(payload);
    for (idx, r) in recs.iter().enumerate() {
        let matched = match key {
            LookupKey::PaperId(k) => r.paper_id == *k,
            LookupKey::Doi(doi) => r.doi_hash == hash_iri(doi),
        };
        if matched && r.is_active() {
            return Some((idx as u32, r.paper_id));
        }
    }
    None
}

fn is_sealed_v2_tail(rr: &mut RangeReader) -> bool {
    if rr.file_len() < (FILE_HEADER_SIZE + s3a_core::SEALED_ENDCAP_SIZE) as u64 {
        return false;
    }
    matches!(
        rr.read_range(rr.file_len() - 64, 8),
        Ok(b) if b.as_slice() == s3a_core::SEALED_ENDCAP_MAGIC_V2.as_slice()
    )
}

/// Runs one selective S3A point lookup (`LocalFile` or `RangeSim`).
pub fn lookup_s3a(
    archive_path: &Path,
    mode: LookupMode,
    key: &LookupKey,
    verify: bool,
) -> io::Result<LookupResult> {
    let t_total = Instant::now();
    let t_open = Instant::now();
    let mut rr = RangeReader::open(archive_path)?;
    let archive_bytes = rr.file_len();
    let header_buf = rr.read_range(0, FILE_HEADER_SIZE)?;
    let (active_hdr, recovered_generation) = match resolve_active_header_with_recovery(&header_buf)
    {
        Ok(v) => v,
        Err(e) => {
            return Ok(LookupResult {
                ok: false,
                outcome: LookupOutcome::VerifyFailed,
                matched_paper_id: None,
                recovered_generation: None,
                open_us: t_open.elapsed().as_micros() as u64,
                skip_us: 0,
                extract_us: 0,
                verify_us: 0,
                internal_total_us: t_total.elapsed().as_micros() as u64,
                archive_bytes,
                bytes_read: rr.bytes_read(),
                range_requests: rr.range_requests(),
                slabs_total: 0,
                slabs_touched: 0,
                slabs_skipped: 0,
                error: Some(e),
            });
        }
    };
    let open_us = t_open.elapsed().as_micros() as u64;

    // Stage 2: Descriptor/zonemap/Bloom read -> select candidate slabs.
    let t_skip = Instant::now();
    let mut candidates: Vec<(u64, u64, Option<[u8; 32]>)> = Vec::new();
    let mut mark_spans: Vec<(u64, u64)> = Vec::new();
    let mut slabs_total = 0usize;
    let mut slabs_skipped = 0usize;
    let mut verify_us_accum = 0u64;

    let sealed_v2 = is_sealed_v2_tail(&mut rr);
    if sealed_v2 {
        let index_res = read_sealed_index_v2(&mut rr, archive_bytes);
        let (_endcap, _idx_hdr, entries): (_, _, Vec<SealedTileIndexEntry>) = match index_res {
            Ok(v) => v,
            Err(e) => {
                return Ok(LookupResult {
                    ok: false,
                    outcome: LookupOutcome::VerifyFailed,
                    matched_paper_id: None,
                    recovered_generation,
                    open_us,
                    skip_us: t_skip.elapsed().as_micros() as u64,
                    extract_us: 0,
                    verify_us: 0,
                    internal_total_us: t_total.elapsed().as_micros() as u64,
                    archive_bytes,
                    bytes_read: rr.bytes_read(),
                    range_requests: rr.range_requests(),
                    slabs_total: 0,
                    slabs_touched: 0,
                    slabs_skipped: 0,
                    error: Some(e.to_string()),
                });
            }
        };

        for e in &entries {
            if e.type_id == TileType::MARKS {
                mark_spans.push((e.offset, e.length));
                continue;
            }
            if e.type_id != ScholarTileType::ACADEMIC_PAPERS {
                continue;
            }
            slabs_total += 1;
            match key {
                LookupKey::PaperId(k) => {
                    if *k < e.min_key || *k > e.max_key {
                        slabs_skipped += 1;
                        continue;
                    }
                    candidates.push((e.offset, e.length, Some(e.payload_hash)));
                }
                LookupKey::Doi(doi) => {
                    let hdr_bytes = rr.read_range(e.offset, HYPER_TILE_HEADER_SIZE)?;
                    let hdr: HyperTileHeader = pod_read_unaligned(&hdr_bytes);
                    if can_reject_tile_bloom(&hdr, hash_iri(doi)) {
                        slabs_skipped += 1;
                        continue;
                    }
                    candidates.push((e.offset, e.length, Some(e.payload_hash)));
                }
            }
        }
    } else {
        // Unsealed archive: read only 512-byte tile headers to skip payload bodies.
        let packed = active_hdr.is_packed_slots() && !active_hdr.is_edge_profile();
        let mut off = FILE_HEADER_SIZE as u64;
        for _ in 0..active_hdr.tile_count {
            if off + HYPER_TILE_HEADER_SIZE as u64 > archive_bytes {
                break;
            }
            let hdr_bytes = rr.read_range(off, HYPER_TILE_HEADER_SIZE)?;
            let hdr: HyperTileHeader = pod_read_unaligned(&hdr_bytes);
            let slot_len = if packed {
                packed_slot_size(hdr.payload_bytes as usize).unwrap_or(HYPER_TILE_SIZE) as u64
            } else {
                HYPER_TILE_SIZE as u64
            };
            if hdr.tile_type == TileType::MARKS {
                mark_spans.push((off, slot_len));
            } else if hdr.tile_type == ScholarTileType::ACADEMIC_PAPERS {
                slabs_total += 1;
                let skip = match key {
                    LookupKey::PaperId(k) => can_reject_tile_time(&hdr, *k, *k),
                    LookupKey::Doi(doi) => can_reject_tile_bloom(&hdr, hash_iri(doi)),
                };
                if skip {
                    slabs_skipped += 1;
                } else {
                    candidates.push((off, slot_len, None));
                }
            }
            off += slot_len;
        }
    }
    let skip_us = t_skip.elapsed().as_micros() as u64;

    // Stage 3 & 4: Selective slab extract + integrity verify.
    let mut extract_us = 0u64;
    let mut slabs_touched = 0usize;
    let mut found_hit: Option<(u64, u32, u64)> = None;

    for (off, len, exp_sha) in candidates {
        let te = Instant::now();
        let tile = rr.read_range(off, len as usize)?;
        extract_us += te.elapsed().as_micros() as u64;
        slabs_touched += 1;

        if tile.len() < HYPER_TILE_HEADER_SIZE {
            return Ok(LookupResult {
                ok: false,
                outcome: LookupOutcome::VerifyFailed,
                matched_paper_id: None,
                recovered_generation,
                open_us,
                skip_us,
                extract_us,
                verify_us: verify_us_accum,
                internal_total_us: t_total.elapsed().as_micros() as u64,
                archive_bytes,
                bytes_read: rr.bytes_read(),
                range_requests: rr.range_requests(),
                slabs_total,
                slabs_touched,
                slabs_skipped,
                error: Some("candidate slab truncated".to_string()),
            });
        }
        let hdr: HyperTileHeader = pod_read_unaligned(&tile[..HYPER_TILE_HEADER_SIZE]);
        let plen = hdr.payload_bytes as usize;
        if HYPER_TILE_HEADER_SIZE + plen > tile.len() {
            return Ok(LookupResult {
                ok: false,
                outcome: LookupOutcome::VerifyFailed,
                matched_paper_id: None,
                recovered_generation,
                open_us,
                skip_us,
                extract_us,
                verify_us: verify_us_accum,
                internal_total_us: t_total.elapsed().as_micros() as u64,
                archive_bytes,
                bytes_read: rr.bytes_read(),
                range_requests: rr.range_requests(),
                slabs_total,
                slabs_touched,
                slabs_skipped,
                error: Some("candidate slab payload_bytes out of bounds".to_string()),
            });
        }
        let payload = &tile[HYPER_TILE_HEADER_SIZE..HYPER_TILE_HEADER_SIZE + plen];

        if verify {
            let tv = Instant::now();
            if let Err(err) = verify_tile_bytes(&hdr, payload, exp_sha.as_ref()) {
                verify_us_accum += tv.elapsed().as_micros() as u64;
                return Ok(LookupResult {
                    ok: false,
                    outcome: LookupOutcome::VerifyFailed,
                    matched_paper_id: None,
                    recovered_generation,
                    open_us,
                    skip_us,
                    extract_us,
                    verify_us: verify_us_accum,
                    internal_total_us: t_total.elapsed().as_micros() as u64,
                    archive_bytes,
                    bytes_read: rr.bytes_read(),
                    range_requests: rr.range_requests(),
                    slabs_total,
                    slabs_touched,
                    slabs_skipped,
                    error: Some(err),
                });
            }
            verify_us_accum += tv.elapsed().as_micros() as u64;
        }

        if let Some((rec_idx, paper_id)) = match_record_in_payload(payload, key) {
            found_hit = Some((hdr.tile_id, rec_idx, paper_id));
            break;
        }
    }

    let (outcome, matched_paper_id) = if let Some((tile_id, rec_idx, paper_id)) = found_hit {
        let te = Instant::now();
        let marks_res = load_marks_from_ranges(&mut rr, &mark_spans, verify);
        extract_us += te.elapsed().as_micros() as u64;
        match marks_res {
            Ok((marks, mv_us)) => {
                verify_us_accum += mv_us;
                if is_record_withheld(&marks, ScholarTileType::ACADEMIC_PAPERS, tile_id, rec_idx) {
                    (LookupOutcome::Withheld, None)
                } else {
                    (LookupOutcome::Found, Some(paper_id))
                }
            }
            Err(err) => {
                return Ok(LookupResult {
                    ok: false,
                    outcome: LookupOutcome::VerifyFailed,
                    matched_paper_id: None,
                    recovered_generation,
                    open_us,
                    skip_us,
                    extract_us,
                    verify_us: verify_us_accum,
                    internal_total_us: t_total.elapsed().as_micros() as u64,
                    archive_bytes,
                    bytes_read: rr.bytes_read(),
                    range_requests: rr.range_requests(),
                    slabs_total,
                    slabs_touched,
                    slabs_skipped,
                    error: Some(err),
                });
            }
        }
    } else {
        (LookupOutcome::NotFound, None)
    };

    let _ = mode;
    Ok(LookupResult {
        ok: true,
        outcome,
        matched_paper_id,
        recovered_generation,
        open_us,
        skip_us,
        extract_us,
        verify_us: verify_us_accum,
        internal_total_us: t_total.elapsed().as_micros() as u64,
        archive_bytes,
        bytes_read: rr.bytes_read(),
        range_requests: rr.range_requests(),
        slabs_total,
        slabs_touched,
        slabs_skipped,
        error: None,
    })
}

/// Baseline 1: Full unpack (read entire archive byte-for-byte, verify CRCs, scan all tiles).
pub fn lookup_full_unpack(
    archive_path: &Path,
    key: &LookupKey,
    verify: bool,
) -> io::Result<LookupResult> {
    let t_total = Instant::now();
    let t_open = Instant::now();
    let bytes = fs::read(archive_path)?;
    let archive_bytes = bytes.len() as u64;
    if bytes.len() < FILE_HEADER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "archive smaller than header",
        ));
    }
    let (active_hdr, recovered_generation) =
        resolve_active_header_with_recovery(&bytes[..FILE_HEADER_SIZE])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let open_us = t_open.elapsed().as_micros() as u64;

    let t_ext = Instant::now();
    let packed = active_hdr.is_packed_slots() && !active_hdr.is_edge_profile();
    let mut off = FILE_HEADER_SIZE;
    let mut slabs_total = 0usize;
    let mut slabs_touched = 0usize;
    let mut verify_us = 0u64;
    let mut marks = Vec::new();
    let mut hit: Option<(u64, u32, u64)> = None;

    for _ in 0..active_hdr.tile_count {
        if off + HYPER_TILE_HEADER_SIZE > bytes.len() {
            break;
        }
        let hdr: HyperTileHeader = pod_read_unaligned(&bytes[off..off + HYPER_TILE_HEADER_SIZE]);
        let slot_len = if packed {
            packed_slot_size(hdr.payload_bytes as usize).unwrap_or(HYPER_TILE_SIZE)
        } else {
            HYPER_TILE_SIZE
        };
        if off + slot_len > bytes.len() {
            break;
        }
        let plen = hdr.payload_bytes as usize;
        let payload = &bytes[off + HYPER_TILE_HEADER_SIZE..off + HYPER_TILE_HEADER_SIZE + plen];
        slabs_total += 1;
        slabs_touched += 1;

        if verify {
            let tv = Instant::now();
            if let Err(err) = verify_tile_bytes(&hdr, payload, None) {
                verify_us += tv.elapsed().as_micros() as u64;
                return Ok(LookupResult {
                    ok: false,
                    outcome: LookupOutcome::VerifyFailed,
                    matched_paper_id: None,
                    recovered_generation,
                    open_us,
                    skip_us: 0,
                    extract_us: t_ext.elapsed().as_micros() as u64,
                    verify_us,
                    internal_total_us: t_total.elapsed().as_micros() as u64,
                    archive_bytes,
                    bytes_read: archive_bytes,
                    range_requests: 1,
                    slabs_total,
                    slabs_touched,
                    slabs_skipped: 0,
                    error: Some(err),
                });
            }
            verify_us += tv.elapsed().as_micros() as u64;
        }

        if hdr.tile_type == TileType::MARKS {
            marks.extend_from_slice(cast_slice::<u8, MarkRecord>(payload));
        } else if hdr.tile_type == ScholarTileType::ACADEMIC_PAPERS && hit.is_none() {
            if let Some((rec_idx, paper_id)) = match_record_in_payload(payload, key) {
                hit = Some((hdr.tile_id, rec_idx, paper_id));
            }
        }
        off += slot_len;
    }
    let extract_us = t_ext.elapsed().as_micros() as u64;

    let (outcome, matched_paper_id) = match hit {
        Some((tid, idx, pid)) => {
            if is_record_withheld(&marks, ScholarTileType::ACADEMIC_PAPERS, tid, idx) {
                (LookupOutcome::Withheld, None)
            } else {
                (LookupOutcome::Found, Some(pid))
            }
        }
        None => (LookupOutcome::NotFound, None),
    };

    Ok(LookupResult {
        ok: true,
        outcome,
        matched_paper_id,
        recovered_generation,
        open_us,
        skip_us: 0,
        extract_us,
        verify_us,
        internal_total_us: t_total.elapsed().as_micros() as u64,
        archive_bytes,
        bytes_read: archive_bytes,
        range_requests: 1,
        slabs_total,
        slabs_touched,
        slabs_skipped: 0,
        error: None,
    })
}

/// Baseline 2: linear JSONL scan over the same records.
pub fn lookup_jsonl_scan(jsonl_path: &Path, key: &LookupKey) -> io::Result<LookupResult> {
    let t_total = Instant::now();
    let file = File::open(jsonl_path)?;
    let archive_bytes = file.metadata()?.len();
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut bytes_read = 0u64;
    let mut outcome = LookupOutcome::NotFound;
    let mut matched = None;

    while reader.read_line(&mut line)? > 0 {
        bytes_read += line.len() as u64;
        let row: JsonlRow = serde_json::from_str(&line)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let is_match = match key {
            LookupKey::PaperId(k) => row.paper_id == *k,
            LookupKey::Doi(doi) => row.doi == *doi,
        };
        if is_match {
            if row.withheld {
                outcome = LookupOutcome::Withheld;
                matched = None;
            } else {
                outcome = LookupOutcome::Found;
                matched = Some(row.paper_id);
            }
            break;
        }
        line.clear();
    }

    Ok(LookupResult {
        ok: true,
        outcome,
        matched_paper_id: matched,
        recovered_generation: None,
        open_us: 0,
        skip_us: 0,
        extract_us: t_total.elapsed().as_micros() as u64,
        verify_us: 0,
        internal_total_us: t_total.elapsed().as_micros() as u64,
        archive_bytes,
        bytes_read,
        range_requests: 1,
        slabs_total: 1,
        slabs_touched: 1,
        slabs_skipped: 0,
        error: None,
    })
}

/// Renders a human-readable Markdown summary strictly from a `BenchReceipt`.
pub fn render_markdown_report(receipt: &BenchReceipt) -> String {
    let mut out = String::new();
    out.push_str("# NA-20 Cold-Reader Point-Lookup Benchmark Report\n\n");
    out.push_str(&format!(
        "- **Schema:** `{}` (v{})\n",
        receipt.schema, receipt.schema_version
    ));
    out.push_str(&format!(
        "- **Generated (UTC):** {}\n",
        receipt.generated_utc
    ));
    out.push_str(&format!(
        "- **Machine:** {} / {} / {} ({} cores)\n",
        receipt.machine.os,
        receipt.machine.arch,
        receipt.machine.cpu_model,
        receipt.machine.cpu_cores
    ));
    out.push_str(&format!(
        "- **Filesystem / Storage:** `{}` ({})\n",
        receipt.machine.filesystem, receipt.machine.storage_note
    ));
    out.push_str(&format!(
        "- **Build Profile / Toolchain:** `{}` / `{}`\n",
        receipt.machine.build_profile, receipt.machine.rustc_version
    ));
    out.push_str(&format!(
        "- **Cache State:** {} (`drop_caches` available: `{}`) — {}\n",
        receipt.cache_state.label,
        receipt.cache_state.drop_caches_available,
        receipt.cache_state.note
    ));
    out.push_str(&format!(
        "- **SQLite Baseline:** {}\n\n",
        receipt.sqlite_baseline_note
    ));

    out.push_str("## Method & Limits\n\n");
    out.push_str(
        "- **`range_sim` is a simulation**: it wraps byte-range reads and counts requests and bytes served, NOT object-storage network latency.\n",
    );
    out.push_str(
        "- **Cold process ≠ cold OS page cache**: each cold trial spawns a fresh OS process, but when `drop_caches` is not permitted, the OS page cache state is warm-or-unknown.\n",
    );
    out.push_str(
        "- **One machine ≠ every machine**: numbers below apply only to the stated hardware, filesystem, and build profile.\n",
    );
    out.push_str(
        "- **Target bar (`sub-millisecond`)**: sub-millisecond is the external article's bar, not a claim S3A makes unless a receipt on stated hardware earns it.\n\n",
    );

    out.push_str("## Results\n\n");
    out.push_str("| Config | Layout | Access | By | Pos | Verify | Cache | Records | Trials (fail) | Wall p50/p90/p99 (us) | Internal p50/p90/p99 (us) | Bytes Read / Archive | Reqs | Slabs Touched / Total (Skip) |\n");
    out.push_str("|---|---|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|\n");

    let mut stage_rows = Vec::new();
    for e in &receipt.entries {
        out.push_str(&format!(
            "| `{}` | `{}` | `{}` | `{}` | `{}` | `{}` | `{}` | {} | {} ({}) | {}/{}/{} | {}/{}/{} | {} / {} | {} | {} / {} ({}) |\n",
            e.name,
            e.layout,
            e.access_path,
            e.lookup_by,
            e.position,
            e.verify,
            e.cache_mode,
            e.record_count,
            e.trials,
            e.failed_trials,
            e.wall_process_us.median_us,
            e.wall_process_us.p90_us,
            e.wall_process_us.p99_us,
            e.internal_total_us.median_us,
            e.internal_total_us.p90_us,
            e.internal_total_us.p99_us,
            e.bytes_read,
            e.archive_bytes,
            e.range_requests,
            e.slabs_touched,
            e.slabs_total,
            e.slabs_skipped,
        ));
        if let (Some(o), Some(s), Some(x), Some(v)) =
            (&e.open_us, &e.skip_us, &e.extract_us, &e.verify_us)
        {
            stage_rows.push(format!(
                "| `{}` | {} | {}/{}/{} | {}/{}/{} | {}/{}/{} | {}/{}/{} |",
                e.name,
                e.trials,
                o.median_us,
                o.p90_us,
                o.p99_us,
                s.median_us,
                s.p90_us,
                s.p99_us,
                x.median_us,
                x.p90_us,
                x.p99_us,
                v.median_us,
                v.p90_us,
                v.p99_us,
            ));
        }
    }

    if !stage_rows.is_empty() {
        out.push_str("\n## Stage Breakdown (median / p90 / p99 in us)\n\n");
        out.push_str("| Config | Trials | Open | Skip (Zonemap/Bloom) | Extract | Verify |\n");
        out.push_str("|---|---:|---:|---:|---:|---:|\n");
        for r in stage_rows {
            out.push_str(&r);
            out.push('\n');
        }
    }

    // Also include a compact note per unique non-empty note
    let mut seen = HashMap::new();
    let mut notes = Vec::new();
    for e in &receipt.entries {
        if !e.note.is_empty() && seen.insert(e.note.clone(), ()).is_none() {
            notes.push(e.note.clone());
        }
    }
    if !notes.is_empty() {
        out.push_str("\n## Notes\n\n");
        for n in notes {
            out.push_str(&format!("- {}\n", n));
        }
    }
    out
}
