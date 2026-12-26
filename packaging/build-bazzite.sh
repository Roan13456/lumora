#!/bin/sh
# Packs a finished `cargo build --release` for Bazzite (home-folder install).
# The archive is written to the repository root.
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BIN="${CARGO_TARGET_DIR:-target}/release"
N="lumora-$V-bazzite-x86_64"
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/$N/bin"
cp "$BIN/lumora" "$BIN/lumorad" "$BIN/lumora-gui" "$T/$N/bin/"
cp packaging/bazzite/install.sh "$T/$N/Install-Lumora.sh"
cp packaging/lumora.service packaging/lumora.desktop README.md LICENSE probe/probe-linux.py "$T/$N/"
mkdir "$T/$N/setup"
cp packaging/system/* packaging/clevo-driver/lumora_clevo.c packaging/clevo-driver/Kbuild \
  packaging/60-lumora.rules "$BIN/lumora-keys" "$T/$N/setup/"
tar czf "$N.tar.gz" --owner=0 --group=0 -C "$T" "$N"
echo "$N.tar.gz"
