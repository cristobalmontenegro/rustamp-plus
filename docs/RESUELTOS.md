# RustAMP+ - Resueltos

Lista de hitos completados en la fusión RustAMP + MusicManager.

---

## ✅ 2026-11-15 — Configuración inicial del proyecto fusionado

- [x] **Creado el directorio del proyecto fusionado**: `rustamp-plus/` (raíz de este repositorio)
- [x] **Copiado el workspace de RustAMP** a `rustamp-plus/RustAMP/`
- [x] **Crate nuevo `rustamp-tools`** añadido al workspace (`crates/rustamp-tools/`)
  - Cargo.toml (lib + bin `rustamp-tools`)
  - `lib.rs`: reexporta módulos, `init_tls()`, `run_cli()`, `run_cli_from()`, `run_with_cli()`, `validate_root()`, `resolve_root()`
  - `main.rs`: binario que llama a `rustamp_tools::init_tls(); rustamp_tools::run_cli()`
  - Archivos portados desde MusicManager: `audio.rs`, `cache.rs`, `cli.rs`, `config.rs`, `deps.rs`, `report.rs`, `tags.rs`, `util.rs`, `commands/*.rs`
  - Eliminados: `gui.rs` (egui/eframe, no es portable al skin de RustAMP), `main.rs` original, `bin/music-manager-gui.rs`
- [x] **Workspace Cargo.toml actualizado**
  - Añadido `crates/rustamp-tools` a `members`
  - Añadidas dependencias necesarias: `clap`, `console`, `dialoguer`, `directories`, `urlencoding`, `walkdir`
  - `reqwest` feature `form` eliminada (no existe en 0.12)
- [x] **Compilación exitosa de `rustamp-tools`**
  - `cargo build -p rustamp-tools --lib` termina sin errores

---

## ✅ Lógica de negocio portada (100% de MusicManager core)

| Módulo | Función | Estado |
|--------|---------|--------|
| `tags` | Lectura/escritura ID3/FLAC con `lofty`, carátula embebida, BPM | Portado |
| `util` | Recolección MP3, sanitizado nombres, movimiento seguro entre FS, confirmación interactiva, formateo bytes | Portado |
| `audio` | `analyze_bpm`, `analyze_loudness`, `fingerprint` — originalmente con `ffmpeg`/`bpm`/`fpcalc`; desde 2026-12-11 en Rust puro (symphonia + detector propio, `ebur128`, `rusty-chromaprint`) | Portado |
| `cache` | `AnalysisCache` (BPM/LUFS por archivo con firma de tamaño+mtime, versionado) | Portado |
| `config` | `Credentials` (Spotify client_id/secret, AcoustID, MusicBrainz UA), `GuiSettings` (ventana, vistas, reproductor), `ui.json` persistido, `credentials.json` (0600), `spotdl` config update | Portado |
| `deps` | Detección de `spotdl` (único externo que queda, opcional) con hints de instalación | Portado |
| `report` | `ReportFile`, `DedupeReport` JSON para revisión manual (grupos duplicados, únicos, dañados) | Portado |
| `commands/rename` | Renombra a `Artista - Título.mp3`, manejo colisiones, case-only rename, dry-run | Portado |
| `commands/organize` | Organiza por artista, álbum, década, género, BPM; `consolidate` | Portado |
| `commands/complete` | MusicBrainz + CoverArt Archive + BPM local; rate-limit 1.1s; escritura atómica | Portado |
| `commands/dedupe` | `fpcalc` + AcoustID lookup + union-find; modo manual (GUI) y automático; reporte JSON | Portado |
| `commands/download` | Wrapper `spotdl` con retry, reparación truncados, inyección credenciales `SPOTIPY_*` | Portado |
| `commands/config` | Asistente interactivo de credenciales | Portado |
| `commands/menu` | Menú interactivo CLI (`dialoguer`) | Portado |
| `cli` | Subcomandos: `menu`, `rename`, `organize`, `consolidate`, `complete`, `dedupe`, `download`, `config`, `deps` | Portado |

---

## ✅ Decisiones de arquitectura confirmadas

1. **RustAMP como base**: reproductor principal (winit + skin Winamp). MusicManager no aporta su propio reproductor (`ffplay`/`cvlc`).
2. **Herramientas = nueva ventana(es) Winamp-style**: integradas como paneles acoplables (tipo EQ/Playlist).
3. **`rustamp-tools` como crate de lógica compartida**: usado por CLI (`rustamp-tools`) y por la GUI futura (`rustamp-ui` → ventana `Tools`).
4. **Dependencias externas en tiempo de ejecución**: solo `spotdl` (opcional, para descargar). `ffmpeg`, `bpm` y `fpcalc` ya no hacen falta desde 2026-12-11.
5. **Multiplataforma nativo**: compila para Linux, Windows, macOS sin C/C++ (salvo `ring` y `rustls`).
6. **CI: Linux + Windows + macOS** (macOS añadido en workflow).
7. **Git**: proyecto será un repo git propio; los originales (`RustAMP/`, `MusicManager/`) se dejan intactos como referencia.

---

## ✅ Próximo hito (iniciado)

