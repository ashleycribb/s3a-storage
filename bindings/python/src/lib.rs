//! Python bindings over the reference engine (TILE-SPEC reader + query).
//! Install: `pip install ./bindings/python` (builds with maturin). See bindings/python/README.md.
//!
//! Visual-page write/read (tile 97) is exposed here so 3Pass never writes tiles
//! in Python. The codec lives in `s3a-pack-scholar`.
use pyo3::exceptions::{PyOSError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};
use std::path::Path;

/// Conformance report for an archive, as JSON text (conformance/README.md).
#[pyfunction]
fn read_report_json(path: &str) -> String {
    s3a_spec_vectors::conformance::read_report(Path::new(path)).to_string()
}

/// Merkle inclusion-proof check for a conformance `merkle` case given as JSON text.
#[pyfunction]
fn merkle_report_json(case_json: &str) -> PyResult<String> {
    let v: serde_json::Value =
        serde_json::from_str(case_json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(s3a_spec_vectors::conformance::merkle_report(&v).to_string())
}

/// A read-only, memory-mapped S3A archive.
#[pyclass(module = "s3a._native")]
struct Archive {
    reader: s3a_engine::MmapReader,
}

#[pymethods]
impl Archive {
    #[new]
    fn new(path: &str) -> PyResult<Self> {
        s3a_engine::MmapReader::open(path)
            .map(|reader| Archive { reader })
            .map_err(|e| PyOSError::new_err(format!("{path}: {e}")))
    }

    #[getter]
    fn tile_count(&self) -> u32 {
        self.reader.tile_count()
    }

    #[getter]
    fn generation(&self) -> u64 {
        self.reader.generation()
    }

    /// Live telemetry records with `min_ts <= timestamp <= max_ts`, as
    /// `(timestamp, sensor_id, metric_id, value, flags)` tuples.
    #[pyo3(signature = (min_ts=0, max_ts=u64::MAX))]
    fn query_telemetry(&self, min_ts: u64, max_ts: u64) -> Vec<(u64, u32, u32, f64, u64)> {
        s3a_engine::QuerySieve::new(&self.reader)
            .query_telemetry(min_ts, max_ts, None, None)
            .iter()
            .map(|r| (r.timestamp, r.sensor_id, r.metric_id, r.value, r.flags))
            .collect()
    }
}

fn py_err_from_visual(e: s3a_pack_scholar::VisualPageError) -> PyErr {
    match e {
        s3a_pack_scholar::VisualPageError::Io(io) => PyOSError::new_err(io.to_string()),
        other => PyValueError::new_err(other.to_string()),
    }
}

fn hash32(name: &str, bytes: &[u8]) -> PyResult<[u8; 32]> {
    if bytes.len() != 32 {
        return Err(PyValueError::new_err(format!(
            "{name} must be 32 bytes, got {}",
            bytes.len()
        )));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(bytes);
    Ok(out)
}

fn id16(name: &str, bytes: &[u8]) -> PyResult<[u8; 16]> {
    if bytes.len() != 16 {
        return Err(PyValueError::new_err(format!(
            "{name} must be 16 bytes, got {}",
            bytes.len()
        )));
    }
    let mut out = [0u8; 16];
    out.copy_from_slice(bytes);
    Ok(out)
}

/// Create the archive if needed and enable a capability bit (e.g. ADDON_EDU).
/// The bit is never invented by write_visual_page; callers must request it.
#[pyfunction]
fn enable_addon(path: &str, mask: u32) -> PyResult<()> {
    if mask == 0 {
        return Err(PyValueError::new_err(
            "enable_addon requires a non-zero addon mask",
        ));
    }
    let engine = s3a_engine::S3ACrudEngine::open_or_create(path)
        .map_err(|e| PyOSError::new_err(format!("{path}: {e}")))?;
    engine
        .enable_addon(mask)
        .map_err(|e| PyOSError::new_err(format!("{path}: {e}")))
}

/// Write one 3Pass visual page as tile 97. All provenance arguments are required.
/// text_spans: list of (left_micro, top_micro, right_micro, bottom_micro, font_size_milli, text)
/// held_overlays: list of (left_micro, top_micro, right_micro, bottom_micro, origin, reason, block_id)
#[pyfunction]
#[pyo3(signature = (
    path,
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
    held_overlays
))]
fn write_visual_page(
    path: &str,
    source_pdf_sha256: &[u8],
    page_index: u32,
    source_record_id: &[u8],
    page_class: u8,
    flags: u8,
    marker: u8,
    render_width_px: u32,
    render_height_px: u32,
    render_scale_milli: u32,
    render_image: &[u8],
    text_spans: Vec<(i32, i32, i32, i32, u32, String)>,
    held_overlays: Vec<(i32, i32, i32, i32, u8, String, String)>,
) -> PyResult<()> {
    let page = s3a_pack_scholar::VisualPage {
        source_pdf_sha256: hash32("source_pdf_sha256", source_pdf_sha256)?,
        page_index,
        source_record_id: id16("source_record_id", source_record_id)?,
        page_class,
        flags,
        marker,
        render_width_px,
        render_height_px,
        render_scale_milli,
        render_image: render_image.to_vec(),
        text_spans: text_spans
            .into_iter()
            .map(|t| s3a_pack_scholar::VisualTextSpan {
                left_micro: t.0,
                top_micro: t.1,
                right_micro: t.2,
                bottom_micro: t.3,
                font_size_milli: t.4,
                text: t.5,
            })
            .collect(),
        held_overlays: held_overlays
            .into_iter()
            .map(|t| s3a_pack_scholar::VisualHeldOverlay {
                left_micro: t.0,
                top_micro: t.1,
                right_micro: t.2,
                bottom_micro: t.3,
                origin: t.4,
                reason: t.5,
                block_id: t.6,
            })
            .collect(),
    };
    s3a_pack_scholar::write_visual_page(path, &page).map_err(py_err_from_visual)
}

