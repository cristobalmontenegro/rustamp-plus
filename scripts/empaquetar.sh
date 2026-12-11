#!/usr/bin/env bash
# Empaqueta RustAMP+ en dist/ para pruebas manuales.
#
#   scripts/empaquetar.sh            → build release + copia a dist/
#   scripts/empaquetar.sh --debug    → build debug rápido
#
set -euo pipefail

# El workspace de cargo es la raíz del repo (carpeta padre de scripts/).
RAIZ="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WS="$RAIZ"
DIST="$RAIZ/dist"
PERFIL=release

if [[ "${1:-}" == "--debug" ]]; then
    PERFIL=debug
fi

echo "==> Compilando RustAMP+ ($PERFIL)"
cd "$WS"
if [[ "$PERFIL" == "release" ]]; then
    cargo build --release -p rustamp-app -p rustamp-tools
    SRC="$WS/target/release"
else
    cargo build -p rustamp-app -p rustamp-tools
    SRC="$WS/target/debug"
fi

echo "==> Copiando binarios a dist/"
mkdir -p "$DIST"
cp -f "$SRC/rustamp" "$DIST/rustamp"
cp -f "$SRC/rustamp-tools" "$DIST/rustamp-tools"
chmod +x "$DIST/rustamp" "$DIST/rustamp-tools"

echo "==> Comprobando"
"$DIST/rustamp-tools" --version
ls -lh "$DIST"

cat <<EOF

Listo. Binarios en: $DIST

Prueba rápida:
  $DIST/rustamp            # reproductor con las ventanas de herramientas
  $DIST/rustamp-tools --help

Barra principal (ventana Main):
  − / +        Bajar/subir la velocidad (paso 0.05×)
  [Pitch]      Tono constante al cambiar la velocidad
  ▶|           Reproducción hacia atrás (junto al Play)
  ↻ (library)  Rescan: quita lo que no existe y añade lo nuevo

Atajos:
  Alt+W   Mostrar/ocultar ventana principal
  Alt+E   Playlist   Alt+G   Equalizer   Alt+S   Settings   Alt+T   Tools
  Alt+2   Ventana de análisis forense (BPM/LUFS)
  Alt+3   Normalización de volumen (on/off) — opciones en Settings → Normalize
  Alt+4   Sincronización por BPM (on/off) — opciones en Settings → BPM Sync
  Alt+5   Reproducción hacia atrás (on/off)   Alt+R   (alt)
  Alt+6   Mezcla / crossfade (on/off) — opciones en Settings → Mix
  Alt+A   Analizar la pista actual
  + / -   Subir/bajar la velocidad

Dependencias externas (solo para las herramientas de análisis):
  ffmpeg, bpm, fpcalc   →  $DIST/rustamp-tools deps
EOF
