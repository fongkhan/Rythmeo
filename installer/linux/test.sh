#!/bin/bash
# Installe le .deb donné sur une machine neuve (en root), ouvre un fichier par le système d'écran virtuel, puis désinstalle.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
apt-get update -qq
apt-get install -y -qq --no-install-recommends "$(realpath "$1")" xvfb xauth xdg-utils shared-mime-info libfile-mimeinfo-perl libgl1-mesa-dri imagemagick x11-apps > /tmp/apt.log 2>&1 || { tail -20 /tmp/apt.log; exit 1; }
echo "ok  installé"
if ldd /usr/bin/rythmeo | grep "not found"; then exit 1; fi
tmp=$(mktemp -d)
printf '<?xml version="1.0" encoding="UTF-8"?>\n<detx><header><title>Essai</title></header><roles/><body/></detx>\n' > "$tmp/Essai à ouvrir.detx"
type=$(xdg-mime query filetype "$tmp/Essai à ouvrir.detx")
[ "$type" = application/x-detx ] || { echo "type : $type"; exit 1; }
[ "$(xdg-mime query default application/x-detx)" = io.github.fongkhan.Rythmeo.desktop ] || { echo "pas associé"; exit 1; }
echo "ok  .detx associé à Rythmeo"
export RYTHMEO_DATA=$tmp/data LIBGL_ALWAYS_SOFTWARE=1 XDG_RUNTIME_DIR=$tmp
Xvfb :9 -screen 0 1400x900x24 > /dev/null 2>&1 &
export DISPLAY=:9
sleep 1
rythmeo "$tmp/Essai à ouvrir.detx" > "$tmp/log" 2>&1 &
app=$!
for _ in $(seq 40); do grep -q Essai "$tmp/data/settings.json" 2>/dev/null && break; sleep 0.5; done
kill -0 $app || { echo "arrêté :"; cat "$tmp/log"; exit 1; }
grep -q Essai "$tmp/data/settings.json" || { echo "fichier pas ouvert"; cat "$tmp/log"; exit 1; }
if grep -i panick "$tmp/log"; then exit 1; fi
echo "ok  fichier ouvert"
sleep 1
[ -z "${2:-}" ] || xwd -root -silent | convert xwd:- "$2"
kill $app
apt-get remove -y -qq rythmeo > /dev/null
[ ! -e /usr/bin/rythmeo ]
echo "ok  désinstallé"
