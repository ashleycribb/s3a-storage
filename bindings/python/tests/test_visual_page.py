"""Python binding tests for tile 97 visual_page write/read."""
import hashlib

import pytest

import s3a


def test_visual_page_roundtrip(tmp_path):
    archive = tmp_path / "visual.s3a"
    pdf_hash = hashlib.sha256(b"synthetic-pin-pdf").digest()
    record_id = bytes([0x3F, 0xA5]) + bytes(13) + bytes([1])
    s3a.enable_addon(str(archive), s3a.ADDON_EDU)
    png = b"\x89PNG\r\n\x1a\nPIN-RENDER"
    s3a.write_visual_page(
        str(archive),
        pdf_hash,
        1,
        record_id,
        s3a.PAGE_CLASS_BORN_DIGITAL,
        s3a.VISUAL_FLAG_HAS_TEXT_LAYER,
        s3a.VISUAL_MARKER_NONE,
        200,
        80,
        2000,
        png,
        [(100_000, 400_000, 900_000, 600_000, 12_000, "PIN: 076880-000")],
        [],
    )
    page = s3a.read_visual_page(str(archive), pdf_hash, 1, record_id)
    assert page is not None
    assert page["page_class"] == s3a.PAGE_CLASS_BORN_DIGITAL
    assert page["text_spans"][0]["text"] == "PIN: 076880-000"
    assert page["render_image"] == png
    assert s3a.VISUAL_PAGE_TILE_TYPE == 97


def test_write_without_addon_fails(tmp_path):
    archive = tmp_path / "no-addon.s3a"
    with pytest.raises(Exception) as exc:
        s3a.write_visual_page(
            str(archive),
            hashlib.sha256(b"x").digest(),
            0,
            b"\x01" * 16,
            s3a.PAGE_CLASS_BLANK,
            0,
            s3a.VISUAL_MARKER_BLANK,
            10,
            10,
            1000,
            b"BLANK",
            [],
            [],
        )
    assert "addon" in str(exc.value).lower()
