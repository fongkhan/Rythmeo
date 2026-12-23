#!/bin/bash
# Construit dist/rythmeo_<version>_<architecture>.flatpak. Demande flatpak-builder et le SDK Rust de Flathub.
set -euo pipefail
cd "$(dirname "$0")/../.."
id=io.github.fongkhan.Rythmeo work=${WORK:-target/flatpak} out=${1:-dist}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
python3 tools/cargo_sources.py installer/linux/cargo-sources.json
flatpak-builder --force-clean --disable-rofiles-fuse --state-dir="$work/state" --repo="$work/repo" "$work/app" "installer/linux/$id.yml"
mkdir -p "$out"
flatpak build-bundle "$work/repo" "$out/rythmeo_${version}_$(uname -m).flatpak" "$id" --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo
