#!/usr/bin/env python3
"""Fail-closed checks for installers, registry writes, the LRS URL, and gate scripts.

These lock the behaviors that used to invent a release tag, install a binary
without a checksum, authorize registry writes with no token, talk to a
hardcoded LRS host, or exit 0 after queueing batches.
"""

from __future__ import annotations

import os
import re
import stat
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
if str(SCRIPTS) not in sys.path:
    sys.path.insert(0, str(SCRIPTS))

import s3a_lrs_sync as lrs_sync  # noqa: E402
import s3a_registry_server as srv  # noqa: E402

GATE_SCRIPTS = (
    "rehearsal-test.mjs",
    "tournament-formats-test.mjs",
    "verify-no-auto-merge.mjs",
    "security-test.mjs",
)

_CURL_SH = r"""#!/usr/bin/env bash
set -u
printf '%s\n' "$*" >> "${CURL_LOG}"
mode="${REPRO_MODE}"
is_latest=0
is_sum=0
if [[ "$*" == *"/releases/latest"* ]]; then is_latest=1; fi
if [[ "$*" == *.sha256* ]]; then is_sum=1; fi
if [[ "$mode" == "api-fail" ]]; then
  echo "curl: (22) the GitHub API request failed for $*" >&2
  exit 22
fi
if [[ "$is_latest" == "1" ]]; then
  if [[ "$mode" == "no-tag" ]]; then
    printf '%s\n' '{"message":"no release"}'
    exit 0
  fi
  printf '%s\n' '{"tag_name":"v9.9.9-repro"}'
  exit 0
fi
if [[ "$mode" == "download-fail" ]]; then
  echo "curl: (22) release download failed for $*" >&2
  exit 22
fi
out=""
prev=""
for a in "$@"; do
  if [[ "$prev" == "-o" ]]; then out="$a"; fi
  prev="$a"
done
if [[ -z "$out" ]]; then
  echo "curl: expected -o in $*" >&2
  exit 2
fi
if [[ "$is_sum" == "1" ]]; then
  if [[ "$mode" == "no-checksum" ]]; then
    echo "curl: (22) checksum file not found for $*" >&2
    exit 22
  fi
  if [[ "$mode" == "bad-checksum" ]]; then
    printf '%s\n' "0000000000000000000000000000000000000000000000000000000000000000  s3a-x86_64-unknown-linux-gnu.tar.gz" > "$out"
    exit 0
  fi
  cp "${PAYLOAD_SHA}" "$out"
  exit 0
fi
cp "${PAYLOAD_TAR}" "$out"
exit 0
"""

_CARGO_SH = r"""#!/usr/bin/env bash
printf '%s\n' "$0 $*" >> "${CARGO_LOG}"
exit "${CARGO_EXIT:-0}"
"""

_UNAME_DARWIN_X64 = r"""#!/usr/bin/env bash
if [[ "${1:-}" == "-s" ]]; then echo Darwin; exit 0; fi
if [[ "${1:-}" == "-m" ]]; then echo x86_64; exit 0; fi
echo "unexpected uname $*" >&2
exit 1
"""


def _write_exe(path: Path, body: str) -> None:
    path.write_text(body, encoding="utf-8", newline="\n")
    path.chmod(path.stat().st_mode | stat.S_IEXEC)


def _payload(tmp_path: Path, *, s3a_body: str | None = "#!/bin/sh\necho s3a-test\n") -> tuple[Path, Path]:
    stage = tmp_path / "stage"
    stage.mkdir()
    # Same layout as release.yml: `tar -C "$STAGE_DIR" .` stores `./s3a`, not a bare `s3a` member.
    if s3a_body is None:
        (stage / "README.txt").write_text("no binary\n", encoding="utf-8")
    else:
        (stage / "s3a").write_text(s3a_body, encoding="utf-8")
    archive_name = "s3a-x86_64-unknown-linux-gnu.tar.gz"
    archive = tmp_path / archive_name
    subprocess.run(
        ["tar", "-czf", str(archive), "-C", str(stage), "."],
        check=True,
    )
    listed = subprocess.run(
        ["sha256sum", archive_name],
        cwd=tmp_path,
        check=True,
        capture_output=True,
        text=True,
    )
    checksum = tmp_path / f"{archive_name}.sha256"
    checksum.write_text(listed.stdout, encoding="utf-8")
    return archive, checksum


def _run_install(
    tmp_path: Path,
    mode: str,
    *,
    extra_env: dict[str, str] | None = None,
    darwin_x64: bool = False,
    cargo_exit: int = 0,
    s3a_body: str | None = "#!/bin/sh\necho s3a-test\n",
) -> subprocess.CompletedProcess[str]:
    bindir = tmp_path / "bin"
    bindir.mkdir()
    log = tmp_path / "curl.log"
    cargo_log = tmp_path / "cargo.log"
    _write_exe(bindir / "curl", _CURL_SH)
    _write_exe(bindir / "cargo", _CARGO_SH)
    if darwin_x64:
        _write_exe(bindir / "uname", _UNAME_DARWIN_X64)
    archive, checksum = _payload(tmp_path, s3a_body=s3a_body)
    home = tmp_path / "home"
    home.mkdir()
    env = {
        "HOME": str(home),
        "PATH": f"{bindir}{os.pathsep}/usr/bin{os.pathsep}/bin",
        "CURL_LOG": str(log),
        "CARGO_LOG": str(cargo_log),
        "REPRO_MODE": mode,
        "PAYLOAD_TAR": str(archive),
        "PAYLOAD_SHA": str(checksum),
        "CARGO_EXIT": str(cargo_exit),
        "LANG": "C",
    }
    if extra_env:
        env.update(extra_env)
    return subprocess.run(
        ["bash", str(ROOT / "install.sh")],
        env=env,
        cwd=str(tmp_path),
        capture_output=True,
        text=True,
        check=False,
    )


