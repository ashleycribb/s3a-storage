//! 3Pass visual page records (tile 97, `visual_page`).
//!
//! One record describes a single page: render image bytes, a positioned
//! text layer, page class/markers, and held-overlay refs, plus provenance
//! (source PDF SHA-256, 0-based page index, source record id). Payloads
//! larger than one hyper-tile are split into continuation chunks of the
//! same tile type, following the academic-paper blob pattern. The codec
//! lives in this pack; s3a-core stays database-only.

use std::io;
use std::path::Path;

use bytemuck::{Pod, Zeroable};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use s3a_core::{HyperTileHeader, ADDON_EDU, HYPER_TILE_PAYLOAD_SIZE};
use s3a_engine::{MmapReader, S3ACrudEngine, TileWriter};

use crate::pack::ScholarTileType;

pub const VISUAL_PAGE_LAYOUT_V1: u32 = 1;

pub const PAGE_CLASS_BORN_DIGITAL: u8 = 1;
pub const PAGE_CLASS_SCANNED: u8 = 2;
pub const PAGE_CLASS_BLANK: u8 = 3;

pub const VISUAL_FLAG_HAS_VECTOR: u8 = 1 << 0;
pub const VISUAL_FLAG_HAS_TEXT_LAYER: u8 = 1 << 1;
pub const VISUAL_FLAG_HAS_OCR_HELD: u8 = 1 << 2;

pub const VISUAL_MARKER_NONE: u8 = 0;
pub const VISUAL_MARKER_SCANNED_NO_TEXT_LAYER: u8 = 1;
pub const VISUAL_MARKER_BLANK: u8 = 2;

const PAYLOAD_MAGIC: [u8; 8] = *b"S3AVP01\0";

/// 64-byte chunk header preceding a visual-page payload slice.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq, Eq)]
pub struct VisualPageBlobHeader {
    pub key_hash: u64,
    pub sha256_hash: [u8; 32],
    pub total_bytes: u32,
    pub chunk_index: u16,
    pub total_chunks: u16,
    pub chunk_bytes: u32,
    pub chunk_crc32: u32,
    pub schema_version: u32,
    pub _reserved: u32,
}

impl Default for VisualPageBlobHeader {
    fn default() -> Self {
        Self {
            key_hash: 0,
            sha256_hash: [0u8; 32],
            total_bytes: 0,
            chunk_index: 0,
            total_chunks: 1,
            chunk_bytes: 0,
            chunk_crc32: 0,
            schema_version: VISUAL_PAGE_LAYOUT_V1,
            _reserved: 0,
        }
    }
}

/// One absolutely positioned text span in millionths of the page edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualTextSpan {
    pub left_micro: i32,
    pub top_micro: i32,
    pub right_micro: i32,
    pub bottom_micro: i32,
    pub font_size_milli: u32,
    pub text: String,
}

/// A held-overlay reference: box, origin, reason, and held block id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualHeldOverlay {
    pub left_micro: i32,
    pub top_micro: i32,
    pub right_micro: i32,
    pub bottom_micro: i32,
    pub origin: u8,
    pub reason: String,
    pub block_id: String,
}

/// One 3Pass visual page to store or read from tile 97.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualPage {
    pub source_pdf_sha256: [u8; 32],
    pub page_index: u32,
    pub source_record_id: [u8; 16],
    pub page_class: u8,
    pub flags: u8,
    pub marker: u8,
    pub render_width_px: u32,
    pub render_height_px: u32,
    pub render_scale_milli: u32,
    pub render_image: Vec<u8>,
    pub text_spans: Vec<VisualTextSpan>,
    pub held_overlays: Vec<VisualHeldOverlay>,
}

