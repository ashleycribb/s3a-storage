"""Focused reader tests for FLAG_PACKED_SLOTS (0x0040) and FLAG_MANIFEST_SLOTS (0x0080)."""
import hashlib
import os
import struct
import tempfile

from s3a_reader.reader import crc32c, read_report

FILE_HEADER = 512
TILE_HEADER = 512
HYPER_TILE = 131072
FLAG_PACKED = 0x0040
FLAG_MANIFEST = 0x0080
UNKNOWN_FLAG = 0x0100
SLAB_CLASSES = (4096, 8192, 12288, 16384, 24576, 32768, 49152, 65536, 98304, 131072)
UUID = (0x1111111111111111, 0x2222222222222222)
PAYLOAD = b"packed-or-manifest-payload"


def packed_slot_size(payload_bytes):
    stored = TILE_HEADER + payload_bytes
    for size in SLAB_CLASSES:
        if stored <= size:
            return size
    return None


def header_crc(slot):
    return crc32c(slot[:40] + slot[44:64])


def make_file_header(flags, tile_count, generation=1):
    slot = bytearray(64)
    struct.pack_into("<4sHHQIIQQ", slot, 0, b"S3A1", 1, flags, generation, tile_count, 0, 1, 1)
    struct.pack_into("<IIQQ", slot, 40, 0, 0, UUID[0], UUID[1])
    struct.pack_into("<I", slot, 40, header_crc(slot))
    return bytes(slot)


def make_tile(payload, tile_index=0):
    hdr = bytearray(TILE_HEADER)
    struct.pack_into("<QIIQQ", hdr, 0, 1, 0, 1, 0, 0)
    struct.pack_into("<I", hdr, 32, crc32c(payload))
    struct.pack_into("<II", hdr, 40, len(payload), 1)
    struct.pack_into("<QII", hdr, 480, 1, tile_index, 0)
    struct.pack_into("<QQ", hdr, 496, UUID[0], UUID[1])
    struct.pack_into("<I", hdr, 36, crc32c(bytes(hdr[:36] + hdr[40:])))
    return bytes(hdr) + payload


def stride_tile(payload):
    tile = make_tile(payload)
    return tile + bytes(HYPER_TILE - len(tile))


def packed_tile(payload):
    tile = make_tile(payload)
    size = packed_slot_size(len(payload))
    return tile + bytes(size - len(tile))


def dual_header(flags, tile_count, extra=b""):
    slot = make_file_header(flags, tile_count)
    pad = extra + bytes(FILE_HEADER - 128 - len(extra))
    return slot + slot + pad


def manifest_slot_crc(slot):
    return crc32c(slot[:112] + slot[116:128])


def pointer_crc(ptr):
    return crc32c(ptr[:12] + ptr[16:64])


def make_manifest_slot(tile_count, generation, data_end, packed=False, corrupt=False):
    slot = bytearray(128)
    flags = 0x0002 if packed else 0
    struct.pack_into("<8sHHIQQQ", slot, 0, b"S3AMNF01", 1, flags, tile_count, generation, data_end, 1)
    crc = manifest_slot_crc(slot)
    struct.pack_into("<I", slot, 112, crc ^ (1 if corrupt else 0) or 1)
    if corrupt:
        struct.pack_into("<I", slot, 112, (crc ^ 0xFFFFFFFF) or 1)
    return bytes(slot)


def make_pointer(active_slot, generation):
    ptr = bytearray(64)
    struct.pack_into("<8sB", ptr, 0, b"S3AACT01", active_slot)
    struct.pack_into("<QQ", ptr, 16, generation, 1)
    struct.pack_into("<I", ptr, 12, pointer_crc(ptr))
    return bytes(ptr)


