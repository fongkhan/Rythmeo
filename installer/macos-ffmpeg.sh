#!/bin/bash
# Construit le FFmpeg LGPL livré avec Rythmeo sur macOS, pour le processeur de la machine. Affiche son dossier.
# Nécessite les outils Xcode, et : brew install meson ninja nasm pkgconf
set -euo pipefail

# Révisions figées : git vérifie lui-même que le contenu leur correspond.
FFMPEG_TAG=n8.1.3
FFMPEG_REV=1041abdc962f4cc4f394aa8de9dc5236c0c3b9e7
DAV1D_TAG=1.5.5
DAV1D_REV=6c7bee685677fd997a431302be4fea8ea4017606

root=$(cd "$(dirname "$0")/.." && pwd)
work="$root/target/macos-ffmpeg"
out="$work/out"
stamp="$FFMPEG_REV $DAV1D_REV $(uname -m) 1"
if [ "$(cat "$out/stamp" 2>/dev/null || true)" = "$stamp" ]; then
  echo "$out"
  exit
fi

export MACOSX_DEPLOYMENT_TARGET=11.0
rm -rf "$work"
mkdir -p "$out"

fetch() { # dossier, adresse, étiquette, révision
  git -c advice.detachedHead=false clone -q --depth 1 --branch "$3" "$2" "$work/$1" >&2
  local got
  got=$(git -C "$work/$1" rev-parse HEAD)
  if [ "$got" != "$4" ]; then
    echo "$1 : révision $got au lieu de $4" >&2
    exit 1
  fi
}
fetch dav1d https://code.videolan.org/videolan/dav1d.git "$DAV1D_TAG" "$DAV1D_REV"
fetch ffmpeg https://github.com/FFmpeg/FFmpeg.git "$FFMPEG_TAG" "$FFMPEG_REV"

{
  # AV1 : le décodeur interne de FFmpeg exige une carte graphique récente.
  cd "$work/dav1d"
  meson setup build --prefix="$work/deps" --libdir=lib --buildtype=release --default-library=static -Denable_tools=false -Denable_tests=false
  ninja -C build install

  cd "$work/ffmpeg"
  PKG_CONFIG_PATH="$work/deps/lib/pkgconfig" ./configure --prefix="$work/install" --pkg-config-flags=--static \
    --disable-autodetect --enable-zlib --enable-bzlib --enable-iconv --enable-libdav1d \
    --disable-network --disable-doc --disable-ffplay --disable-debug \
    --extra-cflags=-mmacosx-version-min=11.0 --extra-ldflags=-mmacosx-version-min=11.0 --extra-libs=-liconv
  make -j"$(sysctl -n hw.ncpu)"
  make install
} >&2

# Rien d'autre que le système : sinon l'application ne marcherait que sur la machine de construction.
for t in ffmpeg ffprobe; do
  cp "$work/install/bin/$t" "$out/"
  if otool -L "$out/$t" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)' >&2; then
    echo "$t dépend d'une bibliothèque qui n'est pas livrée" >&2
    exit 1
  fi
done
if "$out/ffmpeg" -hide_banner -version | grep -E -- '--enable-(gpl|nonfree)' >&2; then exit 1; fi

cp "$work/ffmpeg/COPYING.LGPLv2.1" "$out/LICENSE-FFmpeg.txt"
cp "$work/dav1d/COPYING" "$out/LICENSE-dav1d.txt"
cat > "$out/LISEZ-MOI-FFmpeg.txt" <<END
Rythmeo utilise FFmpeg (https://ffmpeg.org), distribué sous licence LGPL : voir LICENSE-FFmpeg.txt.
FFmpeg est un programme séparé, non modifié ; vous pouvez remplacer ffmpeg et ffprobe par une autre version
(dans Rythmeo.app/Contents/Helpers, ou dans le dossier désigné par la variable RYTHMEO_FFMPEG).

$("$out/ffmpeg" -hide_banner -version | head -3)
FFmpeg : https://github.com/FFmpeg/FFmpeg, étiquette $FFMPEG_TAG, révision $FFMPEG_REV
dav1d (licence BSD, LICENSE-dav1d.txt) : https://code.videolan.org/videolan/dav1d, étiquette $DAV1D_TAG, révision $DAV1D_REV
Recette de construction : installer/macos-ffmpeg.sh, dans les sources de Rythmeo.
END
echo "$stamp" > "$out/stamp"
echo "$out"