#[derive(Debug)]
pub enum VisualPageError {
    MissingProvenance { field: &'static str },
    AddonRequired { addon_mask: u32, archive_mask: u32 },
    InvalidPageClass { got: u8 },
    InvalidMarker { got: u8 },
    InvalidScale { got: u32 },
    EmptyRender,
    InvalidDimensions,
    Io(io::Error),
    Corrupt { reason: String },
}

impl std::fmt::Display for VisualPageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VisualPageError::MissingProvenance { field } => {
                write!(f, "missing provenance: {field} must be provided (no invented default)")
            }
            VisualPageError::AddonRequired {
                addon_mask,
                archive_mask,
            } => write!(
                f,
                "tile 97 visual_page requires addon 0x{addon_mask:04x} (ADDON_EDU); archive addon_mask is 0x{archive_mask:04x}"
            ),
            VisualPageError::InvalidPageClass { got } => {
                write!(f, "invalid page class {got} (expected 1=born_digital, 2=scanned, 3=blank)")
            }
            VisualPageError::InvalidMarker { got } => {
                write!(f, "invalid visual marker {got}")
            }
            VisualPageError::InvalidScale { got } => {
                write!(f, "invalid render scale {got} (render_scale_milli must be > 0; no default)")
            }
            VisualPageError::EmptyRender => {
                write!(f, "empty render image is not allowed (blank pages still carry a render)")
            }
            VisualPageError::InvalidDimensions => {
                write!(f, "render width and height must be greater than zero")
            }
            VisualPageError::Io(e) => write!(f, "{e}"),
            VisualPageError::Corrupt { reason } => write!(f, "corrupt visual_page record: {reason}"),
        }
    }
}

impl std::error::Error for VisualPageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            VisualPageError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for VisualPageError {
    fn from(e: io::Error) -> Self {
        VisualPageError::Io(e)
    }
}

impl VisualPage {
    pub fn validate(&self) -> Result<(), VisualPageError> {
        if self.source_pdf_sha256.iter().all(|&b| b == 0) {
            return Err(VisualPageError::MissingProvenance {
                field: "source_pdf_sha256",
            });
        }
        if self.source_record_id.iter().all(|&b| b == 0) {
            return Err(VisualPageError::MissingProvenance {
                field: "source_record_id",
            });
        }
        if self.render_scale_milli == 0 {
            return Err(VisualPageError::InvalidScale {
                got: self.render_scale_milli,
            });
        }
        match self.page_class {
            PAGE_CLASS_BORN_DIGITAL | PAGE_CLASS_SCANNED | PAGE_CLASS_BLANK => {}
            other => return Err(VisualPageError::InvalidPageClass { got: other }),
        }
        match self.marker {
            VISUAL_MARKER_NONE | VISUAL_MARKER_SCANNED_NO_TEXT_LAYER | VISUAL_MARKER_BLANK => {}
            other => return Err(VisualPageError::InvalidMarker { got: other }),
        }
        if self.render_image.is_empty() {
            return Err(VisualPageError::EmptyRender);
        }
        if self.render_width_px == 0 || self.render_height_px == 0 {
            return Err(VisualPageError::InvalidDimensions);
        }
        Ok(())
    }

    fn normalize(&mut self) {
        for span in &mut self.text_spans {
            span.text = span.text.nfc().collect();
        }
        for held in &mut self.held_overlays {
            held.reason = held.reason.nfc().collect();
            held.block_id = held.block_id.nfc().collect();
        }
    }

    fn provenance_key(&self) -> Vec<u8> {
        let mut key = Vec::with_capacity(52);
        key.extend_from_slice(&self.source_pdf_sha256);
        key.extend_from_slice(&self.page_index.to_le_bytes());
        key.extend_from_slice(&self.source_record_id);
        key
    }

