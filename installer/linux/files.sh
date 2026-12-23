#!/bin/bash
# Range Rythmeo dans un dossier « usr » : files.sh <exécutables> <préfixe>. Sert au .deb et au Flatpak.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$here/../..
bin=$1 to=$2 id=io.github.fongkhan.Rythmeo
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)

install -Dm755 "$bin/rythmeo" "$to/bin/rythmeo"
install -Dm644 "$here/$id.desktop" "$to/share/applications/$id.desktop"
install -Dm644 "$here/$id.xml" "$to/share/mime/packages/$id.xml"
install -d "$to/share/metainfo"
sed "s/@VERSION@/$version/; s/@DATE@/${RELEASE_DATE:-$(date -u +%F)}/" "$here/$id.metainfo.xml" > "$to/share/metainfo/$id.metainfo.xml"

tmp=$(mktemp -d)
"$bin/examples/icon" "$tmp/app"
"$bin/examples/icon" "$tmp/detx" detx
for n in 16 32 128 256 512; do
  install -Dm644 "$tmp/app/icon_${n}x$n.png" "$to/share/icons/hicolor/${n}x$n/apps/$id.png"
  install -Dm644 "$tmp/detx/icon_${n}x$n.png" "$to/share/icons/hicolor/${n}x$n/mimetypes/$id.Detx.png"
done
rm -r "$tmp"