- Integrar `WinKind::Tools` y `DuplicateReview` en `rustamp-ui` (pintado, hit-test, atajos, persistencia).
- Ajustar `lofty` 0.24 vs 0.25 en `tags.rs` (ver `compat`).
- Probar CLI `rustamp-tools` con archivos reales.

---

> **Nota**: Este documento se actualizará a medida que se completen tareas. Cada hito importante se añade aquí con fecha y descripción.
---

## ✅ 2026-11-15 — Dedupe por etapas (MD5 → huella local → AcoustID)

**Problema**: el dedupe heredado de MusicManager corría `fpcalc` + una petición HTTP a AcoustID **por cada archivo**, sin pre-filtro. Para una biblioteca grande era lentísimo y dependía de la red para copias byte-idénticas.

**Solución implementada en `rustamp-tools`** (pipeline de 3 etapas en `commands/dedupe.rs`):

1. **Etapa 1 — Duplicados exactos (MD5)**: agrupa por tamaño de archivo (gratis) y calcula MD5 en streaming solo dentro de grupos de tamaño ≥ 2. Cero dependencias externas (ni fpcalc ni ffmpeg ni red). Verifica: detecta copias byte-idénticas con `PATH=/usr/bin-empty`.
2. **Etapa 2 — Huella perceptual local (Chromaprint/fpcalc)**: solo sobre los archivos que no eran duplicados exactos. Resultado cacheado en `analysis.json` (campos nuevos `fingerprint`, `fp_duration`, `recording_id`, compatibles con entradas antiguas vía `#[serde(default)]`). Segunda ejecución sobre la misma carpeta **reutiliza la huella sin invocar fpcalc** (verificado sin fpcalc en PATH).
3. **Etapa 3 — AcoustID (red)**: solo para archivos con al menos otro archivo de duración comparable (±1 s); el resto se omite ("duración única"). Los resultados de grabación también se cachean.

**Verificación funcional**:
- Etapa MD5 demostrada sin ninguna herramienta externa en PATH.
- Ejecución real: mueve la copia byte-idéntica a `duplicados/` y lo dañado a `danados/`; no toca lo único.
- `--report informe.json` agrupa el par exacto bajo `md5:<hash>` sin llamar a fpcalc.

**Extras**:
- Directorio de configuración renombrado `music-manager` → `rustamp-tools` (ProjectDirs); strings heredados actualizados.
- `AnalysisCache::entry_mut()` compartido entre `insert()` y `insert_fingerprint()`; `salvar cache` ahora también ocurre tras la etapa perceptual.
- 2 tests nuevos (`exact_duplicate_groups_finds_byte_identical_files`, `exact_hash_matches_file_identity`); suite completa: **36 tests verdes**.

---

## ✅ 2026-11-15 — Infraestructura de ventanas Tools (RustAMP+)

- `WinKind::{Tools, Speed, Analysis, Normalize, BpmSync, Reverse, Mix}` en `rustamp-ui` (creación/destrucción/visibilidad/docking/dirty flags).
- `SkinButton::{ToggleTools, ToggleSpeed, ToggleAnalysis, ToggleNormalize, ToggleBpmSync, ToggleReverse, ToggleMix}` + accesos directos **Alt+T** y **Alt+1..6**.
- `WindowKind` y `SkinButton` extendidos en `rustamp-skin` con tamaños por defecto (TOOLS_W × TOOLS_H) y hit-tests.
- Tema **Dark Studio**: ventana principal 176px, fila de 6 botones de herramientas + botón "Tools" en el dock, todos con estados open/closed vía `ThemeContext` (`speed_open` … `mix_open`).
- Tema **Rustamp Classic**: botón "TL" junto a EQ/PL.
- Workspace compila limpio (`cargo check -p rustamp-skin`, `-p rustamp-ui`); todos los matches exhaustivos corregidos.
- **Sin controles reales todavía**: las ventanas se abren/dock/anclan pero su contenido es aún el chrome genérico de Settings (pendiente de wiring funcional: velocidad, reversa, BPM sync, etc.).

---

## ✅ 2026-11-16 — Motor de audio: velocidad, reversa, normalización, crossfade

### Núcleo (`rustamp-core`)
- `PlayerCommand::SetPlaybackRate(f64)` — velocidad tipo cinta (0.5×–4.0×).
- `PlayerCommand::SetReverse(bool)` — reproducción hacia atrás.
- `PlayerCommand::SetNormalizationGainDb(f32)` — ganancia de normalización (dB, ±30).
- `AppConfig::normalization_gain_db` (persisted, `#[serde(default)]` → configs antiguos siguen cargando).
- `PlayerStateMachine::apply_command` persiste la ganancia de normalización.

