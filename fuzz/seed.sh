#!/usr/bin/env bash
# Builds fuzz corpora from the conformance vectors (spec-vectors/*.s3a are generated, not committed).
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
# cwd is a temp dir, so rustup will not see rust-toolchain.toml. +stable is that file's channel.
# --bin selects the generator; this package also builds s3a-conformance.
(cd "$tmp" && cargo +stable run -q --manifest-path "$OLDPWD/../Cargo.toml" -p s3a-spec-vectors --bin s3a-spec-vectors)
for t in tile_header sealed_footer vault_grant edge_reader schema_tile; do
  mkdir -p corpus/$t
  cp "$tmp"/spec-vectors/*.s3a corpus/$t/
done
echo "seeded $(ls corpus/tile_header | wc -l) files per target"