    fn encode_payload(&self) -> Result<Vec<u8>, VisualPageError> {
        self.validate()?;
        let mut page = self.clone();
        page.normalize();

        let image_sha256: [u8; 32] = Sha256::digest(&page.render_image).into();
        let mut buf = Vec::new();
        buf.extend_from_slice(&PAYLOAD_MAGIC);
        buf.extend_from_slice(&VISUAL_PAGE_LAYOUT_V1.to_le_bytes());
        buf.extend_from_slice(&page.source_pdf_sha256);
        buf.extend_from_slice(&page.page_index.to_le_bytes());
        buf.extend_from_slice(&page.source_record_id);
        buf.push(page.page_class);
        buf.push(page.flags);
        buf.push(page.marker);
        buf.push(0);
        buf.extend_from_slice(&page.render_width_px.to_le_bytes());
        buf.extend_from_slice(&page.render_height_px.to_le_bytes());
        buf.extend_from_slice(&page.render_scale_milli.to_le_bytes());
        buf.extend_from_slice(&image_sha256);
        buf.extend_from_slice(&(page.render_image.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(page.text_spans.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(page.held_overlays.len() as u32).to_le_bytes());
        buf.extend_from_slice(&page.render_image);
        for span in &page.text_spans {
            buf.extend_from_slice(&span.left_micro.to_le_bytes());
            buf.extend_from_slice(&span.top_micro.to_le_bytes());
            buf.extend_from_slice(&span.right_micro.to_le_bytes());
            buf.extend_from_slice(&span.bottom_micro.to_le_bytes());
            buf.extend_from_slice(&span.font_size_milli.to_le_bytes());
            let text = span.text.as_bytes();
            buf.extend_from_slice(&(text.len() as u32).to_le_bytes());
            buf.extend_from_slice(text);
        }
        for held in &page.held_overlays {
            buf.extend_from_slice(&held.left_micro.to_le_bytes());
            buf.extend_from_slice(&held.top_micro.to_le_bytes());
            buf.extend_from_slice(&held.right_micro.to_le_bytes());
            buf.extend_from_slice(&held.bottom_micro.to_le_bytes());
            buf.push(held.origin);
            buf.extend_from_slice(&[0u8; 3]);
            let reason = held.reason.as_bytes();
            buf.extend_from_slice(&(reason.len() as u32).to_le_bytes());
            buf.extend_from_slice(reason);
            let block = held.block_id.as_bytes();
            buf.extend_from_slice(&(block.len() as u32).to_le_bytes());
            buf.extend_from_slice(block);
        }
        Ok(buf)
    }

    fn decode_payload(bytes: &[u8]) -> Result<VisualPage, VisualPageError> {
        let corrupt = |reason: &str| VisualPageError::Corrupt {
            reason: reason.to_string(),
        };
        if bytes.len() < 8 + 4 + 32 + 4 + 16 + 4 + 12 + 32 + 12 {
            return Err(corrupt("payload shorter than fixed header"));
        }
        let mut off = 0;
        let take = |off: &mut usize, n: usize| -> Result<&[u8], VisualPageError> {
            let end = off.checked_add(n).ok_or_else(|| VisualPageError::Corrupt {
                reason: "offset overflow".into(),
            })?;
            if end > bytes.len() {
                return Err(VisualPageError::Corrupt {
                    reason: "truncated payload".into(),
                });
            }
            let slice = &bytes[*off..end];
            *off = end;
            Ok(slice)
        };
        let magic = take(&mut off, 8)?;
        if magic != PAYLOAD_MAGIC {
            return Err(corrupt("bad magic"));
        }
        let layout = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
        if layout != VISUAL_PAGE_LAYOUT_V1 {
            return Err(corrupt("unsupported layout version"));
        }
        let mut source_pdf_sha256 = [0u8; 32];
        source_pdf_sha256.copy_from_slice(take(&mut off, 32)?);
        let page_index = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
        let mut source_record_id = [0u8; 16];
        source_record_id.copy_from_slice(take(&mut off, 16)?);
        let meta = take(&mut off, 4)?;
        let page_class = meta[0];
        let flags = meta[1];
        let marker = meta[2];
        let render_width_px = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
        let render_height_px = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
        let render_scale_milli = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
        let mut image_sha256 = [0u8; 32];
        image_sha256.copy_from_slice(take(&mut off, 32)?);
        let image_len = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap()) as usize;
        let text_span_count = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap()) as usize;
        let held_count = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap()) as usize;
        let render_image = take(&mut off, image_len)?.to_vec();
        let actual_image_sha: [u8; 32] = Sha256::digest(&render_image).into();
        if actual_image_sha != image_sha256 {
            return Err(corrupt("render image sha256 mismatch"));
        }
        let mut text_spans = Vec::with_capacity(text_span_count);
        for _ in 0..text_span_count {
            let left_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let top_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let right_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let bottom_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let font_size_milli = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let text_len = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap()) as usize;
            let text_bytes = take(&mut off, text_len)?;
            let text = std::str::from_utf8(text_bytes)
                .map_err(|_| corrupt("text span is not UTF-8"))?
                .to_string();
            text_spans.push(VisualTextSpan {
                left_micro,
                top_micro,
                right_micro,
                bottom_micro,
                font_size_milli,
                text,
            });
        }
        let mut held_overlays = Vec::with_capacity(held_count);
        for _ in 0..held_count {
            let left_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let top_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let right_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let bottom_micro = i32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap());
            let origin_pad = take(&mut off, 4)?;
            let origin = origin_pad[0];
            let reason_len = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap()) as usize;
            let reason_bytes = take(&mut off, reason_len)?;
            let reason = std::str::from_utf8(reason_bytes)
                .map_err(|_| corrupt("held reason is not UTF-8"))?
                .to_string();
            let block_len = u32::from_le_bytes(take(&mut off, 4)?.try_into().unwrap()) as usize;
            let block_bytes = take(&mut off, block_len)?;
            let block_id = std::str::from_utf8(block_bytes)
                .map_err(|_| corrupt("held block id is not UTF-8"))?
                .to_string();
            held_overlays.push(VisualHeldOverlay {
                left_micro,
                top_micro,
                right_micro,
                bottom_micro,
                origin,
                reason,
                block_id,
            });
        }
        if off != bytes.len() {
            return Err(corrupt("trailing bytes after visual page payload"));
        }
        let page = VisualPage {
            source_pdf_sha256,
            page_index,
            source_record_id,
            page_class,
            flags,
            marker,
            render_width_px,
            render_height_px,
            render_scale_milli,
            render_image,
            text_spans,
            held_overlays,
        };
        page.validate()?;
        Ok(page)
    }

    fn put_to_writer(&self, writer: &mut TileWriter) -> Result<(), VisualPageError> {
        let payload = self.encode_payload()?;
        let sha256_hash: [u8; 32] = Sha256::digest(&payload).into();
        let key_hash = crc32c::crc32c(&self.provenance_key()) as u64;
        let total_bytes = payload.len() as u32;
        let hdr_size = std::mem::size_of::<VisualPageBlobHeader>();
        let max_chunk = HYPER_TILE_PAYLOAD_SIZE
            .checked_sub(hdr_size)
            .ok_or_else(|| VisualPageError::Corrupt {
                reason: "blob header larger than hyper-tile payload".into(),
            })?;
        let total_chunks = ((payload.len() + max_chunk - 1) / max_chunk).max(1) as u16;
        for chunk_idx in 0..total_chunks {
            let start = chunk_idx as usize * max_chunk;
            let end = (start + max_chunk).min(payload.len());
            let chunk_slice = &payload[start..end];
            let blob_hdr = VisualPageBlobHeader {
                key_hash,
                sha256_hash,
                total_bytes,
                chunk_index: chunk_idx,
                total_chunks,
                chunk_bytes: chunk_slice.len() as u32,
                chunk_crc32: crc32c::crc32c(chunk_slice),
                schema_version: VISUAL_PAGE_LAYOUT_V1,
                _reserved: 0,
            };
            let mut tile_payload = Vec::with_capacity(hdr_size + chunk_slice.len());
            tile_payload.extend_from_slice(bytemuck::bytes_of(&blob_hdr));
            tile_payload.extend_from_slice(chunk_slice);
            let mut hdr = HyperTileHeader::new(0, ScholarTileType::VISUAL_PAGE);
            hdr.record_layout_version = VISUAL_PAGE_LAYOUT_V1;
            hdr.payload_bytes = tile_payload.len() as u32;
            hdr.data_crc32 = crc32c::crc32c(&tile_payload);
            writer.write_raw_hyper_tile(&hdr, &tile_payload)?;
        }
        Ok(())
    }
}