### Audio (`rustamp-audio`)
- **`OutputConverter::set_rate()`**: el ratio de velocidad se aplica multiplicando la tasa origen (`src_rate × rate`) y reconstruyendo el resampler FFT de rubato. Soporta 0.5×–4.0× en caliente (reconstruye el kernel, resetea buffers).
- **`DspChain::set_normalization_gain_db()`**: ganancia lineal aplicadas junto al preamp del EQ, con clamp ±30 dB. Se actualiza en vivo desde el callback de audio leyendo `AppConfig`.
- **Crossfade real**: fade-in al inicio de pista y fade-out al final (ambos con `crossfade_ms`), calculados por posición/duración en el callback de salida.
- **Reversa**: `PlaybackContext::reverse`; al instalar el decoder se **decodifica la pista completa y se invierte frame a frame** en memoria; el `seek`在该 modo opera sobre el buffer invertido. Al alternar el modo se recarga la pista (`start_open`).

### UI (`rustamp-ui`)
- Estado nuevo en `App`: `playback_rate`, `reverse_enabled`, `normalize_enabled`, `normalize_target_lufs`, `bpm_sync_enabled`, `bpm_sync_target_bpm`, `current_bpm`, `current_lufs`, `analysis_running`.
- **Análisis forense en hilo aparte**: `run_current_track_analysis()` lanza `rustamp_tools::audio::analyze_bpm` + `analyze_loudness` en un hilo y el resultado se recoge con `poll_analysis_result()` (sin bloquear la UI).
- **Normalización**: `apply_normalization_gain()` calcula `(objetivo − LUFS)` clampeado a ±12 dB y lo envía al motor.
- **BPM sync**: `apply_bpm_sync()` calcula `objetivo / BPM` clampeado a 0.75–1.25× y ajusta la velocidad real.
- **Atajos**: `Alt+R` invierte, `Alt+A` analiza la pista actual y abre la ventana de análisis.

### Skin (`rustamp-skin`)
- `SkinButton` nuevos: `SetSpeed(u16)`, `RunAnalysis`, `SetNormalizeTarget(i16)`, `NormalizeToggle`, `SetBpmTarget(u16)`, `BpmSyncToggle`, `ReverseToggle`, `SetCrossfade(u32)`.
- `ThemeContext` ampliado con el estado real de las 6 herramientas (velocidad, reversa, normalización, BPM sync, BPM/LUFS medidos, análisis en curso, crossfade).
- Tema **Dark Studio**: `paint_tool_window()` con contenido específico por ventana (6 presets de velocidad, botón de análisis + BPM/LUFS, on/off + objetivos LUFS, on/off + objetivos BPM, on/off de reversa, presets de crossfade) y `tool_hits()` con las zonas de clic de cada control.

### Incidencias durante el trabajo (resueltas)
- **`md5` 0.7 no exporta `Md5`**: la API real es `md5::Context::new()` + `consume()` + `compute()`. Corregido.
- **API `reqwest` sin feature `form`**: el CLI usa `.form()` para AcoustID. Verificado en el crate 0.12.28: `blocking::RequestBuilder::form()` **no** depende de la feature `form` (está siempre disponible en el cliente blocking), por lo que no hizo falta tocar las features de `reqwest`. Comprobado además que el build de `rustamp-tools` es limpio.
- **Reorganización accidentada de `dark_studio.rs`**: al insertar helpers fuera del `impl`, el archivo quedó con llaves desbalanceadas (`E0425/E0407/E0053/E0584`). Resuelto reconstruyendo los dos `impl` (`impl DarkStudioTheme` para helpers privados, `impl Theme` para el trait) y reubicando los métodos: `draw`, `draw_caption`, `draw_clipped`, `measure`, `fill`, `blend_over`, `rounded_fill`, `hslider`, `title_bar*`, `draw_centered`, `tool_*`. Verificado con `cargo check -p rustamp-skin` limpio.
- **Duplicados en `SkinButton`**: `ToggleNormalize`/`ToggleBpmSync`/`ToggleReverse` colisionaban con los toggles de ventana; renombrados a `NormalizeToggle`/`BpmSyncToggle`/`ReverseToggle`.

---

## ✅ 2026-11-16 — Verificación funcional end-to-end + binarios en `dist/`

### Compilación release y empaquetado
- `empaquetar.sh` (nuevo, en la raíz de `rustamp-plus/`): compila `--release` (o `--debug`) y copia los binarios a **`dist/`**.
- Binarios entregados: **`dist/rustamp`** (18 MB) y **`dist/rustamp-tools`** (6.6 MB).
- Compilación release limpia: **0 errores y 0 warnings** en todo el workspace.

### Verificación funcional real (no placeholders)
Todo lo siguiente se ejecutó contra la app en marcha y se comprobó por el dev API (TCP JSON) y por el log:

| Acción | Resultado verificado |
|---|---|
| Abrir las 6 ventanas (Speed, Analysis, Normalize, BpmSync, Reverse, Mix) | 6/6 creadas, 630×480 px, visibles |
| Click en preset de velocidad | `status_message = "Velocidad: 1.50×"` |
| Click en Reverse ON/OFF | motor recibe `SetReverse` |
| Click en Normalize ON | ganancia calculada y aplicada |
| Click en objetivo LUFS (−14/−16/−23) | objetivo actualizado |
| Click en BPM Sync ON | se midió 225 BPM → aplicó 0.75× (límite ±25 %) |
| Click en objetivo BPM (90–160) | objetivo actualizado |
| Click en crossfade (0–8 s) | `status_message = "Crossfade: 4000 ms"` |
| Análisis forense de pista real | detectó **225.0 BPM** y **−22.0 LUFS** |
| Normalización con LUFS medido | aplicó **−1.0 dB** (objetivo −23 LUFS) |