def na19_header(tile_count, data_end, packed=False, slot_a_corrupt=False, slot_b_corrupt=False):
    flags = FLAG_MANIFEST | (FLAG_PACKED if packed else 0)
    slot = make_file_header(flags, tile_count)
    a = make_manifest_slot(tile_count, 1, data_end, packed=packed, corrupt=slot_a_corrupt)
    b = make_manifest_slot(tile_count, 1, data_end, packed=packed, corrupt=slot_b_corrupt)
    ptr = make_pointer(0, 1)
    extra = a + b + ptr
    return slot + slot + extra + bytes(FILE_HEADER - 128 - len(extra))


def write_archive(blob):
    fd, path = tempfile.mkstemp(suffix=".s3a")
    os.close(fd)
    with open(path, "wb") as f:
        f.write(blob)
    return path


def read_blob(blob):
    path = write_archive(blob)
    try:
        return read_report(path)
    finally:
        os.remove(path)


def payload_sha(payload):
    return hashlib.sha256(payload).hexdigest()


def test_packed_slots_archive_is_read():
    blob = dual_header(FLAG_PACKED, 1) + packed_tile(PAYLOAD)
    assert len(blob) < FILE_HEADER + HYPER_TILE
    rep = read_blob(blob)
    assert rep["outcome"] == "ok"
    assert rep["tile_count"] == 1
    assert rep["tile_payload_sha256"]["0"] == [payload_sha(PAYLOAD)]


def test_packed_slots_malformed_payload_is_rejected():
    tile = bytearray(packed_tile(PAYLOAD))
    struct.pack_into("<I", tile, 40, 200000)
    struct.pack_into("<I", tile, 36, crc32c(bytes(tile[:36] + tile[40:TILE_HEADER])))
    blob = dual_header(FLAG_PACKED, 1) + bytes(tile)
    rep = read_blob(blob)
    assert rep["outcome"] == "error"


def test_manifest_slots_archive_is_read():
    tile = stride_tile(PAYLOAD)
    blob = na19_header(1, FILE_HEADER + HYPER_TILE) + tile
    rep = read_blob(blob)
    assert rep["outcome"] == "ok"
    assert rep["tile_count"] == 1
    assert rep["tile_payload_sha256"]["0"] == [payload_sha(PAYLOAD)]


def test_manifest_slots_uses_recovered_tile_count():
    tile = stride_tile(PAYLOAD)
    header = bytearray(na19_header(1, FILE_HEADER + HYPER_TILE))
    stale = make_file_header(FLAG_MANIFEST, 0)
    header[0:64] = stale
    header[64:128] = stale
    blob = bytes(header) + tile
    rep = read_blob(blob)
    assert rep["outcome"] == "ok"
    assert rep["tile_count"] == 1
    assert rep["tile_payload_sha256"]["0"] == [payload_sha(PAYLOAD)]


def test_manifest_slots_both_corrupt_are_rejected():
    tile = stride_tile(PAYLOAD)
    blob = na19_header(1, FILE_HEADER + HYPER_TILE, slot_a_corrupt=True, slot_b_corrupt=True) + tile
    rep = read_blob(blob)
    assert rep["outcome"] == "error"
    assert rep["error_class"] == "ManifestSlotsCorrupted"


def test_packed_and_manifest_slots_archive_is_read():
    tile = packed_tile(PAYLOAD)
    blob = na19_header(1, FILE_HEADER + len(tile), packed=True) + tile
    rep = read_blob(blob)
    assert rep["outcome"] == "ok"
    assert rep["tile_count"] == 1
    assert rep["tile_payload_sha256"]["0"] == [payload_sha(PAYLOAD)]


def test_unknown_flag_bit_is_rejected():
    blob = dual_header(UNKNOWN_FLAG, 1) + stride_tile(PAYLOAD)
    rep = read_blob(blob)
    assert rep["outcome"] == "error"
    assert rep["error_class"] == "UnsupportedHeaderFlags"


def test_unknown_flag_beyond_known_header_flags_is_rejected():
    blob = dual_header(FLAG_PACKED | FLAG_MANIFEST | UNKNOWN_FLAG, 1) + packed_tile(PAYLOAD)
    rep = read_blob(blob)
    assert rep["outcome"] == "error"
    assert rep["error_class"] == "UnsupportedHeaderFlags"
