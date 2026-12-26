// Focused reader tests for FLAG_PACKED_SLOTS (0x0040) and FLAG_MANIFEST_SLOTS (0x0080).
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { crc32c, readReport } from "../dist/reader.js";

const FILE_HEADER = 512;
const TILE_HEADER = 512;
const HYPER_TILE = 131072;
const FLAG_PACKED = 0x0040;
const FLAG_MANIFEST = 0x0080;
const UNKNOWN_FLAG = 0x0100;
const SLAB_CLASSES = [4096, 8192, 12288, 16384, 24576, 32768, 49152, 65536, 98304, 131072];
const UUID0 = 0x1111111111111111n;
const UUID1 = 0x2222222222222222n;
const PAYLOAD = Buffer.from("packed-or-manifest-payload");

function packedSlotSize(payloadBytes) {
  const stored = TILE_HEADER + payloadBytes;
  for (const size of SLAB_CLASSES) if (stored <= size) return size;
  return null;
}

function headerCrc(slot) {
  return crc32c(slot.subarray(0, 40), slot.subarray(44, 64));
}

function makeFileHeader(flags, tileCount, generation = 1n) {
  const slot = Buffer.alloc(64);
  slot.write("S3A1", 0, 4, "ascii");
  slot.writeUInt16LE(1, 4);
  slot.writeUInt16LE(flags, 6);
  slot.writeBigUInt64LE(generation, 8);
  slot.writeUInt32LE(tileCount, 16);
  slot.writeUInt32LE(0, 20);
  slot.writeBigUInt64LE(1n, 24);
  slot.writeBigUInt64LE(1n, 32);
  slot.writeUInt32LE(0, 44);
  slot.writeBigUInt64LE(UUID0, 48);
  slot.writeBigUInt64LE(UUID1, 56);
  slot.writeUInt32LE(headerCrc(slot), 40);
  return slot;
}

function makeTile(payload, tileIndex = 0) {
  const hdr = Buffer.alloc(TILE_HEADER);
  hdr.writeBigUInt64LE(1n, 0);
  hdr.writeUInt32LE(0, 8);
  hdr.writeUInt32LE(1, 12);
  hdr.writeUInt32LE(crc32c(payload), 32);
  hdr.writeUInt32LE(payload.length, 40);
  hdr.writeUInt32LE(1, 44);
  hdr.writeBigUInt64LE(1n, 480);
  hdr.writeUInt32LE(tileIndex, 488);
  hdr.writeBigUInt64LE(UUID0, 496);
  hdr.writeBigUInt64LE(UUID1, 504);
  hdr.writeUInt32LE(crc32c(hdr.subarray(0, 36), hdr.subarray(40, TILE_HEADER)), 36);
  return Buffer.concat([hdr, payload]);
}

function strideTile(payload) {
  const tile = makeTile(payload);
  return Buffer.concat([tile, Buffer.alloc(HYPER_TILE - tile.length)]);
}

function packedTile(payload) {
  const tile = makeTile(payload);
  const size = packedSlotSize(payload.length);
  return Buffer.concat([tile, Buffer.alloc(size - tile.length)]);
}

function dualHeader(flags, tileCount, extra = Buffer.alloc(0)) {
  const slot = makeFileHeader(flags, tileCount);
  return Buffer.concat([slot, slot, extra, Buffer.alloc(FILE_HEADER - 128 - extra.length)]);
}

function manifestSlotCrc(slot) {
  return crc32c(slot.subarray(0, 112), slot.subarray(116, 128));
}

function pointerCrc(ptr) {
  return crc32c(ptr.subarray(0, 12), ptr.subarray(16, 64));
}

function makeManifestSlot(tileCount, generation, dataEnd, packed = false, corrupt = false) {
  const slot = Buffer.alloc(128);
  slot.write("S3AMNF01", 0, 8, "ascii");
  slot.writeUInt16LE(1, 8);
  slot.writeUInt16LE(packed ? 0x0002 : 0, 10);
  slot.writeUInt32LE(tileCount, 12);
  slot.writeBigUInt64LE(BigInt(generation), 16);
  slot.writeBigUInt64LE(BigInt(dataEnd), 24);
  slot.writeBigUInt64LE(1n, 32);
  const crc = manifestSlotCrc(slot);
  slot.writeUInt32LE(corrupt ? ((crc ^ 0xffffffff) >>> 0) || 1 : crc, 112);
  return slot;
}

function makePointer(activeSlot, generation) {
  const ptr = Buffer.alloc(64);
  ptr.write("S3AACT01", 0, 8, "ascii");
  ptr.writeUInt8(activeSlot, 8);
  ptr.writeBigUInt64LE(BigInt(generation), 16);
  ptr.writeBigUInt64LE(1n, 24);
  ptr.writeUInt32LE(pointerCrc(ptr), 12);
  return ptr;
}