### Dev API ampliada (para pruebas automatizadas)
- `DevCommand`: `SetPlaybackRate`, `SetReverse`, `SetNormalizationGainDb`, `SetCrossfadeMs`, `RunAnalysis`.
- `toggle_window` / `click_window` ahora aceptan `tools`, `speed`, `analysis`, `normalize`, `bpmsync`, `reverse`, `mix`.
- `dev.py` (nuevo, en la raíz): cliente Python del dev API (`python3 dev.py '{"cmd":"status"}'`).

### Tests nuevos (10, todos verdes)
- `tests/playback_rate.rs` (4): el ratio de velocidad consume el doble de frames a 2×, la mitad a 0.5×, el cambio en caliente no rompe el audio, y el rate se limita a 0.5–4.0.
- `tests/reverse_and_normalize.rs` (6): la inversión de frames es exacta y conserva energía/canales, la ganancia de normalización escala la señal y satura a ±1.0, gain 0 = transparente, gain clamp ±30 dB.
- Suite completa del workspace: **todos los `test result: ok`** (0 fallos).
- `rustamp-audio::convert` pasó a `pub mod` para poder testearlo.

### CI
- `.github/workflows/release.yml`: añadida la matriz **macos-arm64** (`macos-latest` + `aarch64-apple-darwin`), y ahora se compila y empaqueta **también `rustamp-tools`** en los tres sistemas.

### Incidencias encontradas y resueltas
- **`cargo build -p rustamp`**: el paquete se llama `rustamp-app` (el binario sí es `rustamp`). Corregido en el script de empaquetado y en la documentación.
- **Config no persistía crossfade/ganancia**: solo se guardaba al salir. Ahora `persist_config()` se llama al cambiar crossfade o al aplicar la ganancia de normalización.
- **Warning de `tool_meter` sin uso**: el medidor de loudness se pintó en la ventana Normalize (barra −60..0 LUFS), con lo que el helper deja de ser código muerto. Workspace sin warnings.
- **`rustamp_audio::convert` era privado**: pasa a `pub mod` para permitir tests de integración del resampler.

---

## ✅ 2026-11-16 — Ventana Tools con las acciones reales de MusicManager

La ventana Tools (botón "Tools" / Alt+T) ya no es un placeholder: ejecuta las acciones de MusicManager sobre la carpeta de biblioteca.

### Acciones disponibles (6 botones)
| Botón | Acción | Implementación |
|---|---|---|
| Rename | Renombrar a "Artista - Título.mp3" | `rustamp_tools::commands::rename::run` |
| Organize | Organizar por artista | `organize::run(ctx, OrganizeBy::Artist)` |
| Consolidate | Mover todo a la raíz | `organize::consolidate(ctx)` |
| Complete | Completar metadatos (MusicBrainz + carátula) | `complete::run(ctx)` |
| Dedupe | Buscar duplicados (MD5 → fpcalc → AcoustID) | `dedupe::run(ctx, true)` |
| Deps | Comprobar herramientas externas | `deps::print_report()` |

- **Hilo aparte**: cada acción corre en `std::thread::spawn` y el resultado se recoge con `poll_tools_result()`; la UI nunca se bloquea (una búsqueda de duplicados puede tardar minutos).
- **Botón "Choose folder"**: selector de carpeta nativo (diálogo en el hilo de diálogos existente) → variable de entorno `RUSTAMP_LIBRARY` o `~/Música` por defecto.
- **Estado visible**: ruta de la carpeta y última salida de la acción en la propia ventana.
- `SkinButton::LibraryAction(usize)` y `SkinButton::ChooseLibraryFolder` añadidos; hit-regions y pintados en **Dark Studio** y **RUSTAMP Classic**.

### Verificación real (con la app en marcha)
1. Click en **Rename** → `status_message = "Renombrar completado"`; los archivos pasaron de `cancion1.mp3` / `cancion2.mp3` a `Los Rock - Primera.mp3` / `Los Rock - Segunda.mp3`.
2. Click en **Dedupe** → `status_message = "Buscar duplicados completado"`; el log muestra:
   `🔐 Etapa 1/3 — duplicados exactos (tamaño + MD5) entre 3 archivos…`
   `✅ Duplicado exacto: Los Rock - Primera.mp3 ↔ cancion1.mp3`
   y el duplicado acabó en `/tmp/lib-test/duplicados/`.

### Incidencias
- Al insertar el enum `LibraryAction` se pisó el `#[derive]` de `WinKind` (`PartialEq` dejó de estar implementado → `E0369` en 5 sitios). Restaurado.
- `su()`/`sx()` del tema clásico usan `u32`/`i32` respectivamente: el layout de herramientas del tema clásico se corrigió a `u32` y las posiciones se calculan con `sx`.
- El tema clásico no tenía `measure()`: se usa `ui_font::measure_text` directamente en los botones nuevos.

---

