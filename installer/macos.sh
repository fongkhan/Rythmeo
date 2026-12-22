#!/bin/bash
# Construit Rythmeo.app et son image disque dans dist, pour le processeur de la machine, puis les vérifie.
# Nécessite Rust, Python 3 et ce que demande macos-ffmpeg.sh.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
export MACOSX_DEPLOYMENT_TARGET=11.0
ff=$(bash installer/macos-ffmpeg.sh)
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
arch=$(uname -m)
case "$arch" in
  arm64) label=Apple-Silicon; triple=aarch64-apple-darwin ;;
  x86_64) label=Intel; triple=x86_64-apple-darwin ;;
  *) echo "Processeur inconnu : $arch" >&2; exit 1 ;;
esac
cargo build --locked --release -p rythmeo-app

stage="$root/target/macos"
app="$stage/Rythmeo.app"
rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Resources" "$stage/Rythmeo.iconset"
cp target/release/rythmeo "$app/Contents/MacOS/"
cp "$ff/ffmpeg" "$ff/ffprobe" "$app/Contents/Helpers/"
cp "$ff"/*.txt CHANGELOG.md "$app/Contents/Resources/"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
python3 tools/licences.py "$triple" "$app/Contents/Resources/THIRD-PARTY.txt"
cargo run -q --locked --release -p rythmeo-app --example icon -- "$stage/Rythmeo.iconset"
iconutil -c icns "$stage/Rythmeo.iconset" -o "$app/Contents/Resources/Rythmeo.icns"
cargo run -q --locked --release -p rythmeo-app --example icon -- "$stage/Detx.iconset" detx
iconutil -c icns "$stage/Detx.iconset" -o "$app/Contents/Resources/Detx.icns"

cat > "$app/Contents/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>NSMicrophoneUsageDescription</key><string>Rythmeo enregistre les voix de doublage, à votre demande.</string>
  <key>CFBundleName</key><string>Rythmeo</string>
  <key>CFBundleDisplayName</key><string>Rythmeo</string>
  <key>CFBundleIdentifier</key><string>io.github.fongkhan.rythmeo</string>
  <key>CFBundleExecutable</key><string>rythmeo</string>
  <key>CFBundleIconFile</key><string>Rythmeo</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleDevelopmentRegion</key><string>fr</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Logiciel libre, GNU GPL version 3</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Bande rythmo DetX</string>
      <key>CFBundleTypeIconFile</key><string>Detx</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>LSHandlerRank</key><string>Owner</string>
      <key>LSItemContentTypes</key><array><string>io.github.fongkhan.rythmeo.detx</string></array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Détection Cappella</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>CFBundleTypeExtensions</key><array><string>det</string></array>
    </dict>
  </array>
  <key>UTImportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key><string>io.github.fongkhan.rythmeo.detx</string>
      <key>UTTypeDescription</key><string>Bande rythmo DetX</string>
      <key>UTTypeIconFile</key><string>Detx</string>
      <key>UTTypeConformsTo</key><array><string>public.xml</string></array>
      <key>UTTypeTagSpecification</key>
      <dict><key>public.filename-extension</key><array><string>detx</string></array></dict>
    </dict>
  </array>
</dict>
</plist>
END
plutil -lint "$app/Contents/Info.plist"

# Signature locale : sans elle, une application Apple Silicon ne se lance pas. Ce n'est pas une signature Apple.
codesign --force -s - "$app/Contents/Helpers/ffmpeg" "$app/Contents/Helpers/ffprobe"
codesign --force -s - "$app"
codesign --verify --deep --strict "$app"

# Vérifie ce qui sera livré.
if otool -L "$app/Contents/MacOS/rythmeo" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)'; then
  echo "L'application dépend d'une bibliothèque qui n'est pas livrée" >&2
  exit 1
fi
"$app/Contents/Helpers/ffmpeg" -hide_banner -version | head -1
"$app/Contents/Helpers/ffprobe" -hide_banner -version | head -1

mkdir "$stage/image"
cp -R "$app" "$stage/image/"
ln -s /Applications "$stage/image/Applications"
cp LICENSE "$stage/image/LICENSE.txt"
mkdir -p dist
dmg="dist/Rythmeo-$version-macOS-$label.dmg"
rm -f "$dmg"
hdiutil create -quiet -volname "Rythmeo $version" -srcfolder "$stage/image" -format UDZO -fs HFS+ "$dmg"
hdiutil verify -quiet "$dmg"
ls -l "$dmg"
shasum -a 256 "$dmg"
