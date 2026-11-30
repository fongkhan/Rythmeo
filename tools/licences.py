"""Régénère THIRD-PARTY.txt : les licences des bibliothèques liées dans l'exécutable Windows.

    python tools/licences.py
    python tools/licences.py aarch64-apple-darwin sortie.txt
"""
import glob
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--filter-platform", sys.argv[1] if len(sys.argv) > 1 else "x86_64-pc-windows-msvc"],
    cwd=ROOT, capture_output=True, check=True).stdout)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Dépendances d'exécution seulement : ni compilation, ni tests.
todo = [p["id"] for p in meta["packages"] if p["name"] == "rythmeo-app"]
linked = set()
while todo:
    i = todo.pop()
    if i in linked:
        continue
    linked.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

texts = {}
without = []
for p in sorted((packages[i] for i in linked if packages[i]["source"]), key=lambda p: (p["name"], p["version"])):
    name = f'{p["name"]} {p["version"]} ({p["license"] or "voir le fichier"})'
    folder = os.path.dirname(p["manifest_path"])
    files = sorted(f for pat in ("LICEN[CS]E*", "COPYING*", "NOTICE*", "UNLICENSE*", "*/*LICENSE*", "*/*/*OFL*", "*/*UFL*")
                   for f in glob.glob(os.path.join(glob.escape(folder), pat)) if os.path.isfile(f))
    if not files:
        without.append((name, p.get("repository") or "", ", ".join(p["authors"])))
    for f in files:
        with open(f, encoding="utf-8", errors="replace") as h:
            texts.setdefault(h.read().replace("\r\n", "\n").strip(), set()).add(name)

out = ["Rythmeo utilise les bibliothèques suivantes, sous leurs propres licences.", ""]
out += ["Sans fichier de licence dans leur paquet (licence déclarée entre parenthèses) :", ""]
out += [f"- {n}  {r}  {a}".rstrip() for n, r, a in without]
for text, names in sorted(texts.items(), key=lambda t: (-len(t[1]), sorted(t[1]))):
    out += ["", "=" * 78, *sorted(names), "-" * 78, text]
with open(sys.argv[2] if len(sys.argv) > 2 else os.path.join(ROOT, "THIRD-PARTY.txt"), "w", encoding="utf-8", newline="\n") as h:
    h.write("\n".join(out) + "\n")
print(len(linked), "paquets,", len(texts), "textes,", len(without), "sans fichier")
