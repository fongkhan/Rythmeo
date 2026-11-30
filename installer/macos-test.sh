#!/bin/bash
# Lance l'application de l'image disque, lui fait ouvrir un fichier par le système, puis lui demande de quitter.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dmg=$(ls -t "$root"/dist/*.dmg | head -1)
tmp=$(mktemp -d)
cleanup() {
  pkill -f "$tmp/Rythmeo.app" 2>/dev/null || true
  hdiutil detach -quiet "$tmp/mnt" 2>/dev/null || true
}
trap cleanup EXIT
mkdir "$tmp/mnt" "$tmp/data"
hdiutil attach -quiet -nobrowse -mountpoint "$tmp/mnt" "$dmg"
cp -R "$tmp/mnt/Rythmeo.app" "$tmp/"
app="$tmp/Rythmeo.app"
detx="$tmp/Essai à ouvrir.detx"
cat > "$detx" <<END
<?xml version="1.0" encoding="UTF-8"?>
<detx><header><title>Essai</title></header><roles/><body/></detx>
END

fail() {
  echo "Échec : $1" >&2
  screencapture -x "$root/dist/echec.png" || true
  ls -lR "$tmp/data" >&2 || true
  cat "$tmp/log" >&2 || true
  exit 1
}
running() { pgrep -f "$app/Contents/MacOS/rythmeo" >/dev/null; }
opened() { grep -q 'Essai' "$tmp/data/settings.json" 2>/dev/null; }

# Le fichier arrive par Apple Event, comme depuis le Finder ; l'ouvrir l'ajoute aux fichiers récents.
open -n -a "$app" --env "RYTHMEO_DATA=$tmp/data" --stdout "$tmp/log" --stderr "$tmp/log" "$detx"
for _ in $(seq 60); do opened && break; sleep 0.5; done
running || fail "l'application s'est arrêtée"
opened || fail "le fichier demandé au lancement n'est pas ouvert"
echo "ok  fichier ouvert au lancement"

autre="$tmp/Second.detx"
cp "$detx" "$autre"
open -a "$app" "$autre"
for _ in $(seq 60); do grep -q 'Second' "$tmp/data/settings.json" && break; sleep 0.5; done
grep -q 'Second' "$tmp/data/settings.json" || fail "le fichier demandé ensuite n'est pas ouvert"
echo "ok  fichier ouvert pendant l'exécution"
screencapture -x "$root/dist/capture.png" || true

osascript -e "tell application \"$app\" to quit" || true
for _ in $(seq 40); do running || break; sleep 0.5; done
if running; then fail "l'application ne quitte pas"; fi
if grep -qi panick "$tmp/log"; then fail "erreur à la fermeture"; fi
echo "ok  l'application quitte"
