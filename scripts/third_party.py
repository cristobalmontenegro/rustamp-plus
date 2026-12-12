#!/usr/bin/env python3
"""Genera THIRD-PARTY-LICENSES.txt: cada crate de Rust que entra en el
ejecutable (nombre, versión, licencia, repositorio) y el texto completo de sus
licencias (los archivos LICENSE/COPYING/NOTICE que trae el crate, también los
de la biblioteca en C que traiga dentro, como LAME o libvorbis).

    scripts/third_party.py [salida]        escribe el archivo
    scripts/third_party.py --check [ruta]  falla si el archivo no está al día

Usa `cargo metadata`; las fuentes de los crates deben estar descargadas
(`cargo fetch`)."""
import hashlib
import json
import os
import subprocess
import sys

NAMES = ("license", "licence", "copying", "notice", "unlicense", "authors")


def license_files(root):
    """Archivos de licencia del crate y de lo que traiga vendorizado (2 niveles)."""
    found = []
    for depth_dir, dirs, files in os.walk(root):
        rel = os.path.relpath(depth_dir, root)
        depth = 0 if rel == "." else rel.count(os.sep) + 1
        dirs[:] = sorted(d for d in dirs if depth < 2 and d not in ("target", ".git", "tests", "benches"))
        for f in sorted(files):
            low = f.lower()
            if low.startswith(NAMES) and not low.endswith((".rs", ".py", ".sh", ".c", ".h")):
                if low.startswith("authors") and depth > 0:
                    continue
                found.append(os.path.join(depth_dir, f))
    return found


def main():
    args = sys.argv[1:]
    check = "--check" in args
    args = [a for a in args if a != "--check"]
    path = args[0] if args else "THIRD-PARTY-LICENSES.txt"
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        check=True, capture_output=True, text=True).stdout)
    own = {p["name"] for p in meta["packages"] if p["source"] is None}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    pkgs = {p["id"]: p for p in meta["packages"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == "rustamp-app")
    # Solo lo que entra en el ejecutable (con las features por defecto):
    # dependencias normales alcanzables según la resolución de cargo.
    seen, stack = set(), [root]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    crates = sorted((pkgs[i] for i in seen if pkgs[i]["name"] not in own),
                    key=lambda p: (p["name"], p["version"]))

    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    standard_dir = os.path.join(here, "LICENSES")
    texts = {}   # hash -> (texto, [crates])
    order = []
    bare = []    # crates sin archivo de licencia: (crate, id elegido)
    for p in crates:
        base = os.path.dirname(p["manifest_path"])
        if not os.path.isfile(p["manifest_path"]):
            print(f'falta el código de {p["name"]} {p["version"]}: ejecuta `cargo fetch --locked`', file=sys.stderr)
            sys.exit(1)
        files = license_files(base)
        if p.get("license_file"):
            lf = os.path.join(base, p["license_file"])
            if os.path.isfile(lf) and lf not in files:
                files.insert(0, lf)
        for f in files:
            try:
                t = open(f, encoding="utf-8", errors="replace").read().strip()
            except OSError:
                continue
            if not t:
                continue
            h = hashlib.sha256(t.encode()).hexdigest()
            label = f'{p["name"]} {p["version"]} ({os.path.relpath(f, base)})'
            if h not in texts:
                texts[h] = (t, [])
                order.append(h)
            texts[h][1].append(label)
        if not files:
            expr = (p.get("license") or "").replace("/", " OR ")
            ids = [t.strip("() ") for t in expr.replace(" AND ", " OR ").split(" OR ") if t.strip("() ")]
            chosen = next((i for i in ids if os.path.isfile(os.path.join(standard_dir, i + ".txt"))), None)
            if " AND " in expr:
                chosen = " + ".join(i for i in ids if os.path.isfile(os.path.join(standard_dir, i + ".txt")))
            if not chosen:
                print(f'sin texto de licencia para {p["name"]} ({expr})', file=sys.stderr)
                sys.exit(1)
            bare.append((p, chosen))

    out = ["RustAMP+ — avisos y licencias de terceros / third-party notices and licenses",
           "=" * 76, "",
           "El código propio de RustAMP+ es MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE).",
           "Resumen y forma de cumplir cada licencia: docs/LICENCIAS.md.", "",
           "Recursos incluidos:",
           "  Silkscreen (fuente de los temas Pixel y Classic) — Jason Kottke — SIL Open Font",
           "  License 1.1 (LICENSES/OFL-1.1.txt). https://github.com/googlefonts/silkscreen",
           "",
           "LAME (codificador MP3, dentro de mp3lame-sys) es LGPL: ver la sección LAME en",
           "docs/LICENCIAS.md para obtener su código fuente y reemplazarlo.", "",
           f"Crates de Rust enlazados en el ejecutable ({len(crates)}):", ""]
    for p in crates:
        line = f'  {p["name"]} {p["version"]} — {p.get("license") or "ver texto"}  {p.get("repository") or ""}'
        out.append(line.rstrip())
    out += ["", "", "TEXTOS DE LICENCIA", "=" * 76]
    if bare:
        used = []
        out += ["", "-" * 76,
                "Crates que no traen archivo de licencia propio: se aplica el texto",
                "estándar indicado (al final), con estos titulares del copyright:", "-" * 76, ""]
        for p, chosen in bare:
            who = ", ".join(p.get("authors") or []) or f'los autores de {p["name"]}'
            out.append(f'  {p["name"]} {p["version"]} — {chosen} — Copyright (c) {who}')
            used += [c for c in chosen.split(" + ") if c not in used]
        for lid in sorted(used):
            t = open(os.path.join(standard_dir, lid + ".txt"), encoding="utf-8").read().strip()
            out += ["", "-" * 76, f"Texto estándar {lid}", "-" * 76, "", t]
    for h in order:
        t, who = texts[h]
        out += ["", "-" * 76, "Usado por:"] + [f"  {w}" for w in who] + ["-" * 76, "", t]
    content = "\n".join(out) + "\n"
    if check:
        try:
            current = open(path, encoding="utf-8").read()
        except OSError:
            current = ""
        if current != content:
            print(f"{path} no está al día: ejecuta scripts/third_party.py", file=sys.stderr)
            sys.exit(1)
        print(f"{path}: al día ({len(crates)} crates)")
        return
    open(path, "w", encoding="utf-8").write(content)
    print(f"{path}: {len(crates)} crates, {len(order)} textos de licencia distintos")


main()
