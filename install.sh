#!/usr/bin/env bash
set -euo pipefail

# S3A One-Line Installer for Linux and macOS
REPO="ashleycribb/s3a-storage"
INSTALL_DIR="${HOME}/.local/bin"

echo "================================================="
echo "   Stratified Simplicial Storage Architecture   "
echo "                 S3A Installer                  "
echo "================================================="

# Chosen before any download, so a failed release fetch cannot be hidden by a source build.
if [ "${S3A_INSTALL_FROM_SOURCE:-}" = "1" ]; then
  echo "S3A_INSTALL_FROM_SOURCE=1: installing with 'cargo install s3a-cli' and not downloading a release."
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo is not installed." >&2
    exit 1
  fi
  cargo install s3a-cli
  exit 0
fi

OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"

case "${OS}" in
  linux)
    case "${ARCH}" in
      x86_64)
        TARGET="x86_64-unknown-linux-gnu"
        ARCHIVE_EXT="tar.gz"
        ;;
      aarch64|arm64)
        TARGET="aarch64-unknown-linux-gnu"
        ARCHIVE_EXT="tar.gz"
        ;;
      *)
        echo "Error: Unsupported Linux architecture: ${ARCH}" >&2
        exit 1
        ;;
    esac
    ;;
  darwin)
    case "${ARCH}" in
      arm64|aarch64)
        TARGET="aarch64-apple-darwin"
        ARCHIVE_EXT="tar.gz"
        ;;
      x86_64)
        echo "Error: no prebuilt S3A binary for macOS x86_64. Refusing to install the Linux x86_64 archive." >&2
        echo "Source install is separate: set S3A_INSTALL_FROM_SOURCE=1 before running this installer." >&2
        exit 1
        ;;
      *)
        echo "Error: Unsupported macOS architecture: ${ARCH}" >&2
        exit 1
        ;;
    esac
    ;;
  *)
    echo "Error: Unsupported operating system: ${OS}" >&2
    echo "For Windows, run install.ps1 in PowerShell." >&2
    exit 1
    ;;
esac

ARCHIVE_NAME="s3a-${TARGET}.${ARCHIVE_EXT}"
CHECKSUM_NAME="${ARCHIVE_NAME}.sha256"

API_URL="https://api.github.com/repos/${REPO}/releases/latest"
if ! API_BODY=$(curl -fsSL "${API_URL}"); then
  echo "Error: failed to read the latest release tag from ${API_URL}" >&2
  exit 1
fi
PARSED_TAGS=$(printf '%s\n' "${API_BODY}" | sed -nE 's/.*"tag_name"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p')
LATEST_TAG=${PARSED_TAGS%%$'\n'*}
if [ -z "${LATEST_TAG}" ]; then
  echo "Error: GitHub API response from ${API_URL} did not include a release tag." >&2
  exit 1
fi

BASE_URL="https://github.com/${REPO}/releases/download/${LATEST_TAG}"
DOWNLOAD_URL="${BASE_URL}/${ARCHIVE_NAME}"
CHECKSUM_URL="${BASE_URL}/${CHECKSUM_NAME}"

TMP_DIR=$(mktemp -d)
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "Downloading S3A (${LATEST_TAG} for ${TARGET})..."
if ! curl -fsSL "${DOWNLOAD_URL}" -o "${TMP_DIR}/${ARCHIVE_NAME}"; then
  echo "Error: failed to download ${DOWNLOAD_URL}" >&2
  exit 1
fi

if ! curl -fsSL "${CHECKSUM_URL}" -o "${TMP_DIR}/${CHECKSUM_NAME}"; then
  echo "Error: checksum file missing or failed to download ${CHECKSUM_URL}" >&2
  exit 1
fi

echo "Verifying SHA-256 checksum..."
if ! (
  cd "${TMP_DIR}"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum -c "${CHECKSUM_NAME}"
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 -c "${CHECKSUM_NAME}"
  else
    echo "Error: neither sha256sum nor shasum is available; refusing to install without checksum verification." >&2
    exit 1
  fi
); then
  echo "Error: checksum verification failed for ${CHECKSUM_URL}" >&2
  exit 1
fi

mkdir -p "${INSTALL_DIR}"
echo "Extracting binary to ${INSTALL_DIR}..."
# Release tarballs are `tar -C "$STAGE_DIR" .`, so the member is `./s3a`.
if ! tar -xzf "${TMP_DIR}/${ARCHIVE_NAME}" -C "${INSTALL_DIR}" ./s3a; then
  echo "Error: failed to extract s3a from ${ARCHIVE_NAME}" >&2
  exit 1
fi

if ! chmod +x "${INSTALL_DIR}/s3a"; then
  echo "Error: failed to mark ${INSTALL_DIR}/s3a executable" >&2
  exit 1
fi

# Check PATH
if [[ ":$PATH:" != *":${INSTALL_DIR}:"* ]]; then
  echo ""
  echo "Note: ${INSTALL_DIR} is not in your PATH."
  echo "Add it by adding the following to ~/.bashrc or ~/.zshrc:"
  echo '  export PATH="$HOME/.local/bin:$PATH"'
fi

echo ""
# `--version` is not a command (exit 1). `help` prints the version banner and exits 0.
if ! "${INSTALL_DIR}/s3a" help; then
  echo "Error: ${INSTALL_DIR}/s3a did not run" >&2
  exit 1
fi

echo ""
echo "================================================="
echo "S3A installed successfully!"
echo ""
echo "Next steps:"
echo "  1. Initialize your first vault:"
echo "     s3a init"
echo "  2. Run the interactive tour:"
echo "     s3a tour"
echo "  3. See available commands:"
echo "     s3a help"
echo "================================================="
