"""Écrit la liste des bibliothèques Rust à télécharger avant la construction du Flatpak, qui se fait sans réseau.

    python tools/cargo_sources.py installer/linux/cargo-sources.json
"""
import json
import os
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
with open(os.path.join(ROOT, "Cargo.lock"), "rb") as h:
    packages = [p for p in tomllib.load(h)["package"] if "source" in p]

out = []
for p in packages:
    assert p["source"] == "registry+https://github.com/rust-lang/crates.io-index", f'{p["name"]} ne vient pas de crates.io'
    folder = f'cargo/vendor/{p["name"]}-{p["version"]}'
    out.append({"type": "archive", "archive-type": "tar-gzip", "url": f'https://static.crates.io/crates/{p["name"]}/{p["name"]}-{p["version"]}.crate',
                "sha256": p["checksum"], "dest": folder})
    out.append({"type": "inline", "contents": json.dumps({"package": p["checksum"], "files": {}}), "dest": folder, "dest-filename": ".cargo-checksum.json"})
out.append({"type": "inline", "contents": '[source.vendored-sources]\ndirectory = "cargo/vendor"\n\n[source.crates-io]\nreplace-with = "vendored-sources"\n',
            "dest": "cargo", "dest-filename": "config.toml"})
with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as h:
    json.dump(out, h, indent=1)
    h.write("\n")
print(len(packages), "bibliothèques")
