# Resumen de la noche 2026-12-10 → 2026-12-11

Todo está en `main` de `cristobalmontenegro/rustamp-plus`, con CI verde en
Linux, Windows y macOS. Los binarios de Linux al día están en `dist/`
(`dist/rustamp`, `dist/rustamp-tools`). 118 tests pasan
(`cargo test --workspace --release`).

La lista completa con el estado de cada pedido está en
[`PENDIENTES.md`](PENDIENTES.md), en la sección "Ronda 2026-12-10/11".

## Terminado y probado en la app

| Qué | Cómo probarlo |
|-----|---------------|
| **Velocidad sin cortes** (antes se volvía loca al subir/bajar) | Mantén pulsado `+` o `−` de la velocidad con una canción sonando, con y sin Pitch: el sonido cambia suave, sin cortes ni clics. Paso 0.01×, Shift = 0.10×, rango 0.10–4.00×. |
| **Reversa ON/OFF continua** | A mitad de canción activa la reversa: sigue desde ahí hacia atrás y la barra retrocede. Quítala: sigue hacia delante desde el mismo punto, sin corte. |
| **Todo queda como estaba al cerrar** | Cambia volumen, balance, EQ, preamp, repetir, velocidad, pitch, mezcla, ventanas abiertas y su posición, tema; cierra y abre: todo igual, y la canción queda en pausa donde estaba (Play sigue). También aguanta un cierre brusco (se guarda cada 3 s). Una ventana que quedó fuera de pantalla vuelve a una visible. La reversa no se restaura a propósito. |
| **Presets de ecualizador** | En el EQ, botón **Presets** (Dark Studio, Pixel) o **PRESETS** (Classic): 18 presets (Rock, Pop, Classical, Dance, Full Bass, Headphones…). Abajo "+ Save current as..." con nombre; para borrar uno tuyo, clic en `x` y luego en `?`. Se guardan en `eq_presets.json`. |
| **Classic: velocidad y Pitch** | Fila de herramientas de Classic: `[-] 1.00x [+] PITCH` (clic en el número = 1.00×). |
| **Sin programas externos para analizar** | Ya no hace falta ffmpeg, bpm ni fpcalc. Analiza una pista (Alt+A) o la lista: BPM y LUFS salen igual. Comparado con 20 canciones: LUFS idénticos a ffmpeg, huellas casi iguales a fpcalc (3–4 % de bits distintos), BPM igual que `bpm` salvo octavas. |
| **Barra de progreso + Cancel** | Playlist → analizar la lista, o cualquier acción de Tools (Rename, Organize, Consolidate, Complete, Dedupe): abajo aparece la etapa, `n/total`, la barra y **Cancel**. Al cancelar se conserva lo ya hecho. |
| **Teclas multimedia** | Las teclas Play/Pausa, Siguiente, Anterior y Stop del teclado manejan RustAMP. En Linux aparece en los controles de música de GNOME/KDE (MPRIS) con el título; en Windows y macOS usa las del sistema. Probado en Linux. |
| **Crossfade solapado** | Activa Mix y elige una duración (p. ej. 4 s). Al final de una canción la siguiente empieza a sonar por debajo mientras la otra baja (sin hueco ni bajón de volumen). Stop, seek o Siguiente manual cortan la mezcla. |
| **Descargar desde la app** | Playlist → `+ URL` → pega un enlace de Spotify o YouTube → Add. Baja con spotdl a la carpeta de Tools (Folder), con progreso y Cancel; las canciones nuevas se añaden a la lista. Los enlaces de Google Drive funcionan como antes. Necesita `spotdl` instalado. |

## No terminado

- **Formulario de credenciales de Spotify dentro de la app**: hoy se
  configuran con `rustamp-tools config` en una terminal. Sin credenciales
  spotdl funciona, pero puede toparse con "Rate Limit".
- **Pantalla de duplicados para escuchar y elegir**: hoy Dedupe (Tools)
  elige solo y mueve las copias a cuarentena (no borra nada).
- **Espectrograma**.
- Ver también las secciones antiguas de `PENDIENTES.md`.

## Problemas conocidos / avisos

- **Balance**: mientras probaba, mis instancias de prueba escribieron en tu
  `~/.config/RustAMP/config.toml`. Devolví volumen (255) y tema
  (dark_studio); el balance quedó en 224 y no tengo claro si lo cambiaste
  tú (en la copia de seguridad estaba en 129). Si suena cargado a un lado,
  centra el balance una vez y quedará guardado. Desde entonces pruebo con
  una configuración aislada. Tus listas (`playlists.json`) están intactas.
- **BPM y octavas**: como cualquier detector, a veces da la mitad o el
  doble del tempo (en baladas suele acertar mejor que `bpm`).
- **Huellas antiguas**: la caché de duplicados puede tener huellas de
  fpcalc mezcladas con las nuevas; como son casi iguales, se agrupan bien.
  Si ves algo raro, borra `analysis.json` y vuelve a analizar.
- Las teclas multimedia en Windows/macOS compilan en CI pero solo las probé
  en Linux.

## Decisiones que te tocan

- ~~Borrar `old/`~~ hecho el 2026-12-11: borré las copias de RustAMP; MusicManager quedó respaldado en `cristobalmontenegro/music-manager-rs` (privado) y en `RustAMP+/MusicManager/`.
- Ventanas separadas estilo Winamp (una sola entrada en la barra de
  tareas): se quedan así salvo que prefieras una sola ventana.