function na19Header(tileCount, dataEnd, packed = false, slotACorrupt = false, slotBCorrupt = false) {
  const flags = FLAG_MANIFEST | (packed ? FLAG_PACKED : 0);
  const slot = makeFileHeader(flags, tileCount);
  const extra = Buffer.concat([
    makeManifestSlot(tileCount, 1, dataEnd, packed, slotACorrupt),
    makeManifestSlot(tileCount, 1, dataEnd, packed, slotBCorrupt),
    makePointer(0, 1),
  ]);
  return Buffer.concat([slot, slot, extra, Buffer.alloc(FILE_HEADER - 128 - extra.length)]);
}

function readBlob(blob) {
  const dir = mkdtempSync(join(tmpdir(), "s3a-js-"));
  const path = join(dir, "archive.s3a");
  try {
    writeFileSync(path, blob);
    return readReport(path);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function payloadSha(payload) {
  return createHash("sha256").update(payload).digest("hex");
}

test("packed slots archive is read", () => {
  const blob = Buffer.concat([dualHeader(FLAG_PACKED, 1), packedTile(PAYLOAD)]);
  assert.ok(blob.length < FILE_HEADER + HYPER_TILE);
  const rep = readBlob(blob);
  assert.equal(rep.outcome, "ok");
  assert.equal(rep.tile_count, 1);
  assert.deepEqual(rep.tile_payload_sha256["0"], [payloadSha(PAYLOAD)]);
});

test("packed slots malformed payload is rejected", () => {
  const tile = packedTile(PAYLOAD);
  tile.writeUInt32LE(200000, 40);
  tile.writeUInt32LE(crc32c(tile.subarray(0, 36), tile.subarray(40, TILE_HEADER)), 36);
  const rep = readBlob(Buffer.concat([dualHeader(FLAG_PACKED, 1), tile]));
  assert.equal(rep.outcome, "error");
});

test("manifest slots archive is read", () => {
  const blob = Buffer.concat([na19Header(1, FILE_HEADER + HYPER_TILE), strideTile(PAYLOAD)]);
  const rep = readBlob(blob);
  assert.equal(rep.outcome, "ok");
  assert.equal(rep.tile_count, 1);
  assert.deepEqual(rep.tile_payload_sha256["0"], [payloadSha(PAYLOAD)]);
});

test("manifest slots uses recovered tile count", () => {
  const header = na19Header(1, FILE_HEADER + HYPER_TILE);
  const stale = makeFileHeader(FLAG_MANIFEST, 0);
  stale.copy(header, 0);
  stale.copy(header, 64);
  const rep = readBlob(Buffer.concat([header, strideTile(PAYLOAD)]));
  assert.equal(rep.outcome, "ok");
  assert.equal(rep.tile_count, 1);
  assert.deepEqual(rep.tile_payload_sha256["0"], [payloadSha(PAYLOAD)]);
});

test("manifest slots both corrupt are rejected", () => {
  const blob = Buffer.concat([
    na19Header(1, FILE_HEADER + HYPER_TILE, false, true, true),
    strideTile(PAYLOAD),
  ]);
  const rep = readBlob(blob);
  assert.equal(rep.outcome, "error");
  assert.equal(rep.error_class, "ManifestSlotsCorrupted");
});

test("packed and manifest slots archive is read", () => {
  const tile = packedTile(PAYLOAD);
  const blob = Buffer.concat([na19Header(1, FILE_HEADER + tile.length, true), tile]);
  const rep = readBlob(blob);
  assert.equal(rep.outcome, "ok");
  assert.equal(rep.tile_count, 1);
  assert.deepEqual(rep.tile_payload_sha256["0"], [payloadSha(PAYLOAD)]);
});

test("unknown flag bit is rejected", () => {
  const blob = Buffer.concat([dualHeader(UNKNOWN_FLAG, 1), strideTile(PAYLOAD)]);
  const rep = readBlob(blob);
  assert.equal(rep.outcome, "error");
  assert.equal(rep.error_class, "UnsupportedHeaderFlags");
});

test("unknown flag beyond known header flags is rejected", () => {
  const blob = Buffer.concat([
    dualHeader(FLAG_PACKED | FLAG_MANIFEST | UNKNOWN_FLAG, 1),
    packedTile(PAYLOAD),
  ]);
  const rep = readBlob(blob);
  assert.equal(rep.outcome, "error");
  assert.equal(rep.error_class, "UnsupportedHeaderFlags");
});