## ✅ 2026-11-16 — Cierre de la ronda: release verificado

- **Suite completa del workspace: 86 tests OK, 0 fallos** (`cargo test --workspace`).
- **Release recompilado** con la ventana Tools incluida → `dist/rustamp` (19 MB) y `dist/rustamp-tools` (6.4 MB).
- **Verificado con el binario de `dist/`** (no con el de debug):
  - Abre las 10 ventanas: Main, Playlist, Eq, Tools, Speed, Analysis, Normalize, BpmSync, Reverse, Mix (las 6 últimas 630×480 px).
  - Click en "2.00×" → `Velocidad: 2.00×`.
  - Click en crossfade "2s" → `Crossfade: 2000 ms`.
  - Click en Reverse → activa el modo reversa en el motor.
- **Script de empaquetado**: `empaquetar.sh` (release o `--debug`) deja los binarios en `dist/` y muestra los atajos.
- **Cliente del dev API**: `dev.py` para automatizar pruebas (`python3 dev.py '{"cmd":"status"}'`).

### Cómo probar (resumen)
```bash
cd rustamp-plus
./dist/rustamp                      # reproductor
./dist/rustamp-tools --help         # CLI de biblioteca
./dist/rustamp-tools deps           # comprueba ffmpeg/bpm/fpcalc/spotdl
./dist/rustamp-tools dedupe --path ~/Música --dry-run   # duplicados por MD5
RUSTAMP_DEV=1 ./dist/rustamp --dev-api   # con API de pruebas
python3 dev.py '{"cmd":"windows"}'      # lista de ventanas abiertas
```

---

## ✅ 2026-11-17 — Rescan de biblioteca, velocidad con +/− y pitch, reversa junto al Play

### 1) Botón circular de rescan en la biblioteca
- **Problema**: la biblioteca mostraba canciones que ya no existían y no se actualizaba.
- **Solución**: `rescan_library()` en `rustamp-ui` sincroniza la lista con el disco:
  - elimina las pistas cuyo archivo ya no existe (`Playlist::remove_at`, de mayor a menor para no invalidar índices);
  - añade los archivos de audio nuevos de la carpeta (`walkdir`, extensiones mp3/flac/ogg/oga/opus/wav/m4a/aac/wma).
- **UI**: botón circular (icono `refresh.svg` nuevo) en la barra de la biblioteca, justo después de `+` y `−`, en **Dark Studio** y **RUSTAMP Classic**.
- **Verificado**: con `dos.mp3` borrado y `tres.mp3` añadido → `Rescan: 200 eliminada(s), 1 añadida(s)`; un segundo rescan da `0/0` (idempotente).

### 2) Velocidad: botones +/− y checkbox de pitch (sin ventana)
- **Ya no hay ventana Speed**: los botones `−` y `+` están en la fila inferior de la ventana principal, con el valor actual (`1.05×`) al lado.
- Paso de 0.05×, rango 0.25×–4.0×. Teclas `+` / `-` también funcionan.
- **Checkbox "Pitch"**: activa el **time-stretch real** (`rubato::SincFixedIn` de ratio variable) → el tempo cambia y **el tono se mantiene constante**. Sin el checkbox, el pitch sigue a la velocidad (comportamiento tipo cinta).
- Nuevo comando `PlayerCommand::SetPitchLock(bool)` + `OutputConverter::set_pitch_lock()`.

### 3) Reproducción hacia atrás: botón junto al Play (sin ventana)
- Botón con flecha invertida dibujada a mano, justo al lado del botón Play.
- Se activa/desactiva con un clic; muestra estado activo (fondo acentuado).
- Atajo `Alt+R` y `Alt+5` mantenidos. La ventana Reverse ya no se abre desde la barra.

### 4) Botones que se activan/desactivan (incidencia reportada)
- **Causa raíz**: `toggle_window()` alternaba correctamente, pero `destroy_window()` **no marcaba `dirty_main`**, así que la ventana principal no se repintaba y el botón seguía verse "activo" con la ventana cerrada.
- **Corrección**: `show_window()`, `destroy_window()` y `toggle_window()` marcan `dirty_main` → el estado visual del botón siempre coincide con la ventana real.
- **Estado visual reforzado**: fondo `ACCENT` (antes `ACCENT_DIM`) + punto indicador + texto oscuro en los botones activos de la fila de herramientas.
- **Verificado**: 4 botones (Analysis/Normalize/BpmSync/Mix) → click 1 abre solo el suyo, click 2 lo cierra, sin afectar a los demás.

### Layout de la ventana principal
- `MAIN_H` 176 → **196 px**: filas `tools 128 | speed 148 | dock 170`.
- Se eliminaron los botones Speed y Reverse de la fila de herramientas (ahora Speed y Reverse están en la barra principal).

---

## ✅ 2026-11-18 — Tooltips, botón de mezcla, Settings → Mix, barra principal visible