/// Append a visual page to an archive. The archive must already have
/// `ADDON_EDU` enabled. Missing files are created, but the addon bit is
/// never invented.
pub fn write_visual_page<P: AsRef<Path>>(
    path: P,
    page: &VisualPage,
) -> Result<(), VisualPageError> {
    page.validate()?;
    let path = path.as_ref();
    if !path.exists() {
        let _ = S3ACrudEngine::open_or_create(path)?;
    }
    let mut writer = TileWriter::open_append(path)?;
    if writer.addon_mask() & ADDON_EDU == 0 {
        return Err(VisualPageError::AddonRequired {
            addon_mask: ADDON_EDU,
            archive_mask: writer.addon_mask(),
        });
    }
    page.put_to_writer(&mut writer)
}

fn collect_visual_pages(path: &Path) -> Result<Vec<(u32, VisualPage)>, VisualPageError> {
    let reader = MmapReader::open(path)?;
    let hdr_size = std::mem::size_of::<VisualPageBlobHeader>();
    let mut chunks: Vec<(u32, VisualPageBlobHeader, Vec<u8>)> = Vec::new();
    for i in 0..reader.tile_count() as usize {
        let Some((header, payload)) = reader.get_tile(i) else {
            continue;
        };
        if header.tile_type != ScholarTileType::VISUAL_PAGE {
            continue;
        }
        if payload.len() < hdr_size {
            return Err(VisualPageError::Corrupt {
                reason: format!("tile {i} visual_page payload shorter than chunk header"),
            });
        }
        let blob_hdr: VisualPageBlobHeader = bytemuck::pod_read_unaligned(&payload[..hdr_size]);
        if blob_hdr.schema_version != VISUAL_PAGE_LAYOUT_V1 {
            return Err(VisualPageError::Corrupt {
                reason: format!(
                    "tile {i} unsupported visual_page schema_version {}",
                    blob_hdr.schema_version
                ),
            });
        }
        if blob_hdr.chunk_bytes as usize + hdr_size > payload.len() {
            return Err(VisualPageError::Corrupt {
                reason: format!("tile {i} chunk_bytes overruns payload"),
            });
        }
        let chunk = payload[hdr_size..hdr_size + blob_hdr.chunk_bytes as usize].to_vec();
        if crc32c::crc32c(&chunk) != blob_hdr.chunk_crc32 {
            return Err(VisualPageError::Corrupt {
                reason: format!("tile {i} chunk crc32 mismatch"),
            });
        }
        chunks.push((i as u32, blob_hdr, chunk));
    }

    // Group complete payload sets by (key_hash, sha256, total_bytes, total_chunks).
    use std::collections::BTreeMap;
    let mut map: BTreeMap<(u64, [u8; 32], u32, u16), (u32, Vec<(u16, Vec<u8>)>)> = BTreeMap::new();
    for (tile_index, hdr, data) in chunks {
        let key = (
            hdr.key_hash,
            hdr.sha256_hash,
            hdr.total_bytes,
            hdr.total_chunks,
        );
        let entry = map.entry(key).or_insert_with(|| (tile_index, Vec::new()));
        entry.0 = entry.0.max(tile_index);
        entry.1.push((hdr.chunk_index, data));
    }

    let mut pages = Vec::new();
    for ((_, sha, total_bytes, total_chunks), (max_index, mut parts)) in map {
        parts.sort_by_key(|(idx, _)| *idx);
        parts.dedup_by_key(|(idx, _)| *idx);
        if parts.len() != total_chunks as usize {
            // Incomplete group: skip rather than invent a partial page.
            continue;
        }
        if parts
            .iter()
            .enumerate()
            .any(|(i, (idx, _))| *idx as usize != i)
        {
            continue;
        }
        let mut payload = Vec::with_capacity(total_bytes as usize);
        for (_, part) in &parts {
            payload.extend_from_slice(part);
        }
        if payload.len() != total_bytes as usize {
            continue;
        }
        let actual: [u8; 32] = Sha256::digest(&payload).into();
        if actual != sha {
            return Err(VisualPageError::Corrupt {
                reason: "reassembled visual_page sha256 mismatch".into(),
            });
        }
        let page = VisualPage::decode_payload(&payload)?;
        pages.push((max_index, page));
    }
    pages.sort_by_key(|(idx, _)| *idx);
    Ok(pages)
}

