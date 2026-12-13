# RustAMP+

Reproductor de música estilo clásico escrito en Rust, con herramientas de
gestión de biblioteca integradas. Es un fork de
[RustAMP](https://github.com/oofz/RustAMP) de **oofz** (ver [NOTICE](NOTICE)),
fusionado con el port a Rust de MusicManager.

## Instalar

Descarga el paquete de tu sistema desde **Releases** (repositorio privado):

| Sistema | Archivo | Cómo |
|---|---|---|
| Linux | `RustAMP-Plus-<ver>-linux-x86_64.AppImage` | `chmod +x` y doble clic. Un solo archivo, no instala nada. |
| Linux | `RustAMP-Plus-<ver>-linux-x64.tar.gz` | Descomprimir y `./install.sh` (lo pone en `~/.local`, con icono en el menú). `./install.sh --uninstall` lo quita. |
| Windows | `RustAMP-Plus-<ver>-windows-x64-setup.exe` | Instalador con acceso en el menú Inicio y desinstalador. |
| Windows | `RustAMP-Plus-<ver>-windows-x64-portable.zip` | Descomprimir y abrir `rustamp.exe`. |
| macOS | `RustAMP-Plus-<ver>-macos-universal.dmg` | Arrastrar RustAMP+ a Aplicaciones. Sin firma de Apple: la primera vez, clic derecho → Abrir (o `xattr -dr com.apple.quarantine /Applications/RustAMP+.app`). |

**Un solo ejecutable.** El reproductor y las herramientas de biblioteca son el
mismo programa: `rustamp` abre el reproductor y `rustamp tools …` usa las
herramientas desde la terminal (`rustamp tools --help`).

**Icono en Linux.** Un ejecutable de Linux no lleva icono dentro (en Windows y
macOS sí); el escritorio lo toma de un archivo `.desktop`. RustAMP+ lo crea la
primera vez que se abre (`~/.local/share/applications/rustamp.desktop` + iconos),
así el dock deja de mostrar una rueda dentada. Para rehacerlo o quitarlo:
`rustamp --install-desktop` / `rustamp --uninstall-desktop`.

## Qué trae RustAMP+

- **Reproductor** (`rustamp`): ventana principal, playlist, ecualizador de 10
  bandas con 18 presets y presets propios, 3 temas, plugins DSP nativos.
- **Añadidos**: velocidad 0.10–4.00× (paso 0.01×) con tono constante opcional,
  transponer ±12 semitonos, reproducción hacia atrás continua, normalización
  de volumen por pista o por álbum (con ReplayGain), sincronización por BPM,
  crossfade solapado de 0 a 30 s (también al saltar de pista), reproducción
  sin cortes (gapless) cuando no hay mezcla, ordenar playlists, playlists
  inteligentes (rápidas desde Ordenar o con reglas propias en Tools, que se
  actualizan solas), hojas CUE, scrobbling a ListenBrainz/Last.fm (apagado
  por defecto, Settings → Scrobble), teclas multimedia, y todo se recuerda al
  cerrar. Formatos: MP3, FLAC, WAV, OGG, Opus, AAC/M4A, WavPack, APE, AIFF
  (WMA si hay ffmpeg instalado).
- **Modo DJ** (icono del disco junto a Mix, o Settings → DJ): las mezclas
  caen con los beats alineados. Analiza la rejilla de pulsos y los tiempos
  fuertes, iguala el tempo de la siguiente pista, la hace entrar en un tiempo
  fuerte y mezcla 4, 8, 16 o 32 compases con intercambio de graves opcional.
  La ventana DJ (se abre al activarlo) muestra la forma de onda con los
  compases de esta pista y de la siguiente: clic o arrastre para elegir dónde
  entra la siguiente y dónde empieza la mezcla. Si la rejilla no es fiable
  hace una mezcla normal y lo dice.
- **Letras** (botón junto a ⓘ, Alt+L): sincronizadas si hay `.lrc` o
  etiqueta SYLT; también texto simple (USLT). Búsqueda en LRCLIB solo si
  activas *Online*. Clic en una línea para ir a ese momento, barra de desfase
  y *Save .lrc* (pide confirmación, nunca sobrescribe). En Settings → Lyrics:
  guardar el .lrc solo al encontrarlo, y que *Analyze* busque las letras de
  toda la playlist.
- **Track Info** (botón ⓘ): carátula, todas las etiquetas y el análisis
  completo de la pista (BPM, tonalidad/Camelot, LUFS, LRA, picos, RMS, DR,
  ReplayGain, silencios, recortes, estado del archivo). Las pistas se analizan
  solas al reproducirlas; BPM y tonalidad salen también en la playlist.
- **Herramientas de biblioteca** (ventana *Tools* y `rustamp tools`):
  renombrar, organizar, consolidar, completar metadatos (MusicBrainz),
  duplicados (hash exacto + Chromaprint/AcoustID), editor de etiquetas (uno o
  varios archivos, con avisos), convertir a FLAC, WAV, MP3, OGG u Opus
  (copias en `convertido/`, originales intactos), descargar (pegar un enlace
  de Spotify/YouTube en "+ URL") y comprobar dependencias. Siempre con vista
  previa (nada se toca), confirmación, avance paso a paso, historial y
  **Deshacer**; en la terminal simula por defecto (`--apply` para aplicar).

### Atajos de RustAMP+

| Tecla | Acción |
|-------|--------|
| Alt+W / Alt+E / Alt+G | Ventana principal / Playlist / Ecualizador |
| Alt+S / Alt+T | Settings / Tools |
| Alt+2 | Track Info |
| Alt+L | Letras |
| Alt+3 | Normalización de volumen (opciones en Settings → Normalize) |
| Alt+4 | Sincronización por BPM: tempo objetivo 40–240 (Settings → BPM Sync) |
| Alt+5 (o Alt+R) | Reproducción hacia atrás |
| Alt+6 | Mezcla / crossfade (Settings → Mix) |
| Alt+A | Analizar la pista actual |
| + / - | Subir / bajar la velocidad |

### Dependencias externas

Ninguna para reproducir, analizar ni convertir: todo va dentro del programa
(`symphonia`, `ebur128`, `rusty-chromaprint`, `rustfft`; LAME, Vorbis y Opus
para convertir). Solo las descargas usan `spotdl` (opcional; `rustamp tools
deps` indica si está) y WMA usa `ffmpeg` si ya está instalado.

### Licencia

RustAMP+ es **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`), como
RustAMP, del que es fork (ver `NOTICE`). Usa bibliotecas con licencias
permisivas, symphonia (MPL-2.0, sin modificar) y LAME para MP3 (LGPL: su
código se publica con cada versión y se puede compilar sin él con
`--no-default-features`). Detalle en [docs/LICENCIAS.md](docs/LICENCIAS.md);
textos en `LICENSES/` y `THIRD-PARTY-LICENSES.txt`; dentro del programa en
Settings → Appearance → *About & licenses* (o `rustamp --licenses`). El CI
revisa las licencias con cargo-deny.

### Last.fm (para quien compila)

Last.fm necesita una API key de la aplicación. Se registra una vez en
https://www.last.fm/api/account/create y se guarda en los secretos del
repositorio (los pide sin mostrarlos):

```bash
gh secret set LASTFM_API_KEY
gh secret set LASTFM_API_SECRET
```

El workflow *Release* los mete al compilar. Sin ellos, Last.fm aparece "not
available in this build" y ListenBrainz funciona igual. Para una compilación
local, exportar esas dos variables antes de `cargo build`.

### Estructura

- `crates/` — workspace de cargo (`rustamp-app`, `rustamp-ui`, `rustamp-tools`, …)
- `packaging/` — `.desktop`, `install.sh` y AppRun (Linux), instalador Inno Setup (Windows), Info.plist (macOS)
- `docs/` — `PENDIENTES.md`, `RESUELTOS.md`, notas de cada versión en `release-notes/`
- `scripts/empaquetar.sh` — build release y copia el binario a `dist/`
- `scripts/third_party.py` — genera `THIRD-PARTY-LICENSES.txt`
- `scripts/dev.py` — cliente del dev API (TCP 127.0.0.1:17362) para pruebas

### Publicar una versión

Subir la versión en `Cargo.toml`, escribir `docs/release-notes/vX.Y.Z.md`, y:

```bash
git tag vX.Y.Z && git push origin vX.Y.Z
```

El workflow *Release* arma los paquetes de los 3 sistemas y publica el release.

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
> `StartupWMClass=rustamp` (RustAMP+ does this itself, see "Icono en Linux"), e.g. `~/.local/share/applications/rustamp.desktop`:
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