def _combined(proc: subprocess.CompletedProcess[str]) -> str:
    return proc.stdout + proc.stderr


def _curl_log(tmp_path: Path) -> str:
    path = tmp_path / "curl.log"
    return path.read_text(encoding="utf-8") if path.exists() else ""


def _cargo_log(tmp_path: Path) -> str:
    path = tmp_path / "cargo.log"
    return path.read_text(encoding="utf-8") if path.exists() else ""


needs_bash = pytest.mark.skipif(
    os.name == "nt" or subprocess.call(["bash", "-c", "exit 0"], stdout=subprocess.DEVNULL) != 0,
    reason="install.sh is the Unix installer",
)


@needs_bash
def test_install_sh_fails_when_api_has_no_tag(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "no-tag")
    text = _combined(proc)
    assert proc.returncode != 0
    assert "v0.1.0" not in text
    assert "v0.1.0" not in _curl_log(tmp_path)
    assert "https://api.github.com/repos/ashleycribb/s3a-storage/releases/latest" in text
    assert _cargo_log(tmp_path) == ""


@needs_bash
def test_install_sh_fails_when_api_request_fails(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "api-fail")
    text = _combined(proc)
    assert proc.returncode != 0
    assert "v0.1.0" not in text
    assert "https://api.github.com/repos/ashleycribb/s3a-storage/releases/latest" in text
    assert _cargo_log(tmp_path) == ""


@needs_bash
def test_install_sh_fails_when_checksum_is_missing(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "no-checksum")
    text = _combined(proc)
    assert proc.returncode != 0
    assert "installed successfully" not in text
    assert ".sha256" in text
    assert _cargo_log(tmp_path) == ""
    assert not (tmp_path / "home" / ".local" / "bin" / "s3a").exists()


@needs_bash
def test_install_sh_fails_when_checksum_does_not_match(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "bad-checksum")
    assert proc.returncode != 0
    assert "installed successfully" not in _combined(proc)
    assert _cargo_log(tmp_path) == ""


@needs_bash
def test_install_sh_download_failure_does_not_cargo_install(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "download-fail")
    text = _combined(proc)
    assert proc.returncode != 0
    assert "releases/download/" in text
    assert _cargo_log(tmp_path) == ""
    assert "installed successfully" not in text


@needs_bash
def test_install_sh_does_not_treat_macos_x64_as_linux(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "ok", darwin_x64=True)
    text = _combined(proc)
    assert proc.returncode != 0
    assert "x86_64-unknown-linux-gnu" not in text
    assert "x86_64-unknown-linux-gnu" not in _curl_log(tmp_path)
    assert _cargo_log(tmp_path) == ""


@needs_bash
def test_install_sh_source_install_is_explicit_and_skips_download(tmp_path: Path) -> None:
    proc = _run_install(
        tmp_path,
        "download-fail",
        extra_env={"S3A_INSTALL_FROM_SOURCE": "1"},
    )
    assert proc.returncode == 0
    assert _curl_log(tmp_path) == ""
    assert "cargo install s3a-cli" in _cargo_log(tmp_path)
    assert "S3A_INSTALL_FROM_SOURCE=1" in proc.stdout


@needs_bash
def test_install_sh_source_install_keeps_cargo_failure(tmp_path: Path) -> None:
    proc = _run_install(
        tmp_path,
        "ok",
        extra_env={"S3A_INSTALL_FROM_SOURCE": "1"},
        cargo_exit=3,
    )
    assert proc.returncode == 3
    assert _curl_log(tmp_path) == ""


@needs_bash
def test_install_sh_installs_when_tag_archive_and_checksum_match(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "ok")
    assert proc.returncode == 0, _combined(proc)
    assert "installed successfully" in proc.stdout
    assert (tmp_path / "home" / ".local" / "bin" / "s3a").exists()
    assert _cargo_log(tmp_path) == ""
    assert "v9.9.9-repro" in _curl_log(tmp_path)


@needs_bash
def test_install_sh_fails_when_archive_has_no_s3a_member(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "ok", s3a_body=None)
    text = _combined(proc)
    assert proc.returncode != 0
    assert "installed successfully" not in text
    assert "failed to extract s3a" in text
    assert not (tmp_path / "home" / ".local" / "bin" / "s3a").exists()


