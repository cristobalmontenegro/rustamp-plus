#!/usr/bin/env bash
# Instala RustAMP+ para el usuario actual (sin root):
#   ~/.local/bin/rustamp
#   ~/.local/share/applications/rustamp.desktop  (menú de aplicaciones)
#   ~/.local/share/icons/hicolor/*/apps/rustamp.png
# Para desinstalar:  ./install.sh --uninstall
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"

if [[ "${1:-}" == "--uninstall" ]]; then
    rm -f "$BIN/rustamp" "$DATA/applications/rustamp.desktop"
    rm -f "$DATA"/icons/hicolor/*/apps/rustamp.png
    command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications" || true
    echo "RustAMP+ desinstalado (tu configuración en ~/.config/RustAMP se conserva)."
    exit 0
fi

mkdir -p "$BIN" "$DATA/applications"
install -m 755 "$HERE/rustamp" "$BIN/rustamp"
for dir in "$HERE"/icons/hicolor/*/; do
    size="$(basename "$dir")"
    mkdir -p "$DATA/icons/hicolor/$size/apps"
    install -m 644 "$dir/apps/rustamp.png" "$DATA/icons/hicolor/$size/apps/rustamp.png"
done
sed "s|^Exec=rustamp|Exec=$BIN/rustamp|" "$HERE/rustamp.desktop" > "$DATA/applications/rustamp.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$DATA/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f -t "$DATA/icons/hicolor" >/dev/null 2>&1 || true
# Icono también para el archivo en el gestor de archivos (Nautilus, Nemo…).
command -v gio >/dev/null && gio set -t string "$BIN/rustamp" metadata::custom-icon \
    "file://$DATA/icons/hicolor/256x256/apps/rustamp.png" 2>/dev/null || true

echo "RustAMP+ instalado en $BIN/rustamp"
echo "Búscalo en el menú de aplicaciones como \"RustAMP+\"."
missing="$(ldd "$BIN/rustamp" 2>/dev/null | awk '/not found/{print $1}' | tr '\n' ' ')"
if [[ -n "$missing" ]]; then
    echo "Aviso: faltan bibliotecas del sistema: $missing"
    echo "  Debian/Ubuntu: sudo apt install libxdo3 libasound2 libgtk-3-0"
    echo "  Fedora:        sudo dnf install libxdo alsa-lib gtk3"
fi