fn page_to_dict(py: Python<'_>, page: &s3a_pack_scholar::VisualPage) -> PyResult<PyObject> {
    let dict = PyDict::new(py);
    dict.set_item(
        "source_pdf_sha256",
        PyBytes::new(py, &page.source_pdf_sha256),
    )?;
    dict.set_item("page_index", page.page_index)?;
    dict.set_item("source_record_id", PyBytes::new(py, &page.source_record_id))?;
    dict.set_item("page_class", page.page_class)?;
    dict.set_item("flags", page.flags)?;
    dict.set_item("marker", page.marker)?;
    dict.set_item("render_width_px", page.render_width_px)?;
    dict.set_item("render_height_px", page.render_height_px)?;
    dict.set_item("render_scale_milli", page.render_scale_milli)?;
    dict.set_item("render_image", PyBytes::new(py, &page.render_image))?;
    let spans = PyList::empty(py);
    for s in &page.text_spans {
        let item = PyDict::new(py);
        item.set_item("left_micro", s.left_micro)?;
        item.set_item("top_micro", s.top_micro)?;
        item.set_item("right_micro", s.right_micro)?;
        item.set_item("bottom_micro", s.bottom_micro)?;
        item.set_item("font_size_milli", s.font_size_milli)?;
        item.set_item("text", s.text.as_str())?;
        spans.append(item)?;
    }
    dict.set_item("text_spans", spans)?;
    let held = PyList::empty(py);
    for h in &page.held_overlays {
        let item = PyDict::new(py);
        item.set_item("left_micro", h.left_micro)?;
        item.set_item("top_micro", h.top_micro)?;
        item.set_item("right_micro", h.right_micro)?;
        item.set_item("bottom_micro", h.bottom_micro)?;
        item.set_item("origin", h.origin)?;
        item.set_item("reason", h.reason.as_str())?;
        item.set_item("block_id", h.block_id.as_str())?;
        held.append(item)?;
    }
    dict.set_item("held_overlays", held)?;
    Ok(dict.into())
}

#[pyfunction]
fn read_visual_page(
    py: Python<'_>,
    path: &str,
    source_pdf_sha256: &[u8],
    page_index: u32,
    source_record_id: &[u8],
) -> PyResult<Option<PyObject>> {
    let hash = hash32("source_pdf_sha256", source_pdf_sha256)?;
    let rec = id16("source_record_id", source_record_id)?;
    match s3a_pack_scholar::read_visual_page(path, &hash, page_index, &rec)
        .map_err(py_err_from_visual)?
    {
        Some(page) => Ok(Some(page_to_dict(py, &page)?)),
        None => Ok(None),
    }
}

#[pyfunction]
#[pyo3(signature = (path, source_pdf_sha256=None))]
fn read_visual_pages(
    py: Python<'_>,
    path: &str,
    source_pdf_sha256: Option<&[u8]>,
) -> PyResult<Vec<PyObject>> {
    let hash;
    let filter = match source_pdf_sha256 {
        Some(b) => {
            hash = hash32("source_pdf_sha256", b)?;
            Some(&hash)
        }
        None => None,
    };
    let pages = s3a_pack_scholar::read_visual_pages(path, filter).map_err(py_err_from_visual)?;
    pages.iter().map(|p| page_to_dict(py, p)).collect()
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(read_report_json, m)?)?;
    m.add_function(wrap_pyfunction!(merkle_report_json, m)?)?;
    m.add_function(wrap_pyfunction!(enable_addon, m)?)?;
    m.add_function(wrap_pyfunction!(write_visual_page, m)?)?;
    m.add_function(wrap_pyfunction!(read_visual_page, m)?)?;
    m.add_function(wrap_pyfunction!(read_visual_pages, m)?)?;
    m.add_class::<Archive>()?;
    m.add(
        "VISUAL_PAGE_TILE_TYPE",
        s3a_pack_scholar::ScholarTileType::VISUAL_PAGE,
    )?;
    m.add("ADDON_EDU", s3a_core::ADDON_EDU)?;
    m.add(
        "PAGE_CLASS_BORN_DIGITAL",
        s3a_pack_scholar::PAGE_CLASS_BORN_DIGITAL,
    )?;
    m.add("PAGE_CLASS_SCANNED", s3a_pack_scholar::PAGE_CLASS_SCANNED)?;
    m.add("PAGE_CLASS_BLANK", s3a_pack_scholar::PAGE_CLASS_BLANK)?;
    m.add(
        "VISUAL_FLAG_HAS_VECTOR",
        s3a_pack_scholar::VISUAL_FLAG_HAS_VECTOR,
    )?;
    m.add(
        "VISUAL_FLAG_HAS_TEXT_LAYER",
        s3a_pack_scholar::VISUAL_FLAG_HAS_TEXT_LAYER,
    )?;
    m.add(
        "VISUAL_FLAG_HAS_OCR_HELD",
        s3a_pack_scholar::VISUAL_FLAG_HAS_OCR_HELD,
    )?;
    m.add("VISUAL_MARKER_NONE", s3a_pack_scholar::VISUAL_MARKER_NONE)?;
    m.add(
        "VISUAL_MARKER_SCANNED_NO_TEXT_LAYER",
        s3a_pack_scholar::VISUAL_MARKER_SCANNED_NO_TEXT_LAYER,
    )?;
    m.add("VISUAL_MARKER_BLANK", s3a_pack_scholar::VISUAL_MARKER_BLANK)?;
    Ok(())
}