@needs_bash
def test_install_sh_fails_when_installed_binary_does_not_run(tmp_path: Path) -> None:
    proc = _run_install(tmp_path, "ok", s3a_body="#!/bin/sh\nexit 1\n")
    text = _combined(proc)
    assert proc.returncode != 0
    assert "installed successfully" not in text
    assert "did not run" in text


def test_install_ps1_does_not_invent_a_tag_or_hand_arm64_the_x64_zip() -> None:
    text = (ROOT / "install.ps1").read_text(encoding="utf-8")
    assert "v0.1.0" not in text
    assert "Refusing to install the x64 zip" in text
    assert "S3A_INSTALL_FROM_SOURCE" in text
    assert "Compiling from source" not in text
    # A failed download must report the URL instead of switching to cargo.
    assert "Prebuilt binary release asset not found" not in text


@pytest.mark.parametrize("script_name", GATE_SCRIPTS)
def test_gate_script_refuses_without_admin_secret(script_name: str) -> None:
    env = {
        "PATH": os.environ.get("PATH", ""),
        "GATE_URL": "http://127.0.0.1:9",
        "BASE_URL": "http://127.0.0.1:9",
    }
    proc = subprocess.run(
        ["node", str(SCRIPTS / script_name)],
        env=env,
        capture_output=True,
        text=True,
        check=False,
        timeout=10,
    )
    assert proc.returncode == 1
    assert "ADMIN_SECRET is not set" in proc.stderr
    assert "Bearer " not in proc.stdout
    assert "Bearer " not in proc.stderr


def test_named_gate_scripts_and_package_json_have_no_admin_bearer_literal() -> None:
    for name in GATE_SCRIPTS:
        text = (SCRIPTS / name).read_text(encoding="utf-8")
        assert "process.env.ADMIN_SECRET" in text
        assert re.search(r"""ADMIN_SECRET\s*=\s*["']""", text) is None
        assert re.search(r"process\.env\.ADMIN_SECRET\s*\|\|", text) is None
    package_json = (ROOT / "package.json").read_text(encoding="utf-8")
    assert "Bearer " not in package_json
    assert re.search(r"""ADMIN_SECRET\s*[:=]\s*["']""", package_json) is None


def test_registry_writes_fail_closed_when_token_unset(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("S3A_REGISTRY_TOKEN", raising=False)
    monkeypatch.delenv("S3A_REGISTRY_ALLOW_UNAUTHENTICATED_TEST_WRITES", raising=False)
    app = srv.RegistryServerApp(
        archive_path=tmp_path / "verified_registry.s3a",
        lrs_client=lrs_sync.S3aLrsSyncClient(base_url="https://lrs.example.test", token="t"),
    )
    assert app.registry_token is None
    assert app.is_authorized_write(None) is False
    assert app.is_authorized_write("Bearer nope") is False
    monkeypatch.setenv("S3A_REGISTRY_ALLOW_UNAUTHENTICATED_TEST_WRITES", "true")
    assert app.is_authorized_write(None) is False
    monkeypatch.setenv("S3A_REGISTRY_ALLOW_UNAUTHENTICATED_TEST_WRITES", "1")
    assert app.is_authorized_write(None) is True


def test_registry_token_still_required_when_set(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("S3A_REGISTRY_ALLOW_UNAUTHENTICATED_TEST_WRITES", "1")
    app = srv.RegistryServerApp(
        archive_path=tmp_path / "verified_registry.s3a",
        registry_token="secret-reg-token",
        lrs_client=lrs_sync.S3aLrsSyncClient(base_url="https://lrs.example.test", token="t"),
    )
    assert app.is_authorized_write(None) is False
    assert app.is_authorized_write("Bearer wrong") is False
    assert app.is_authorized_write("Bearer secret-reg-token") is True


def test_lrs_url_is_required(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("S3A_LRS_URL", raising=False)
    with pytest.raises(RuntimeError, match="S3A_LRS_URL"):
        lrs_sync.get_lrs_config()
    monkeypatch.setenv("S3A_LRS_URL", "   ")
    with pytest.raises(RuntimeError, match="S3A_LRS_URL"):
        lrs_sync.get_lrs_config()
    monkeypatch.delenv("S3A_LRS_URL", raising=False)
    with pytest.raises(RuntimeError, match="S3A_LRS_URL"):
        lrs_sync.S3aLrsSyncClient()


def test_explicit_lrs_base_url_does_not_need_the_env(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("S3A_LRS_URL", raising=False)
    monkeypatch.delenv("S3A_LRS_TOKEN", raising=False)
    client = lrs_sync.S3aLrsSyncClient(base_url="https://lrs.example.test", token="t")
    assert client.base_url == "https://lrs.example.test"
    assert client.token == "t"


def test_main_exits_nonzero_when_batches_are_only_queued(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("S3A_LRS_URL", "http://127.0.0.1:9")
    statements = tmp_path / "stmts.jsonl"
    statements.write_text('{"id":"repro"}\n', encoding="utf-8")
    rc = lrs_sync.main(
        [
            "--statements",
            str(statements),
            "--session-id",
            "repro-session",
            "--queue",
            str(tmp_path / "queue.jsonl"),
        ]
    )
    assert rc == 1