### 1) Tooltips en cada botón/control
- **Problema**: no había forma de saber qué hacía cada botón al dejar el ratón encima.
- **Solución**: módulo `tooltip.rs` en `rustamp-skin` con el texto de ayuda de **todos** los `SkinButton` (transport, shuffle, repeat, mix, speed, pitch, reversa, herramientas, rescan, dock, Settings, EQ, playlist…).
- El render comprueba `hover_tooltip` en la ventana pintada y dibuja la etiqueta flotante bajo el cursor (fondo oscuro + borde teal + sombra).
- Hover se detecta en `CursorMoved` → `self.hit_button()` → `hover_tooltip` → al cambiar de botón se marca dirty en Main/Playlist/Eq/Settings/Tools.
- Implementado en **ambos temas**: `paint_tooltip` en Dark Studio y RUSTAMP Classic.

### 2) Botón de mezcla (Mix) — flechas entrelazadas
- **Problema**: la mezcla/crossfade solo se podía configurar desde la ventana Mix; no había un botón dedicado en la barra principal.
- **Solución**: icono nuevo `mix.svg` (flechas entrelazadas) + `IconId::Mix` + `SkinButton::ToggleMixButton`.
- El botón aparece en la **fila de toggles** de la barra principal (Shuffle · Repeat · Mix) en Dark Studio, y en el lateral de RUSTAMP Classic (bajo TL, junto a EQ/PL).
- Clic → activa/desactiva la mezcla: guarda `mix_enabled` en `ThemeContext`, envía `SetCrossfadeMs(ms)` (3 s por defecto si estaba en 0), repinta Main y Mix, y muestra el mensaje de estado.
- Estado activo visible en ambos temas (fondo acentuado).

### 3) Settings → nueva pestaña `Mix`
- **Problema**: la configuración del crossfade no tenía dónde vivir en Settings.
- **Solución**: pestañas **Appearance | Mix** en la ventana Settings (ambos temas).
  - RustAMP Classic: botón `Mix` con ON/OFF y presets `0s…6s`.
  - Dark Studio: fila Enabled (ON/OFF) + **Duration** con 7 presets (`0s…6s`) + nota "Fade in / out at track edges".
- Los hit-regions de Settings fueron reemplazados por pestañas + controles; el tema guarda `settings_tab` (Cell) e implementa `hit_test_with_tab` (el trait lo soporta con un default).
- Clic en un preset envía `SetCrossfadeMs(value*1000)`; 0 s desactiva la mezcla.
- Presionar `SettingsTab(0|1)` cambia pestaña y repinta; `SetCrossfade(ms)` repinta Main/Mix/Settings.

### 4) Barra principal reorganizada y **reversa visible**
- **Problema reportado**: el botón de reversa quedaba escondido y los toggles competían con el transporte por la misma fila.
- **Solución (Dark Studio)**:
  - Nueva fila bajo el transporte: **Shuffle · Repeat · Mix** en `y=122` (transporte en `y=92`, velocidad en `y=148`, herramientas en `y=170`, dock en `y=190`).
  - `MAIN_H` 196 → **214 px**; `MAIN_W` 280 → 300 px.
  - Repeat muestra el superíndice **"1"** cuando repite una sola canción (indicador abajo-derecha del botón); ciclo Off → All → One.
  - Shuffle/Repeat/Mix repintan al alternarse.
- **RUSTAMP Classic**: además del botón Mix lateral en el lateral (bajo el botón TL), el **transporte incluye `reverse.svg`** (flecha invertida) en `REVERSE_X=133`, justo después de Next; el clic activa/desactiva la reversa (`reverse_enabled` en `ThemeContext`).
- **Corrección posterior**: la posición lateral del Mix (debajo de TL, `SIDE_BTN_Y+SIDE_BTN_H+2`) solapaba con el Seek/toggle en pruebas reales (clic → `hit test` devolvía la barra Seek). El botón se movió a la **fila de toggles** (`MIX_BTN_X=242`, `TOGGLE_Y=88`, mismo tamaño que Shuffle/Repeat) pintado con `icon_btn` igual que shuffle/repeat.
- **Verificación (RUSTAMP Classic, 2026-11-18, dev API)**:
  - `select_theme 2` → tema classic; ventana Main 412×174.
  - Clic en Main (214,145) → `Reproducción hacia atrás activada` (reverse visible y funcional).
  - Clic en Main (384,145) ×2 → `Mezcla activada (3000 ms)` / `Mezcla desactivada` (toggle on/off).
  - Settings → pestaña Mix; clic ON/OFF → `Mezcla desactivada` / reactivar (ambas direcciones OK).
  - Settings → preset 2 s → `Crossfade: 2000 ms`; preset `0s` → `Mix desactivada`.
  - Clic ON/OFF: antes confirmaba el fallo → **app seguía viva**.
