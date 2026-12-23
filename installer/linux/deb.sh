#!/bin/bash
# Construit dist/rythmeo_<version>_<architecture>.deb. À lancer sur Ubuntu 22.04 (voir Dockerfile), pour marcher aussi sur les suivantes et sur Debian 12.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target} out=${1:-dist}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
cargo build --locked --release -p rythmeo-app --bin rythmeo --example icon

stage=$(mktemp -d)
chmod 755 "$stage"
bash installer/linux/files.sh "$target/release" "$stage/usr"
strip --strip-unneeded "$stage/usr/bin/rythmeo"
doc=$stage/usr/share/doc/rythmeo
mkdir -p "$doc" "$stage/DEBIAN"
python3 tools/licences.py "$(rustc -vV | sed -n 's/^host: //p')" "$doc/THIRD-PARTY.txt"
gzip -9n "$doc/THIRD-PARTY.txt"
{ echo "rythmeo ($version) stable; urgency=medium"; echo; echo "  * Voir Aide > Notes de version, ou https://github.com/fongkhan/Rythmeo/releases"; echo
  echo " -- fongkhan <fongkhan@users.noreply.github.com>  $(date -uR)"; } | gzip -9n > "$doc/changelog.gz"
cat > "$doc/copyright" <<END
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Rythmeo
Source: https://github.com/fongkhan/Rythmeo

Files: *
Copyright: 2026 fongkhan
License: GPL-3.0-only
 Le texte de la licence est dans /usr/share/common-licenses/GPL-3.
 Les bibliothèques liées et leurs licences sont dans THIRD-PARTY.txt.gz.
END

# FFmpeg décode, Zenity affiche les questions ; le correcteur et la voix sont facultatifs.
cat > "$stage/DEBIAN/control" <<END
Package: rythmeo
Version: $version
Architecture: $arch
Maintainer: fongkhan <fongkhan@users.noreply.github.com>
Installed-Size: $(du -ks "$stage/usr" | cut -f1)
Section: video
Priority: optional
Homepage: https://rythmeo.fongkhan.com
Depends: libc6 (>= $(objdump -T "$stage/usr/bin/rythmeo" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1 | cut -d_ -f2)), libgcc-s1, libasound2t64 | libasound2, libegl1, libgl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libx11-6, libx11-xcb1, libxcursor1, libxi6, ffmpeg, zenity, xdg-utils
Recommends: hunspell, hunspell-fr | hunspell-dictionary, speech-dispatcher, gnome-keyring | kwalletmanager, xdg-desktop-portal
Description: bande rythmo pour le doublage
 Rythmeo fait défiler les répliques d'un film sous l'image, au rythme des
 lèvres, pour que les comédiens le doublent : détection, écriture,
 enregistrement des voix et exports. Il lit et écrit les fichiers .detx
 de Cappella.
END
mkdir -p "$out"
dpkg-deb --root-owner-group -Zxz --build "$stage" "$out/rythmeo_${version}_$arch.deb"
rm -r "$stage"
