"""S3A Hyper-Tile archives from Python, backed by the Rust reference engine.

    >>> import s3a
    >>> a = s3a.Archive("file.s3a")
    >>> a.tile_count, a.query_telemetry(0, 1000)
    >>> s3a.read_report("file.s3a")["outcome"]

Visual pages (tile 97) are written and read through this package so 3Pass
never encodes tiles in Python:

    >>> s3a.enable_addon("file.s3a", s3a.ADDON_EDU)
    >>> s3a.write_visual_page("file.s3a", source_pdf_sha256, page_index, ...)
    >>> s3a.read_visual_page("file.s3a", source_pdf_sha256, page_index, source_record_id)
"""
import json

from ._native import (
    ADDON_EDU,
    PAGE_CLASS_BLANK,
    PAGE_CLASS_BORN_DIGITAL,
    PAGE_CLASS_SCANNED,
    VISUAL_FLAG_HAS_OCR_HELD,
    VISUAL_FLAG_HAS_TEXT_LAYER,
    VISUAL_FLAG_HAS_VECTOR,
    VISUAL_MARKER_BLANK,
    VISUAL_MARKER_NONE,
    VISUAL_MARKER_SCANNED_NO_TEXT_LAYER,
    VISUAL_PAGE_TILE_TYPE,
    Archive,
    enable_addon,
    merkle_report_json,
    read_report_json,
    read_visual_page,
    read_visual_pages,
    write_visual_page,
)

__all__ = [
    "ADDON_EDU",
    "PAGE_CLASS_BLANK",
    "PAGE_CLASS_BORN_DIGITAL",
    "PAGE_CLASS_SCANNED",
    "VISUAL_FLAG_HAS_OCR_HELD",
    "VISUAL_FLAG_HAS_TEXT_LAYER",
    "VISUAL_FLAG_HAS_VECTOR",
    "VISUAL_MARKER_BLANK",
    "VISUAL_MARKER_NONE",
    "VISUAL_MARKER_SCANNED_NO_TEXT_LAYER",
    "VISUAL_PAGE_TILE_TYPE",
    "Archive",
    "enable_addon",
    "merkle_valid",
    "read_report",
    "read_visual_page",
    "read_visual_pages",
    "write_visual_page",
]
__version__ = "0.1.0"


def read_report(path):
    """Conformance report (dict) for an archive, as defined in conformance/README.md."""
    return json.loads(read_report_json(str(path)))


def merkle_valid(case):
    """True if a conformance `merkle` case's inclusion proof verifies."""
    return json.loads(merkle_report_json(json.dumps(case)))["valid"]