- **Incidencia observada a las 02:30:11**: la app se cerró limpiamente justo tras `SetCrossfade(2000)`. Logs: cero panics; las ventanas auxiliares (Settings → Eq → Playlist) recibieron `CloseRequested` y fueron destruidas vía `toggle_window`, después `ApplicationHandler::exiting` y `UI event loop exited` (config persistida). Ningún handler de `SetCrossfade`/`ClickWindow` llama a `toggle_window`/`request_quit`; el orden de destrucción (inverso de creación) corresponde a cierres externos (WM/usuario). **No reproducible** en dos relanzamientos posteriores con exactamente los mismos clics.
- **Ajuste de layout (Dark Studio)**: la fila de herramientas (`TOOLS_ROW_Y=140`) solapaba 4 px con la fila de toggles (`y=140..144` en `x=178..192`). `TOOLS_ROW_Y` 140 → **148**, `DOCK_Y` 162 → **172**, `MAIN_H` 214 → **222**. Sin solapes.
- **Mensaje de estado para Shuffle**: `Aleatorio: activado/desactivado` (antes no actualizaba la barra de estado).
- **Smoke test final (binario dist/rustamp, 2026-11-18)**: Main 450×333 @150%; shuffle → `Aleatorio: desactivado`; mix → toggle on/off; repeat → `Repetir: toda la lista`; sin solapes.

### 5) Incidencias / pruebas
- **Solapamiento anterior**: `TOGGLE_ROW_Y=92` chocaba con el transporte (`TRANSPORT_Y=92`) → el botón Mix resultó tapado. Se movió a `y=122` y se ajustaron velocidad/herramientas/dock.
- **Tests**: 94/94 verdes (sin tests nuevos para UI; verificación por dev-api).
- **Dev API** (arranque con `RUSTAMP_DEV=1 ./dist/rustamp --dev-api` + `dev.py`):
  - `click_window Main (361,199)` → toggle Mix → `status_message: "Mezcla activada (2000 ms)"`.
  - `click_window Main (322,199)` ×3 → `repeat: All` → `"Repetir: toda la lista"` → `One` → `"Repetir: una canción"`.
  - `click_window Settings (184,60)` → pestaña Mix abierta (ventana 450×378 @ 150%).
  - `click_window Settings (241,217)` → preset `2s` → `status_message: "Crossfade: 2000 ms"`.
  - `click_window Settings (400,136)` → toggle OFF → `"Mezcla desactivada"`.

### 6) Pendiente (ver PENDIENTES.md)
- Overlap real de crossfade (hoy son fundidos en los bordes).
- Sliders continuos.
- Persistencia de análisis (**hecha el 2026-11-18/19**, ver ronda 5) y `ui.json`; barra de progreso con cancelación.
- Artefacto universal macOS (lipo).

### Tests (8 nuevos, 94 en total, todos verdes)
- `tests/pitch_lock.rs` (4): el pitch lock se puede alternar, el audio sigue siendo válido y no es silencio, el consumo de origen cambia, y cambiar la velocidad con pitch activo no rompe nada.
- `tests/library_rescan.rs` (4): detección de extensiones sin distinguir mayúsculas, rechazo de no-audio (incluido el caso `carpeta.mp3/` que **el test detectó como bug real**), detección de archivos nuevos y de pistas desaparecidas.

### Incidencias
- `NamedKey::Equal` / `NamedKey::Minus` no existen en winit 0.30 → los atajos `+`/`-` comparan solo `Key::Character`.
- `is_audio("carpeta.mp3/")` devolvía true: un directorio con extensión de audio. Detectado por el test; el código de la app ya filtraba por `file_type().is_file()`.
- `rustamp-audio::convert` pasó a `pub mod` para poder testear el resampler y el stretcher.

---

## ✅ 2026-11-18/19 — Saneamiento de la interfaz: Settings con 4 pestañas, ventanas Normalize/BpmSync/Mix eliminadas, análisis global

**Problema**: menú Tools con textos montados/garabateados (overflow sin clipping), botones "pésimos" de shuffle/repeat/mix, y tres ventanas flotantes independientes (Normalize, BpmSync, Mix) que contradecían la dirección "todo cabe en Settings/Main/Playlist".

**Solución implementada**:

1. **Tools sin textos amontonados**: etiquetas recortadas (`draw_text`/`draw_caption` con clipping), botones más anchos en Classic (BTN_W 88→106, GAP 4→6), rutas de carpeta y mensajes de estado recortados, botones anclados a la derecha; tipografía RustAMP Classic para etiquetas.
2. **Settings con 4 pestañas en AMBOS temas** (Appearance | Mix | Normalize | BPM Sync):
   - **Normalize**: botón ON/OFF + presets −14/−16/−23 LUFS + línea "actual" (LUFS medido o aviso de análisis pendiente).
   - **BPM Sync**: mismo patrón (ON/OFF + objetivos 90/110/128/140/160 BPM + BPM actual).
   - Ambas pestañas fijan `normalize_target_lufs`/`bpm_sync_target_bpm` y repintan Main/Settings.