/// Read the latest complete visual page matching the provenance triple.
pub fn read_visual_page<P: AsRef<Path>>(
    path: P,
    source_pdf_sha256: &[u8; 32],
    page_index: u32,
    source_record_id: &[u8; 16],
) -> Result<Option<VisualPage>, VisualPageError> {
    let pages = collect_visual_pages(path.as_ref())?;
    Ok(pages
        .into_iter()
        .filter(|(_, p)| {
            &p.source_pdf_sha256 == source_pdf_sha256
                && p.page_index == page_index
                && &p.source_record_id == source_record_id
        })
        .map(|(_, p)| p)
        .next_back())
}

/// Read complete visual pages, optionally filtered by source PDF hash,
/// in archive write order (last complete version of each provenance key).
pub fn read_visual_pages<P: AsRef<Path>>(
    path: P,
    source_pdf_sha256: Option<&[u8; 32]>,
) -> Result<Vec<VisualPage>, VisualPageError> {
    let pages = collect_visual_pages(path.as_ref())?;
    let mut latest: Vec<VisualPage> = Vec::new();
    for (_, page) in pages {
        if let Some(want) = source_pdf_sha256 {
            if &page.source_pdf_sha256 != want {
                continue;
            }
        }
        if let Some(existing) = latest.iter_mut().find(|p| {
            p.source_pdf_sha256 == page.source_pdf_sha256
                && p.page_index == page.page_index
                && p.source_record_id == page.source_record_id
        }) {
            *existing = page;
        } else {
            latest.push(page);
        }
    }
    Ok(latest)
}
