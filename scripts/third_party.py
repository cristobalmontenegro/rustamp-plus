#!/usr/bin/env python3
"""Genera THIRD-PARTY-LICENSES.txt: crates de Rust usados (nombre, versión,
licencia, repositorio) y recursos incluidos (fuentes)."""
import json
import subprocess
import sys

meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked"],
    check=True, capture_output=True, text=True).stdout)
own = {p["name"] for p in meta["packages"] if p["source"] is None}
# Solo lo que entra en el ejecutable: dependencias normales alcanzables.
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
pkgs = {p["id"]: p for p in meta["packages"]}
root = next(p["id"] for p in meta["packages"] if p["name"] == "rustamp-app")
seen, stack = set(), [root]
while stack:
    pid = stack.pop()
    if pid in seen:
        continue
    seen.add(pid)
    for dep in nodes[pid]["deps"]:
        if any(k["kind"] is None for k in dep["dep_kinds"]):
            stack.append(dep["pkg"])
rows = sorted({(pkgs[i]["name"], pkgs[i]["version"], pkgs[i].get("license") or "?",
                pkgs[i].get("repository") or "") for i in seen if pkgs[i]["name"] not in own})
out = ["RustAMP+ — avisos de terceros / third-party notices", "=" * 52, "",
       "Fuente incluida:",
       "  Silkscreen (tema Pixel/Classic) — Jason Kottke — SIL Open Font License 1.1",
       "  https://github.com/googlefonts/silkscreen", "",
       f"Crates de Rust enlazados en el ejecutable ({len(rows)}):", ""]
out += [f"  {n} {v} — {l}  {r}".rstrip() for n, v, l, r in rows]
out += ["", "Los textos completos de cada licencia están en el repositorio de cada crate",
        "(MIT, Apache-2.0, BSD, Zlib, MPL-2.0, ISC, Unicode-3.0, etc.)."]
path = sys.argv[1] if len(sys.argv) > 1 else "THIRD-PARTY-LICENSES.txt"
open(path, "w", encoding="utf-8").write("\n".join(out) + "\n")
print(f"{path}: {len(rows)} crates")
