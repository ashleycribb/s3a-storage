import importlib.util
import json
import subprocess
import sys
from pathlib import Path

import pytest

REPO_ROOT = Path(__file__).resolve().parents[1]
CHUNK_SCRIPT = REPO_ROOT / "scripts" / "chunk.py"


def load_chunk_module():
    assert CHUNK_SCRIPT.exists(), f"Missing deliverable script: {CHUNK_SCRIPT}"
    spec = importlib.util.spec_from_file_location("chunk", CHUNK_SCRIPT)
    mod = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(mod)
    return mod


def test_boundary_aware_chunking_preserves_source_and_citations(tmp_path: Path) -> None:
    mod = load_chunk_module()
    input_dir = tmp_path / "inputs"
    input_dir.mkdir()

    # Normalized text with two paragraphs containing claim+citation pairs.
    norm_doc = {
        "kind": "normalized-text",
        "source_id": "doi:10.1234/example.2026.01",
        "parser_version": "grobid-0.8.1",
        "text": (
            "Retrieval augmented workflows must preserve provenance links (Smith, 2024).\n\n"
            "Compaction must never sever a claim from its source record (Doe, 2025)."
        ),
    }
    (input_dir / "doc1.json").write_text(json.dumps(norm_doc), encoding="utf-8")

    # Extraction record with explicit claim span.
    ext_doc = {
        "kind": "extraction-record",
        "source_id": "doi:10.1234/example.2026.02",
        "parser_version": "apa-1.0",
        "claims": [
            {
                "claim_id": "c-1",
                "text": "Deterministic single-pass chunking uses zero model tokens (Lee, 2026).",
                "citation": "Lee, 2026",
            }
        ],
    }
    (input_dir / "ext1.json").write_text(json.dumps(ext_doc), encoding="utf-8")

    # Unparseable input with source_id -> must be flagged with source_id and skipped, never silently dropped.
    bad_doc = {
        "kind": "normalized-text",
        "source_id": "doi:10.1234/unparseable.99",
        "parser_version": "grobid-0.8.1",
        "text": None,
    }
    (input_dir / "bad1.json").write_text(json.dumps(bad_doc), encoding="utf-8")

    # Walk directory at runtime (no hardcoded filename list).
    inputs = sorted(p for p in input_dir.iterdir() if p.suffix == ".json")
    index = mod.build_chunk_index(
        inputs,
        session_uuid="11112222-3333-4444-5555-666677778888",
        max_chars=120,
    )

    assert index["@type"] == "ChunkIndex"
    assert index["suggestion_grade"] is True
    assert index["sealed"] is False
    assert index["tokens_spent"] == 0
    assert len(index["chunks"]) >= 3

    # Done means #1: No chunk severed from source; citations stay intact inside chunks.
    for chunk in index["chunks"]:
        assert chunk["@type"] == "Chunk"
        assert chunk["source_id"], "every chunk must carry its source_id"
        assert chunk["start_offset"] >= 0
        assert chunk["end_offset"] > chunk["start_offset"]
        assert chunk["parser_version"]
        assert chunk["source_sha256"]
        assert chunk["chunk_sha256"]

    # Claim + citation must not be cut apart.
    doc1_chunks = [c for c in index["chunks"] if c["source_id"] == "doi:10.1234/example.2026.01"]
    assert any("(Smith, 2024)." in c["text"] for c in doc1_chunks)
    assert any("(Doe, 2025)." in c["text"] for c in doc1_chunks)

    # Unparseable input is flagged with its source_id and skipped.
    assert len(index["flagged"]) == 1
    assert index["flagged"][0]["source_id"] == "doi:10.1234/unparseable.99"

    # xAPI steps emitted for Tile 11 with shared session_uuid.
    verbs = [s["verb"] for s in index["xapi_steps"]]
    assert "chunked" in verbs and "indexed" in verbs
    assert all(s["session_uuid"] == "11112222-3333-4444-5555-666677778888" for s in index["xapi_steps"])

    # Improvement hook certificate metrics.
    cert = index["certificate_metrics"]
    assert cert["chunks_produced"] == len(index["chunks"])
    assert cert["chunks_flagged"] == 1
    assert cert["tokens_spent"] == 0
    assert cert["fixture_coverage"] == len(inputs)


def test_compaction_preserves_provenance_links(tmp_path: Path) -> None:
    mod = load_chunk_module()
    input_dir = tmp_path / "inputs"
    input_dir.mkdir()
    doc = {
        "kind": "normalized-text",
        "source_id": "doi:10.1234/compact.01",
        "parser_version": "grobid-0.8.1",
        "text": "First sentence (A, 2024). Second sentence (B, 2025).",
    }
    p = input_dir / "c.json"
    p.write_text(json.dumps(doc), encoding="utf-8")

    index = mod.build_chunk_index([p], session_uuid="aaaaaaaa-bbbb-4ccc-dddd-eeeeeeeeeeee", max_chars=40)
    assert len(index["chunks"]) == 2

    # Done means #2: Compaction preserves links.
    compacted = mod.compact_chunk_index(index)
    assert compacted["@type"] == "ChunkIndex"
    assert compacted["compacted"] is True
    assert compacted["tokens_spent"] == 0
    assert compacted["sealed"] is False
    assert len(compacted["chunks"]) == 1
    merged = compacted["chunks"][0]
    assert merged["source_id"] == "doi:10.1234/compact.01"
    assert "source_links" in merged and len(merged["source_links"]) == 2
    assert all(link["source_id"] == "doi:10.1234/compact.01" for link in merged["source_links"])


def test_cli_invocation_and_zero_tokens(tmp_path: Path) -> None:
    assert CHUNK_SCRIPT.exists(), f"Missing deliverable script: {CHUNK_SCRIPT}"
    in_dir = tmp_path / "in"
    in_dir.mkdir()
    (in_dir / "a.json").write_text(
        json.dumps({
            "kind": "normalized-text",
            "source_id": "src-cli-1",
            "parser_version": "v1",
            "text": "Short verified claim (Cribb, 2026).",
        }),
        encoding="utf-8",
    )
    out_file = tmp_path / "chunk_index.json"
    res = subprocess.run(
        [
            sys.executable,
            str(CHUNK_SCRIPT),
            "--input-dir",
            str(in_dir),
            "--output",
            str(out_file),
            "--session",
            "12345678-1234-4123-8123-123456789abc",
        ],
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, res.stderr
    data = json.loads(out_file.read_text(encoding="utf-8"))
    assert data["tokens_spent"] == 0
    assert data["chunks"][0]["source_id"] == "src-cli-1"