3. **Ventanas independientes ELIMINADAS por completo**: `WinKind::{Normalize,BpmSync,Mix}`, `WindowKind::*`, `ThemeContext::{*_open}`, brazos de pintado/hit-test, candidatos de dock/snap, atajos movidos a toggles (Alt+3/4/6 → `toggle_*_enabled()`), ayuda "unknown window kind" y `empaquetar.sh` actualizados. `cargo check --workspace` limpio.
4. **Fila de herramientas Main**: Dark Studio = Analysis (abre ventana) + Normalize (on/off); BPM Sync ya no tiene botón (vive en Settings → BPM Sync). **RUSTAMP Classic ahora tiene fila de herramientas propia** (Analysis + Normalize) — exigió ampliar `MAIN_H` 116→134 px (solo afecta a `window_size`).
5. **"Analyze" global en el footer del Playlist** (ambos temas, 4 botones en el footer): recorre las pistas locales de la playlist en un hilo aparte, `ffmpeg` ebur128+bpm por pista, cachea en `analysis.json` (`AnalysisCache`), y reporta "Análisis completado: N pista(s)" en la barra de estado. Sin bloquear la UI.
6. **El análisis por pista ahora TAMBIÉN persiste en `analysis.json`** (conexión `analysis_result_rx` → `AnalysisCache::insert/save`) — cierra el checkbox pendiente desde el 2026-11-15.
7. **Verificado con dev API** (binario release `dist/rustamp --dev-api`): Settings → Normalize ON/OFF ("Analiza la pista antes de normalizar"), preset −14 LUFS, BPM Sync ON/OFF ("BPM sync off"), target 128 BPM ("BPM sync target: 128 BPM"), Abrir/cerrar Settings, pestaña Mix (ON "Mezcla activada (5000 ms)", OFF restaurada), **botón "Analyze" del Playlist ejecutado: "Análisis completado: 3 pista(s)"** — `analysis.json` contiene las 3 pistas reales de la playlist con BPM/LUFS (96/−17.9, 192/−14.0, 144/−9.6), **Main Classic: la ventana Analysis se abre desde el botón y Normalize alterna ON↔OFF** (pantalla 412×201), restauración del tema `dark_studio` sin tocar la config del usuario. Suite completa: **94 tests verdes**.
8. **Higiene de config del usuario**: la instancia dev se cerró y `~/.config/RustAMP/config.toml` quedó byte-idéntico al estado previo (theme, crossfade, EQ…). El EQ power es activable por clic físico en la ventana Eq (registrado como interacción del usuario, no del código).

**Pendiente relacionado**: progreso/cancelación del análisis en barra, y solapamiento real (overlap) de crossfade.

---

## ✅ 2026-11-18/19 (2) — Dark Studio Main: reversa visible + Normalize/Pitch como iconos junto a Mix

**Problema** (informe del usuario, con captura): la reproducción hacia atrás estaba "escondida"; el botón Normalize tenía texto en vez de icono y no estaba junto a Mix/crossfade; el botón Pitch tenía texto/checkbox junto a la velocidad.

**Causa raíz (reversa)**: el botón de reversa se pintaba como píxeles manuales a la derecha del Play y **Stop se pintaba encima** (Play en x=play, Stop en x=play+40 pasaba por encima del glifo de reversa en play+32→+54) — resultado: invisible e inalcanzable en la práctica. El hit-test sí existía (por eso el clic físico activaba la reversa a ciegas).

**Solución**:
1. **`IconId::Reverse`** pasa a usarse de verdad en Main: nuevo botón propio (22 px) inmediatamente a la derecha del Play, como el resto de iconos (rounded_fill + blit), hit-test desplazado a la nueva posición (x entre Play y Stop), sin solapamientos.
2. **Iconos nuevos**: `normalize.svg` (barras de nivel bajo un techo — normalización de loudness) e `pitch.svg` (nota musical — tono constante). Ambos añadidos al atlas (`IconId::Normalize`, `IconId::Pitch`).
3. **Fila de iconos única** (Dark Studio): `shuffle · repeat · mix · normalize · pitch`, todos 22 px, fondo acentuado cuando activos. El botón de texto "Normalize" de la tool row y el checkbox "Pitch ☐" de la fila de velocidad **eliminados**; el código manual de píxeles de la reversa también (y la función `put_px`, ya sin uso).
4. **Tool row** de Dark Studio queda solo con **Analysis**.
5. Fila de velocidad simplificada a `− [valor] +` (el valor de velocidad ahora se ve limpio).

**Verificación** (dev API + captura X11 de la ventana): reversa alterna ON↔OFF en su nueva posición y quedó OFF al restaurar; Normalize (382,200) alterna "Normalización activada/desactivada"; Pitch (421,200) alterna "Pitch bloqueado/libre"; captura confirma `1.00×` visible y strip shuffle/repeat/mix/normalizar/pitch. **94 tests verdes**; release reempaquetado (`dist/`, 21:41) — la única diferencia respecto al build verificado es la posición de los botones (flag `--dev-api` incluido).

**Notas de higiene**: durante la verificación el usuario hizo un clic físico + arrastre sobre la ventana dev (02:44:36–02:45:16, coord vistas en log): activó/desactivó reversa y Mix varias veces; `crossfade_ms` quedó persistido en 0; se restauró a 5000 (valor previo a la sesión) — si se quiere Mix OFF, volver a pulsar el icono. La instancia dev se cerró y `config.toml` contiene byte-idéntico al estado previo (theme dark_studio, EQ on, crossfade 5000). Classic **no** recibió estos cambios: no tiene control de Pitch y la fila de herramientas clásica se mantiene con Analysis + Normalize (texto) — ver PENDIENTES.
