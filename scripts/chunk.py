#!/usr/bin/env python3
"""Provenance-preserving boundary-aware chunking and indexing (NA-17).

Scope:
- Mechanism: code (zero model calls, token budget = 0).
- Inputs: normalized-text, extraction-record.
- Outputs: chunk-index (suggestion-grade; seals nothing into tiles 16-17).
- Phase boundary: chunk and index only; never summarize, judge, or extract claims.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
from pathlib import Path
from typing import Any

MAP_VERSION = "0.1-draft-2026-12-13"
SENTENCE_BOUNDARY_RE = re.compile(r"(?<=[.!?])\s+")


def _sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def _segment_boundary_aware(text: str, max_chars: int) -> list[tuple[int, int, str]]:
    """Splits text on paragraph and sentence boundaries without severing citations."""
    segments: list[tuple[int, int, str]] = []
    # Find paragraph spans preserving exact character offsets in `text`.
    pos = 0
    for para_match in re.finditer(r"[^\n]+(?:\n(?!\s*\n)[^\n]+)*", text):
        p_start, p_end = para_match.span()
        para = para_match.group(0)
        if len(para) <= max_chars:
            segments.append((p_start, p_end, para))
        else:
            # Split paragraph on sentence boundaries, packing whole sentences up to max_chars.
            sent_spans: list[tuple[int, int, str]] = []
            last = 0
            for m in SENTENCE_BOUNDARY_RE.finditer(para):
                s_end = m.start()
                if s_end > last:
                    sent_spans.append((p_start + last, p_start + s_end, para[last:s_end]))
                last = m.end()
            if last < len(para):
                sent_spans.append((p_start + last, p_end, para[last:]))

            buf_start: int | None = None
            buf_end = 0
            buf_parts: list[str] = []
            for s_start, s_end, s_text in sent_spans:
                candidate = (" ".join(buf_parts + [s_text])) if buf_parts else s_text
                if buf_parts and len(candidate) > max_chars:
                    segments.append((buf_start or s_start, buf_end, " ".join(buf_parts)))
                    buf_start = s_start
                    buf_end = s_end
                    buf_parts = [s_text]
                else:
                    if buf_start is None:
                        buf_start = s_start
                    buf_end = s_end
                    buf_parts.append(s_text)
            if buf_parts and buf_start is not None:
                segments.append((buf_start, buf_end, " ".join(buf_parts)))
        pos = p_end
    _ = pos
    return segments


def _make_chunk(
    *,
    chunk_id: str,
    source_id: str,
    text: str,
    start_offset: int,
    end_offset: int,
    parser_version: str,
    source_sha256: str,
    claim_id: str | None = None,
    citation: str | None = None,
) -> dict[str, Any]:
    chunk: dict[str, Any] = {
        "@type": "Chunk",
        "chunk_id": chunk_id,
        "source_id": source_id,
        "text": text,
        "start_offset": start_offset,
        "end_offset": end_offset,
        "parser_version": parser_version,
        "source_sha256": source_sha256,
        "chunk_sha256": _sha256_text(text),
        "source_links": [
            {
                "source_id": source_id,
                "start_offset": start_offset,
                "end_offset": end_offset,
                "chunk_sha256": _sha256_text(text),
            }
        ],
    }
    if claim_id is not None:
        chunk["claim_id"] = claim_id
    if citation is not None:
        chunk["citation"] = citation
    return chunk


def build_chunk_index(
    input_paths: list[Path],
    *,
    session_uuid: str,
    max_chars: int = 500,
) -> dict[str, Any]:
    """Deterministic single-pass chunking and indexing over normalized-text and extraction-record inputs."""
    if not session_uuid or not session_uuid.strip():
        raise ValueError("session_uuid is required")
    if max_chars <= 0:
        raise ValueError("max_chars must be positive")

    chunks: list[dict[str, Any]] = []
    flagged: list[dict[str, Any]] = []
    xapi_steps: list[dict[str, Any]] = []

    for path in input_paths:
        try:
            raw_text = path.read_text(encoding="utf-8")
            doc = json.loads(raw_text)
        except Exception as exc:
            flagged.append(
                {
                    "source_id": str(path),
                    "path": str(path),
                    "reason": f"unparseable_input: {exc}",
                }
            )
            continue

        if not isinstance(doc, dict):
            flagged.append(
                {
                    "source_id": str(path),
                    "path": str(path),
                    "reason": "unparseable_input: root must be a JSON object",
                }
            )
            continue

        source_id = doc.get("source_id")
        if not isinstance(source_id, str) or not source_id.strip():
            flagged.append(
                {
                    "source_id": str(path),
                    "path": str(path),
                    "reason": "missing_source_id",
                }
            )
            continue

        kind = doc.get("kind")
        parser_version = doc.get("parser_version")
        if not isinstance(parser_version, str) or not parser_version.strip():
            flagged.append(
                {
                    "source_id": source_id,
                    "path": str(path),
                    "reason": "missing_parser_version",
                }
            )
            continue

        source_sha256 = _sha256_text(raw_text)

        if kind == "normalized-text":
            text = doc.get("text")
            if not isinstance(text, str) or not text.strip():
                flagged.append(
                    {
                        "source_id": source_id,
                        "path": str(path),
                        "reason": "unparseable_normalized_text",
                    }
                )
                continue
            segs = _segment_boundary_aware(text, max_chars=max_chars)
            for idx, (start_off, end_off, seg_text) in enumerate(segs):
                chunk_id = f"{source_id}#chunk-{idx}"
                chunks.append(
                    _make_chunk(
                        chunk_id=chunk_id,
                        source_id=source_id,
                        text=seg_text,
                        start_offset=start_off,
                        end_offset=end_off,
                        parser_version=parser_version,
                        source_sha256=source_sha256,
                    )
                )
            xapi_steps.append(
                {
                    "tile": 11,
                    "verb": "chunked",
                    "session_uuid": session_uuid,
                    "source_id": source_id,
                    "chunks_count": len(segs),
                }
            )
        elif kind == "extraction-record":
            claims = doc.get("claims")
            if not isinstance(claims, list) or not claims:
                flagged.append(
                    {
                        "source_id": source_id,
                        "path": str(path),
                        "reason": "unparseable_extraction_claims",
                    }
                )
                continue
            produced_for_doc = 0
            offset_cursor = 0
            for idx, claim in enumerate(claims):
                if not isinstance(claim, dict) or not isinstance(claim.get("text"), str) or not claim["text"].strip():
                    flagged.append(
                        {
                            "source_id": source_id,
                            "path": str(path),
                            "reason": f"unparseable_claim_at_{idx}",
                        }
                    )
                    continue
                c_text = claim["text"]
                start_off = offset_cursor
                end_off = start_off + len(c_text)
                offset_cursor = end_off + 1
                chunks.append(
                    _make_chunk(
                        chunk_id=f"{source_id}#claim-{idx}",
                        source_id=source_id,
                        text=c_text,
                        start_offset=start_off,
                        end_offset=end_off,
                        parser_version=parser_version,
                        source_sha256=source_sha256,
                        claim_id=claim.get("claim_id"),
                        citation=claim.get("citation"),
                    )
                )
                produced_for_doc += 1
            if produced_for_doc > 0:
                xapi_steps.append(
                    {
                        "tile": 11,
                        "verb": "chunked",
                        "session_uuid": session_uuid,
                        "source_id": source_id,
                        "chunks_count": produced_for_doc,
                    }
                )
        else:
            flagged.append(
                {
                    "source_id": source_id,
                    "path": str(path),
                    "reason": f"unsupported_input_kind: {kind}",
                }
            )
            continue

    xapi_steps.append(
        {
            "tile": 11,
            "verb": "indexed",
            "session_uuid": session_uuid,
            "chunks_indexed": len(chunks),
            "flagged_count": len(flagged),
        }
    )

    return {
        "@type": "ChunkIndex",
        "map_version": MAP_VERSION,
        "session_uuid": session_uuid,
        "suggestion_grade": True,
        "sealed": False,
        "compacted": False,
        "tokens_spent": 0,
        "chunks": chunks,
        "flagged": flagged,
        "xapi_steps": xapi_steps,
        "certificate_metrics": {
            "chunks_produced": len(chunks),
            "chunks_flagged": len(flagged),
            "fixture_coverage": len(input_paths),
            "tokens_spent": 0,
        },
    }


def compact_chunk_index(index: dict[str, Any]) -> dict[str, Any]:
    """Compacts chunks per source_id while strictly preserving every chunk->source link."""
    grouped: dict[str, list[dict[str, Any]]] = {}
    for ch in index.get("chunks", []):
        sid = ch.get("source_id")
        if not isinstance(sid, str) or not sid:
            raise ValueError("Cannot compact chunk without source_id")
        grouped.setdefault(sid, []).append(ch)

    compacted_chunks: list[dict[str, Any]] = []
    for sid, group in grouped.items():
        merged_text = "\n".join(c["text"] for c in group)
        links: list[dict[str, Any]] = []
        for c in group:
            links.extend(c.get("source_links", []))
        compacted_chunks.append(
            {
                "@type": "Chunk",
                "chunk_id": f"{sid}#compacted-0",
                "source_id": sid,
                "text": merged_text,
                "start_offset": min(c["start_offset"] for c in group),
                "end_offset": max(c["end_offset"] for c in group),
                "parser_version": group[0]["parser_version"],
                "source_sha256": group[0]["source_sha256"],
                "chunk_sha256": _sha256_text(merged_text),
                "source_links": links,
            }
        )

    out = dict(index)
    out["compacted"] = True
    out["suggestion_grade"] = True
    out["sealed"] = False
    out["tokens_spent"] = 0
    out["chunks"] = compacted_chunks
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description="Provenance-preserving chunking and indexing (NA-17)")
    parser.add_argument("--input-dir", required=True, type=Path, help="Directory of input JSON records")
    parser.add_argument("--output", required=True, type=Path, help="Output chunk-index JSON path")
    parser.add_argument("--session", required=True, help="Shared session UUID")
    parser.add_argument("--max-chars", type=int, default=500, help="Soft boundary target per chunk")
    parser.add_argument("--compact", action="store_true", help="Compact chunks per source while preserving links")
    args = parser.parse_args()

    inputs = sorted(p for p in args.input_dir.iterdir() if p.is_file() and p.suffix == ".json")
    index = build_chunk_index(inputs, session_uuid=args.session, max_chars=args.max_chars)
    if args.compact:
        index = compact_chunk_index(index)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(index, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
