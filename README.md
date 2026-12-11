# RustAMP+

Reproductor de música estilo clásico escrito en Rust, con herramientas de
gestión de biblioteca integradas. Es un fork de
[RustAMP](https://github.com/oofz/RustAMP) de **oofz** (ver [NOTICE](NOTICE)),
fusionado con el port a Rust de MusicManager.

## Qué trae RustAMP+

- **Reproductor** (`rustamp`): ventana principal, playlist, ecualizador de 10
  bandas, skins WSZ, plugins DSP nativos.
- **Añadidos**: velocidad variable (paso 0.05×) con tono constante opcional,
  reproducción hacia atrás, normalización de volumen, sincronización por BPM,
  mezcla/crossfade, ventana de análisis (BPM/LUFS) y rescan de biblioteca.
- **Herramientas de biblioteca** (crate `rustamp-tools`, ventana *Tools* y CLI
  `rustamp-tools`): renombrar, organizar, consolidar, completar metadatos,
  buscar duplicados (hash exacto + Chromaprint/AcoustID), descargar y comprobar
  dependencias.

### Atajos de RustAMP+

| Tecla | Acción |
|-------|--------|
| Alt+W / Alt+E / Alt+G | Ventana principal / Playlist / Ecualizador |
| Alt+S / Alt+T | Settings / Tools |
| Alt+2 | Análisis forense (BPM/LUFS) |
| Alt+3 | Normalización de volumen (opciones en Settings → Normalize) |
| Alt+4 | Sincronización por BPM (Settings → BPM Sync) |
| Alt+5 (o Alt+R) | Reproducción hacia atrás |
| Alt+6 | Mezcla / crossfade (Settings → Mix) |
| Alt+A | Analizar la pista actual |
| + / - | Subir / bajar la velocidad |

### Dependencias externas

Ninguna para reproducir ni analizar: BPM, volumen integrado (EBU R128) y
huellas Chromaprint (duplicados, compatibles con AcoustID) se calculan en Rust
(`symphonia`, `ebur128`, `rusty-chromaprint`, todos MIT). Solo las descargas de
Spotify usan `spotdl` (opcional; `rustamp-tools deps` indica si está).

### Estructura

- `crates/` — workspace de cargo (`rustamp-app`, `rustamp-ui`, `rustamp-tools`, …)
- `docs/` — `PENDIENTES.md` y `RESUELTOS.md`
- `scripts/empaquetar.sh` — build release y copia los binarios a `dist/`
- `scripts/dev.py` — cliente del dev API (TCP 127.0.0.1:17362) para pruebas

---

## Documentación original de RustAMP

## Features

- **Main Window** — transport controls, volume/balance, seek bar, built-in spectrum analyzer
- **Playlist Editor** — M3U/PLS, sort, selection, drag-reorder
- **Equalizer** — 10-band graphic EQ with presets and crossfade
- **Classic Skins** — WSZ (ZIP + BMP) skin support
- **Plugins** — Rust-native DSP plugin ABI (`cdylib`)

## Build

```bash
cargo build --release
cargo test
cargo run -p rustamp-app
```

Linux dependencies (Ubuntu/Debian): `libasound2-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `libwayland-dev`, `libdrm-dev`, `libxdo-dev`.

> **Wayland note:** winit 0.30 cannot hide windows or receive file drag & drop on
> Wayland. On a Wayland session RustAMP runs through XWayland (forced via
> `with_x11()`) so window hide/show, window positions, and drag & drop onto the
> playlist all work. Set `RUSTAMP_FORCE_WAYLAND=1` to keep the native Wayland
> backend instead.
>
> **Dock / Alt+Tab grouping:** all RustAMP windows share the same `WM_CLASS` /
> Wayland `app_id` (`rustamp`), so GNOME and KDE group them as a single app. If
> your desktop still shows one entry per window, install a launcher with
> `StartupWMClass=rustamp`, e.g. `~/.local/share/applications/rustamp.desktop`:
>
> ```ini
> [Desktop Entry]
> Type=Application
> Name=RustAMP
> Exec=/path/to/rustamp
> Icon=rustamp
> StartupWMClass=rustamp
> Categories=Audio;AudioVideo;Player;
> ```
>
> Then run `update-desktop-database ~/.local/share/applications` (or log out
> and back in) so the desktop matches the window class to the launcher.

## Releases

Push a version tag to build `rustamp.exe` (windows-x64) and `rustamp` (linux-x64) and attach them to a GitHub Release:

```bash
git tag v0.1.0
git push origin v0.1.0
```

You can also run the **Release** workflow manually from the Actions tab (uploads a build artifact without publishing a release).

## Keyboard shortcuts

| Key | Action |
|-----|--------|
| Z | Previous track |
| X | Play |
| C | Pause |
| V | Stop |
| B | Next track |
| Alt+W | Toggle main window |
| Alt+E | Toggle playlist |
| Alt+G | Toggle equalizer |
| Ctrl+W | Windowshade |
| Ctrl+D | Doublesize |

## Workspace layout

See [`AST_SKELETON.json`](AST_SKELETON.json) for the architecture graph.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.
