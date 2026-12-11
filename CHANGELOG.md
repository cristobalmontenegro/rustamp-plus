# Cambios

Las notas completas de cada versión están en `docs/release-notes/`.

## 0.2.0 — 2026-12-11

- Un solo ejecutable (`rustamp tools …` sustituye a `rustamp-tools`).
- Paquetes: AppImage y tar.gz (Linux), instalador y zip portable (Windows),
  .dmg universal (macOS). Icono en todos; acceso directo automático en Linux.
- Ventana Track Info (carátula, etiquetas, análisis completo) con botón ⓘ.
- Análisis completo en Rust y automático al reproducir; BPM y tonalidad en la playlist.
- Crossfade 0–30 s con barra y mezcla solapada real.
- Velocidad sin cortes (0.10–4.00×, paso 0.01×), reversa continua.
- Presets de EQ, persistencia total de la sesión, teclas multimedia,
  descargas desde la app, barra de progreso con Cancelar.
- Sin ffmpeg/bpm/fpcalc.

## 0.1.x

- Fork de RustAMP + port de MusicManager (`rustamp-tools`).
