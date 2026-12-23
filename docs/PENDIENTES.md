# RustAMP+ - Pendientes

> **Regla de interfaz del usuario:** "si necesita escalas piensa usar barra como en las otras funciones, debemos dejar las cosas homogéneas" → ver [GUIA-UI.md](GUIA-UI.md).

Este proyecto fusiona el reproductor Winamp‑alegre de RustAMP con las herramientas de gestión de biblioteca de MusicManager.

## 🌙 Ronda 2026-12-10/11 — pedidos del usuario (lista maestra)

Estado: ✅ hecho · 🔧 en curso · ⏳ pendiente · ❓ necesita decisión del usuario.
Entre comillas, las palabras del usuario.

| # | Pedido | Estado |
|---|--------|--------|
| 1 | Ordenar la carpeta, lo que no sirve a `old/` ("limpia lo que no sirve, ponerlo quizás en carpeta old, para luego bajo confirmación poder mandarlo a volar"); repo git privado + CI en Linux/Windows/macOS | ✅ (repo `cristobalmontenegro/rustamp-plus`; `old/` borrado el 2026-12-11 con tu visto bueno: copias de RustAMP eliminadas; MusicManager respaldado en el repo privado `cristobalmontenegro/music-manager-rs` y movido a `RustAMP+/MusicManager/`) |
| 2 | Reversa a mitad de canción: "debería reproducir hacia atrás desde el punto donde se elige y la barra de progreso viajar hacia atrás también" | ✅ (activar) |
| 3 | Reversa al quitarla: "se corta por un instante y continúa, el efecto de continuidad no se consigue" | ✅ la pista queda en memoria y solo cambia el sentido de lectura (sin reabrir ni vaciar buffers) |
| 4 | Una sola entrada en la barra de tareas: "en winamp eran 3 ventanas, pero no salían 3 iconos en la barra de programas" | ✅ |
| 5 | Minimizar: "se minimiza programa pero deja las ventanas EQ y Playlist en ventana" | ✅ |
| 6 | Velocidad: "se puede cada 1? … se puede llegar a 0? se puede llegar a más de 2X?" → paso 0.01×, Shift 0.10×, rango 0.10–4.00× (0× = pausa, no se permite) | ✅ (pero ver #7) |
| 7 | Regresión: "cambiar la speed up o down hace que se vuelva loca la reproducción, se corta y no está funcionando" | ✅ el cambio se aplica en caliente con rampa de ~30 ms; ya no se reconstruye el resampler en cada paso |
| 8 | Persistencia total: "al cerrar y volver a abrir, se pierde la posición del volumen y del balance… si cierras y vuelves a abrir todo debería estar como antes" | ✅ `session.json` (velocidad, pitch, repetir, mezcla, normalizar, BPM sync, EQ, ventanas abiertas y posiciones, tamaño de playlist, pestaña de ajustes, pista y posición en pausa) + config/playlists con escritura atómica y autoguardado cada 3 s; ventanas fuera de pantalla vuelven a una visible. La reversa no se restaura a propósito |
| 9 | Layout: "dependiendo del tema, las ventanas deberían tener mismo ancho, se descuajeringan"; "en el tema classic hay montones montados sobre otros"; "arreglar todo es bastante caótico" | ✅ anchos iguales por tema, columna acoplada sin huecos (solo ventanas alineadas), Classic reordenado sin solapes, EQ legible, etiqueta Theme en Settings, sin recuadros vacíos, PREFS de Classic legible, marcas 50/100/200/300 % en su sitio real |
| 10 | Tema Pixel: símbolos que salían como "0" (−, ▾) | ✅ (sustitución + test que revisa todos los textos) |
| 11 | Presets de ecualizador: "al igual que en winamp, ofrecer una lista de presets de equalizer? habían varios" (lista propia + guardar/borrar presets del usuario) | ✅ botón Presets/PRESETS en el EQ de los 3 temas → menú con 18 presets incluidos, "Mis presets" (guardar el actual con nombre, borrar con doble clic en x → ?), se guardan en `eq_presets.json`; el último elegido se recuerda |
| 12 | Programas externos: "¿qué alternativas hay? ¿rehacerlos en Rust?" → ffmpeg (LUFS) → ebur128, bpm → detector en Rust, fpcalc → rusty-chromaprint (revisar licencia); spotdl queda como externo opcional | ✅ ya no hace falta ffmpeg/bpm/fpcalc: decodificación con symphonia, LUFS con `ebur128` (idéntico a ffmpeg en 20 temas), BPM con detector propio (flujo espectral + autocorrelación; coincide con `bpm` salvo octavas, donde suele acertar mejor: baladas a 66/70 en vez de 131/141), huellas con `rusty-chromaprint` (MIT; 3–4 % de bits distintos frente a fpcalc, misma longitud y formato) |
| 13 | Barra de progreso + cancelar en análisis y acciones de biblioteca | ✅ franja con etapa, n/total, barra y botón Cancel abajo en Playlist (analizar la lista) y en Tools (renombrar, organizar, consolidar, completar, duplicados); al cancelar se guarda lo ya analizado |
| 14 | Crossfade solapado real entre dos pistas | ✅ con Mix activo, en los últimos N segundos la siguiente pista empieza a sonar por debajo (potencia constante: la saliente baja en coseno, la nueva sube en seno); conserva velocidad y pitch; stop/seek/siguiente manual cortan la mezcla; la última pista de la lista solo baja |
| 15 | Funciones de la GUI de MusicManager que faltan: formularios de Descarga y Credenciales en Tools, pantalla para escuchar duplicados y elegir, espectrograma, teclas multimedia (multiplataforma, no evdev) | 🟡 hecho: teclas multimedia (MPRIS en Linux, macOS, Windows) y descarga desde la app (pegar enlace de Spotify/YouTube en "+ URL" → spotdl baja a la carpeta de Tools, progreso + Cancel, lo nuevo se añade a la lista). Falta: formulario de credenciales de Spotify en la app (hoy: `rustamp-tools config`), pantalla de duplicados para escuchar y elegir (hoy: Dedupe mueve a cuarentena), espectrograma |
| 16 | Classic: control de Pitch e icono de Normalize como en Dark Studio | ✅ Classic tiene ahora `[-] 1.00x [+] PITCH` en la fila de herramientas (clic en el número = 1.00x); Normalize sigue como botón de texto al estilo Classic |
| 17 | "terminar los pendientes", "documenta todo", "push y commit las veces que necesites, mejor versiones probadas" | ✅ este documento + `docs/RESUMEN-NOCHE.md` |


## 🌅 Ronda 2026-12-11 (mañana) — pedidos del usuario

| # | Pedido (palabras del usuario primero) | Estado |
|---|--------|--------|
| 18 | "en settings/mix el crossfade esta en casilleros independientes debería estar en una barra como el volumen, que permita regular los segundos a voluntad hasta un máximo de 30. De 0 a 30." | ✅ barra 0–30 s en pasos de 0.5 s (arrastrar, clic o rueda), 0 = apagada; la duración se recuerda aunque apagues Mix; en pistas cortas la mezcla dura como mucho un tercio de la pista |
| 19 | "en el playlist ya funciona el analisis de las pistas, pero eso no se ve en ningun lado… si nunca ha sido analizada una pista, el hecho de reproducirla debería realizar el análisis per-se. que se analiza? todo, tempo, loudness, status, bpm, volumen, etc..." | ✅ análisis completo en Rust en una pasada (~1 s por pista): BPM y su confianza, tonalidad (+ Camelot), LUFS, rango LRA, pico verdadero y de muestra, RMS, factor de cresta, rango dinámico (DR), ganancia tipo ReplayGain, silencios al inicio/fin, recortes, errores de decodificación y truncado, formato/frecuencia/bits/bitrate. Al reproducir una pista sin analizar se analiza sola en segundo plano y queda en `analysis.json` (clave ruta + tamaño + fecha); "Analyze" de la playlist salta las ya analizadas. Se ve: BPM · Camelot a la derecha de cada fila de la playlist y en el título de la ventana principal |
| 20 | "aplasto el boton analyze en el reproductor… no sale nada… debería salir toda la info complementaria de la pista como todas las etiquetas id3 caratula, todo… reemplazar el nombre en ese botón por un ícono… track Analisis no se si debera ser el nombre de esa ventana... Quizás sería más información?" | ✅ la ventana pasa a llamarse **Track Info** (Info de pista): carátula, título/artista/álbum, todas las etiquetas, archivo y todo el análisis, en secciones con scroll (rueda); botón Analyze para repetir. El botón del reproductor es ahora un icono ⓘ (tooltip "Track info"); abre/cierra la ventana como antes y su estado se guarda. Arreglado: el botón no mostraba nada porque no leía la caché |
| 21 | "crear un release en github y metes ahi los compilados de linux, windows y macos? es posible empacar todo en un solo archivo? porque existe rustamp-tools?… porque en linux no tiene ícono y sale una rueda dentada?… quizás hay que armar instaladores?" | ✅ un solo ejecutable (`rustamp tools …`), icono: Windows dentro del .exe, macOS en el .app, Linux con `.desktop` automático (`rustamp --install-desktop`); paquetes AppImage + tar.gz con install.sh, instalador Inno Setup + zip portable, .dmg universal; release v0.2.0 publicado (8 archivos; Linux probado en este PC, Windows/macOS compilados y empaquetados en CI) |

## 🌙 Ronda 2026-12-12 — ajustes tras probar la 0.2.0

| # | Pedido (palabras del usuario primero) | Estado |
|---|--------|--------|
| 22 | "el normalize, debe también tener una barra como el volumen, esos botones son muy estáticos. el rango debe ser amplio" | ✅ barra de -30 a -5 LUFS en pasos de 0.5 (arrastrar, clic o rueda) en los 3 temas; muestra cuánto sube/baja la pista actual; ganancia hasta ±20 dB |
| 23 | "en el equalizer, cuando hago clic en el boton, se activa y desactiva, pero si no muevo el mouse, el boton no refleja el cambio." | ✅ el bucle de eventos no volvía a despertar si se acababa de pintar; ahora se programa el repintado y cualquier clic, tecla, tecla multimedia o comando repinta todas las ventanas |
| 24 | "cuando me cambio de app, y luego regreso a la app, se abre el reproductor, pero el resto de ventanas quedan como atrás... no se muestran/reactivan al reactivar la pantalla principal de la app" | ✅ Linux/X11: los paneles se marcan como "transitorios" de la ventana principal y el escritorio los sube juntos; Windows: ventanas "propiedad" de la principal. macOS sin cambio (pendiente de probar en un Mac) |
| 25 | "en la info de la pista, se puede añadir año, info sobre quien escribió la canción… info acerca del artista de la cancion, etc... quizás se puede obtener info del internet, wikipedia" | ✅ sección **Credits** con lo que traen las etiquetas (año, compositor, letrista, autor, productor, sello, ISRC…) y sección **Online**: MusicBrainz (créditos de la obra, primer lanzamiento, géneros, país y años del artista) + resumen de Wikipedia con enlace. En segundo plano, con caché en `online.json`, 1 consulta/s, sin bloquear la app; botón "Online info: ON/OFF" en la misma ventana (se recuerda) |
| 26 | "aqui mismo en File en el info del archivo, podrías agregar un icono de folder para abrir el admin de archivos con el archivo seleccionado?" | ✅ botón "Show in folder" en la sección File: abre el gestor de archivos con la pista seleccionada (Linux: FileManager1 por D-Bus o xdg-open; Windows: explorer /select; macOS: open -R) |
| 27 | "En BPM Sync, igual que en los otros, debe ir una barra tipo volumen para elegir a que BPM debe operar... el rango debe ser amplio" | ✅ barra de 40 a 240 BPM en pasos de 1; iguala a medio o doble tiempo (70 BPM con objetivo 140 → 1.00×) y la velocidad se limita a 0.5–2×; muestra la velocidad que aplicará |
| 28 | "Los Playlist, se deben poder renombrar..." | ✅ "Rename" en cada fila del selector de playlists (▼): ventana para escribir el nombre (Enter guarda, Esc cancela); no admite vacíos ni repetidos; se guarda |
| 29 | "En la lista de canciones del playlist o librería, también debería salir la longitud de las pistas el tiempo..." | ✅ duración (m:ss) a la derecha de cada fila, junto a BPM · tonalidad; se lee de la cabecera de cada archivo en segundo plano, sin decodificar |
| 30 | "al cambiar tamaño del playlist, cuando uno se ubica en la esquina, debería cambiar el cursor del mouse… durante el proceso de hacer resize… la pantalla momentáneamente se vuelve negra" | ✅ cursor de redimensionar en la esquina y en los bordes derecho e inferior de la playlist (también se puede arrastrar desde los bordes); al cambiar de tamaño se pinta en el mismo evento, sin fondo negro |
| 31 | "el icono del programa, sigue con una rueda dentada, eso se puede arreglar?" | ✅ el dock ya mostraba el icono; la rueda era el **archivo** del programa en el gestor de archivos (un ejecutable de Linux no puede llevar icono dentro). Ahora RustAMP+ le pone su icono al archivo (metadatos de GIO) al instalar el acceso directo, también al AppImage; `install.sh` igual |
| 32 | "boton de settings debería funcionar como los otros, activas se cambia de color y aparece ventana, y si cierras o vuelves a hacer clic en el mismo boton desactiva" | ✅ el botón de engranaje se ilumina cuando Settings está abierta y otro clic la cierra (como EQ/Playlist/Tools), en los 3 temas |
| 33 | "boton de repeat y repeat 1 se ve mal, arreglar cambiar por mejor icono, el 1 casi no se nota tampoco..." | ✅ iconos nuevos: bucle limpio para Repeat y bucle con un "1" grueso para Repeat 1; apagado se ve atenuado, encendido con acento (en Classic se ve el "1" también) |

### ❓ Decisiones pendientes del usuario
- **macOS: firma y notarización** — la app va sin notarizar (hace falta una cuenta de desarrollador de Apple, 99 USD/año). Se abre con clic derecho → Abrir. ¿Quieres pagarla?
- **Windows: firma de código** — sin certificado, SmartScreen avisa la primera vez. Un certificado cuesta dinero; decir si interesa.
- Paneles como ventanas separadas (estilo Winamp) se mantienen; si prefieres una sola ventana, decirlo.

## 0️⃣ Inmediatas — Funcionalidad real en las ventanas ⚙️

> El usuario pidió (2026-11-15): **¡sin placeholders!** Las 6 funciones de MusicManager deben vivir en ventanas acoplables con botones tipo EQ/Playlist, y deben FUNCIONAR.

- [x] **Velocidad de reproducción** — ✅ botones `−`/`+` en la barra principal (paso 0.05×, 0.25–4.0×) + **checkbox Pitch** (time-stretch real con `SincFixedIn`, tono constante). Sin ventana propia
- [x] **Análisis forense de pistas** (`WinKind::Analysis`, Alt+2) — ✅ hilo aparte con `analyze_bpm`/`analyze_loudness`, BPM/LUFS en pantalla, atajo Alt+A
  - [x] Persistir el resultado del análisis en `AnalysisCache` (`analysis.json`) desde la UI — hecho el 2026-11-18 (análisis por pista Y batch del playlist, ver ronda 5)
- [x] **Nivelar volumen (Normalize)** (`WinKind::Normalize`, Alt+3) — ✅ ganancia `(objetivo − LUFS)` ±12 dB aplicada en el DSP, on/off + objetivos −14/−16/−23 LUFS
- [x] **Nivelar según tempo (BpmSync)** (`WinKind::BpmSync`, Alt+4) — ✅ `rate = objetivo / BPM` limitado a 0.75–1.25×, on/off + 5 objetivos BPM
- [x] **Reproducción hacia atrás** — ✅ botón junto al Play (flecha invertida), pista decodificada e invertida frame a frame, atajos Alt+R / Alt+5. Sin ventana propia
- [x] **Mezcla de pistas (Mix / crossfade)** (`WinKind::Mix`, Alt+6) — ✅ `SetCrossfadeMs` + fade-in/fade-out reales en los bordes de pista, 6 presets (0–8 s)
  - [x] Crossfade solapado (overlap real entre dos pistas) — hecho 2026-12-11 (ver #14)
- [x] **Duplicados** ✅ Etapa MD5 → fpcalc → AcoustID implementada y probada (ver RESUELTOS)

## 1️⃣ Interfaz de usuario

### Hecho en esta ronda (6ª tanda, 2026-11-18/19)
- [x] **Reversa ya visible**: el botón de reproducción hacia atrás estaba oculto bajo Stop (se pintaba manualmente con píxeles a la izquierda de Stop, que se pintaba encima) — ahora usa `IconId::Reverse` (`reverse.svg`, flecha + barra) en un botón propio 22 px entre Play y Stop, con el mismo tratamiento visual que el resto de iconos
- [x] **Normalize = solo icono**: el botón "Normalize" de la fila de herramientas de Dark Studio se eliminó y pasa a la fila de iconos junto a Mix (`IconId::Normalize`, `normalize.svg` — barras bajo un techo)
- [x] **Pitch = solo icono**: el checkbox "Pitch ☐" de texto junto a la velocidad pasó a la fila de iconos (`IconId::Pitch`, `pitch.svg` — nota musical); el row de velocidad queda `− [valor] +` solamente
- [x] **Fila de iconos completa** (Dark Studio): `shuffle · repeat · mix · normalize · pitch` — todos 22 px con fondo acentuado cuando están activos; los hit regions se desplazaron en consecuencia (reversa: nuevos márgenes; strip inicia en x=166)
- [x] **Tool row de Dark Studio** queda con **solo Analysis** (Normalize se mudó a la fila de iconos)
- [x] Verificación con dev API + captura X11 de la ventana: reversa alterna ON↔OFF en su nueva posición, Normalize y Pitch alternan ON↔OFF desde los iconos (mensajes "Normalización…" / "Pitch bloqueado/libre"), captura confirma el layout (`1.00×` visible, strip de 5 iconos)
- [x] Release reempaquetado en `dist/` (21:41) y **94 tests verdes**
- [ ] Classic no tiene controles de Pitch en Main (no había allí ni checkbox ni botón; sin cambios)
- [ ] El botón "Normalize" de Classic sigue siendo texto dentro de la fila de herramientas clásica (no hay hueco para otro icono junto a Mix sin re-flujo del toggle row); si se desea el mismo tratamiento icono+junto a Mix, pedirlo

### Hecho en esta ronda (5ª tanda, 2026-11-18/19)
- [x] **Tools con textos saneados**: etiquetas recortadas (clipping) en ambos temas, botones más anchos en Classic, rutas de carpeta y mensajes de estado recortados y anclados — ya no se montan
- [x] **Settings con 4 pestañas en AMBOS temas** (Appearance | Mix | Normalize | BPM Sync):
  - Normalize: ON/OFF + presets −14/−16/−23 LUFS + línea "actual"
  - BPM Sync: ON/OFF + objetivos 90/110/128/140/160 BPM + BPM actual
- [x] **Ventanas independientes Normalize / BpmSync / Mix ELIMINADAS por completo** (WinKind, WindowKind, pintado, hit-tests, dock/snap, atajos Alt+3/4/6 → toggles, ayuda dev API) — sus opciones viven solo en Settings / la barra Main
- [x] **Playlist footer con "Analyze"** (ambos temas): análisis batch de **todas las pistas locales de la playlist** en hilo aparte → `analysis.json`, mensaje "Análisis completado: N pista(s)". Verificado con pista real (3/3 analizadas)
- [x] **El análisis por pista también persiste en `analysis.json`** (antes solo vía CLI)
- [x] **RUSTAMP Classic Main gana fila de herramientas** (`MAIN_H` 116→134 px): botones **Analysis** (abre ventana) y **Normalize** (on/off), igual que Dark Studio
- [x] **Dark Studio Main**: fila de herramientas = Analysis (ventana) + Normalize (on/off); BPM Sync ya no tiene botón (solo Settings → BPM Sync)
- [x] Verificación con dev API release: tabs Settings, BPM 128, Mix ON/OFF, Analyze del Playlist, Main Classic (Analysis abre, Normalize alterna) — todo OK; **94 tests verdes**; release reempaquetado en `dist/`
- [x] Higiene: instancia dev cerrada y `config.toml` restaurado byte-idéntico al estado previo (theme/crossfade/EQ)
- [ ] Barra de progreso/cancelación para el análisis batch y las acciones de biblioteca

### Hecho en esta ronda (4ª tanda, cierre)
- [x] **Tooltips**: al posar el cursor sobre **cualquier botón/control** aparece una etiqueta flotante con su nombre (temas Dark Studio y RUSTAMP Classic)
- [x] **Botón de mezcla (Mix)** en la barra principal: icono de **flechas entrelazadas** (`mix.svg`), clic para activar/desactivar el crossfade (estado activo con fondo acentuado)
- [x] **Settings → nueva pestaña `Mix`**: botón Enabled (ON/OFF) + **Duration** (0–6 s) para los segundos de "entrelazamiento"
- [x] **Barra principal reorganizada** (Dark Studio): transporte centrado, **fila de toggles** (Shuffle · Repeat · Mix) visible bajo el transporte, fila de velocidad (`− [valor] +` + checkbox Pitch), fila de herramientas y dock inferior; ventana más alta (222 px). Sin solapamientos (fila herramientas 140→148, dock 162→172, alto 214→222)
- [x] **Repeat con "1"** visible al repetir una sola canción; ciclo Off → All → One con indicador
- [x] **Reversa visible también en RUSTAMP Classic**: icono `reverse.svg` en la barra de transporte junto a Next
- [x] **Mix en RUSTAMP Classic**: botón con flechas entrelazadas en la **fila de toggles** (junto a Shuffle/Repeat, `MIX_BTN_X=242`, `TOGGLE_Y=88`) — la posición lateral anterior solapaba con el Seek y se descartó; pestaña Mix en PREFS
- [x] Botón de rescan circular ya presente junto a `+`/`−` en la biblioteca (ronda anterior)
- [x] **Shuffle con mensaje de estado** (`Aleatorio: activado/desactivado`)
- [x] **Verificación en máquina real (dev API)**: Mix en Main (ambas activan/desactivan, 3 s por defecto), Repeat ciclo completo (Off→All→One), Settings→Mix: ON/OFF en ambas direcciones, preset 2 s, preset 0 s (desactiva), reverse en Classic — todo OK; la app permanece viva
- [ ] (Nota) A las 02:30:11 la app se cerró una sola vez: cero panics, cierres CloseRequested Settings→Eq→Playlist (orden inverso de creación) → `exiting`; ningún handler nuestro llama a toggle/request_quit; **no reproducible** (ver RESUELTOS). Config guardada correctamente

### Hecho en esta ronda (3ª tanda)
- [x] **Botón circular de rescan** en la barra de la biblioteca (quita lo que no existe, añade lo nuevo)
- [x] Botones de la fila de herramientas con estado on/off real (se repintan al abrir/cerrar)
- [x] Layout de la ventana principal reorganizado: `tools 128 | speed 148 | dock 170` (alto 196 px)


### Hecho en esta ronda (2ª tanda)
- [x] **Ventana Tools funcional**: 6 acciones reales de MusicManager (Rename, Organize, Consolidate, Complete, Dedupe, Deps) en hilo aparte + selector de carpeta
- [x] Pintado de las 6 ventanas de herramientas en el tema **RUSTAMP Classic** (ya no usa el chrome genérico)
- [x] Persistir el resultado del análisis (BPM/LUFS) en `analysis.json` desde la UI — hecho el 2026-11-18 (ronda 5)
- [ ] Barra de progreso/cancelación del análisis y de las acciones de biblioteca
- [ ] Sliders continuos (los presets de velocidad/crossfade son botones discretos)

- [x] Análisis forense verificado con pista real (225 BPM / −22 LUFS detectados)
- [x] Normalización verificada (−1.0 dB aplicado hacia −23 LUFS)
- [x] BPM sync verificado (225 → 140 BPM = 0.75×, limitado a ±25 %)
- [x] Velocidad verificada (1.50× aplicado al motor)
- [x] Crossfade verificado (4000 ms persistidos en config)
- [x] Dev API ampliada + `dev.py` para pruebas automatizadas
- [x] 10 tests nuevos (velocidad, reversa, normalización); suite del workspace verde
- [x] Release compilado y empaquetado en `dist/` (`empaquetar.sh`)


- [x] Controles reales en las 6 ventanas (Dark Studio) — ✅ `paint_tool_window` + `tool_hits`
  - [x] Pintado equivalente en el tema **RUSTAMP Classic** ✅
- [ ] Progreso de análisis con barra + cancelación
- [ ] Persistencia de estado (ui.json) para las ventanas nuevas
- [ ] Ajuste de ventana Tools en tema clásico (botón TL ya existe)

## 2️⃣ Compatibilidad y empaquetado

- [x] **CI macOS**: `macos-latest` + `aarch64-apple-darwin` añadidos a la matriz del release workflow
- [x] **Empaquetado del CLI** `rustamp-tools` en los 3 sistemas del workflow
- [ ] Artefacto universal macOS (`lipo` x86_64 + arm64)
- [x] Binarios de release Linux x86_64 — **`dist/rustamp` (20 MB) + `dist/rustamp-tools` (6.4 MB)** vía `empaquetar.sh`
- [x] GUI arranca en Linux (X11 verificado: crea Main/Playlist/Eq y las 6 ventanas de herramientas)
- [ ] Windows (x86_64-pc-windows-msvc): compilación local no disponible aquí; validado solo por CI

## 🌙 Ronda 2026-12-12 (2) — tras probar la 0.2.1

| # | Pedido (palabras del usuario) | Estado |
|---|---|---|
| 34 | "playlist debería permitirme ordenar por bpm, o por nombre, o por duración... si cambio el orden de una playlist, como la grabo con el mismo nombre?" | ✅ 0.3.0 |
| 35 | "al hacer doble clic sobre el arte del album, debería permitir verlo más grande" | ✅ 0.3.0 |
| 36 | "cuando está activado mix crossfade y pongo siguiente canción debería respetar el crossfade… cuando el crossfade está activado y pongo para atrás no debe ir al comienzo de la canción sino directo a la canción anterior" | ✅ 0.3.0 |
| 37 | "Tools se ve medio raro tiene texto montado, y no es claro como funciona eso... rename, que rename hace?… debe ir avisando las cosas, claramente, paso a paso… si es necesario un panel adicional para estas herramientas, deberías considerarlo" (eligió: panel aparte con vista previa, confirmación y deshacer) | ✅ 0.3.0 |
| 38 | "el replaygain no es lo mismo que normalize?" → "si esta bueno" (Normalize por pista o por álbum, leyendo etiquetas ReplayGain) | ✅ 0.3.0 |
| 39 | "alguna idea que robar/copiar a otros reproductores open source? Esto desde tools... quizás conversión entre formatos, lectura de distintos formatos?" → "creo todas las ideas son buenas, siempre que el usuario tenga el control / lo que corresponda a tools dejarlo ahí..." (conversión de formatos, gapless, playlists inteligentes, scrobbling, más formatos/CUE) | 🟡 0.4.0/0.4.1: letras, editor de etiquetas, conversión FLAC/WAV, gapless, playlists inteligentes. Faltan: CUE, scrobbling |
| 40 | "para lyrics debería haber otra pantallita que activas/desactivas, y si claro sincronizada sería bueno!" | ✅ 0.4.0 |
| 41 | "editor de etiquetas en tools, misma estrategia que el usuario tenga todo el control, mostrar advertencias en caso que se requiera..." | ✅ 0.4.0 (Tools → Editar etiquetas: varios archivos o uno con el filtro, avisos al reemplazar o borrar, vista previa, deshacer) |
| 42 | "completa eso, te dejo trabajando / compila, push, commit, release / quedate trabajando hasta terminar" | ✅ 0.3.0 y 0.4.0 publicadas (ver RESUMEN-NOCHE-2.md) |
| 43 | "pitch constant eso creo no sirve?" | ✅ 0.3.0 |
| 44 | "un boton para activar desactivar bmpsync desde el reproductor principal hay que agregar, sería solo un icono" | ✅ 0.3.0 |
| 45 | "eso del pitch constant, hay algo que se deba ajustar, si es así debería ir en settings como el resto de funciones..." | ✅ 0.3.0 |
| 46 | "ok, si necesita escalas piensa usar barra como en las otras funciones, debemos dejar las cosas homogéneas" (regla general: ver docs/GUIA-UI.md) | ✅ 0.3.0 |

## 3️⃣ Publicación

- [ ] GitHub Releases Linux / Windows / macOS
- [ ] README con nuevas ventanas/tooling
- [ ] Firmas/notarios (opcional)

## ✅ Completado (ver RESUELTOS.md)

- Configuración del workspace fusionado, crate `rustamp-tools`, CLI completo
- Infraestructura de ventanas Tools + 6 ventanas nuevas + atajos Alt+T / Alt+1..6
- Dedupe por etapas (MD5 → huella local → AcoustID con bucket de duración) + cache de huellas + 36 tests verdes
- Directorio de config renombrado `music-manager` → `rustamp-tools`
- Tooltips en todos los controles (Dark Studio + RUSTAMP Classic)
- Botón Mix (flechas entrelazadas) en la barra principal + pestaña Mix en Settings (Enabled + Duration)
- Barra principal reorganizada: transporte centrado, fila Shuffle·Repeat·Mix visible, repeat con "1" en modo One
- Reversa visible en RUSTAMP Classic junto al transporte; Mix en la fila de toggles de Classic
- Release Linux empaquetado en `dist/` (Binarios 20 MB + 6.4 MB) — build verificado 2026-11-18 con Main 222 px sin solapes

## Glosario

- `WinKind::Tools`: Panel de gestión de biblioteca.
- `rustamp-tools`: Crate de lógica de MusicManager + binario CLI.
- `analysis.json`: Caché de BPM/LUFS/huellas indexada por ruta absoluta.
- `ui.json`: Persistencia de configuración de ventanas adicionales.
| 47 | "botones de Playlist, EQ y Tools pueden achicarse a icono. Tools una herramienta, EQ se puede por ultimo dejar las dos letras y Playlist poner PL o un ícono apropiado..." / "continua trabajando y termina / deja la version probada y funcional / push, commit, release" | ✅ 0.4.0 (Dark/Pixel: EQ en letras, iconos de lista y llave; Classic ya usa TL/EQ/PL) |
| 48 | "en settings agregar opción para autosave lrc files, y podría haber otra opcion para que el Analyze del playlist genere los lrc de todos los archivos en la playlist..." | ✅ 0.5.0 (Settings → Lyrics: guardar .lrc al encontrarla y Analyze también busca letras; nunca sobrescribe) |
| 49 | "error 503, mirar adjunto" (Track Info → Online: MusicBrainz 503) | ✅ 0.5.0 (1 consulta/s, reintentos, pausa de 30 s tras un 503 y mensaje claro) |
| 50 | "que fue que no terminas todos los pendientes?" → Opus, WavPack, APE, WMA, hojas CUE, editor de reglas de playlists inteligentes; Popularimeter crudo en Track Info | ✅ 0.5.0 (Opus, WavPack, APE; WMA con ffmpeg si está instalado; hojas CUE; editor de reglas en Tools; valoración como estrellas) |
| 51 | "para convertir, si necesitas ffmpeg, eso debe haber disponible para win+mac+linux si eso no será un problema, pues lo incluyes, o puedes hacer una especie de librería en rust que lo maneje" → MP3/OGG/Opus sin instalar nada | ✅ 0.5.0 (LAME, Vorbis y Opus van dentro del programa en los 3 sistemas) |
| 52 | "ambos, si se puede" → scrobbling ListenBrainz (token) y Last.fm (conectar en el navegador), apagado por defecto | ✅ 0.5.0 (ListenBrainz listo; Last.fm listo en el código, se activa cuando se guarden los secretos LASTFM_API_KEY/SECRET: ver RESUMEN-0.5.0.md) |
| 53 | "playlist inteligente no me deja ver que archivos coinciden, ni filtra ni hace nada, como carajos funciona?" | ✅ 0.5.2 (el ejemplo gris parecía un valor: reglas con valor inicial, barra, listas para elegir, vista previa en vivo "X de N" con tabla, Analizar ahora, línea "Cómo funciona") |
| 54 | "falta agregar un modo DJ … que los beats coincidan al momento de crossfade, pero también deberías poder seleccionar la parte de la siguiente pista donde empezar" + "un bug … se detuvo justo antes de la mezcla" + "DJ mixing points puede estar en otra ventanita aparte? … la mezcla es espantosa, audio se distorsiona y se entrecorta" | ✅ 0.6.0 (bug: con aleatorio la última pista del orden preparaba una mezcla sin siguiente y se paraba; modo DJ con rejilla de beats, ventana DJ con puntos de entrada/salida; distorsión: suma de 2 pistas recortaba → limitador −1 dB; cortes: la velocidad saltaba ±10 % en cada beat → corrección suave). Pendiente a futuro: 2 instancias con salidas de audio distintas (cabina de DJ con auriculares) |
| 55 | "las mezclas salen bien, aunque a veces parece se ensucian un poco, especialmente si se pone música con diferentes bpm" (al probar 0.6.0) | ⏳ Para más adelante: revisar mezclas con tempos muy distintos (time-stretch de las dos pistas a la vez, graves, duración de la mezcla según la diferencia de BPM) |
