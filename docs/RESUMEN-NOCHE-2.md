# Resumen noche 2 (2026-12-12)

## Hecho y publicado: v0.3.0
https://github.com/cristobalmontenegro/rustamp-plus/releases/tag/v0.3.0
(CI verde Linux/Windows/macOS, AppImage probado). Detalle: docs/release-notes/v0.3.0.md.

## En curso (sin commit, en el árbol de trabajo)
- Ventana de letras (Alt+L / botón junto a ⓘ): `rustamp-tools/src/lyrics.rs`
  (.lrc, SYLT, USLT, LRCLIB opcional con caché, guardar .lrc sin sobrescribir;
  3 tests OK) y `rustamp-ui/src/lyrics_view.rs`. Compila; **falla**: con un
  .lrc junto a la pista la ventana dice "No lyrics" — falta depurar
  `maybe_load_lyrics`/ruta de la pista actual.
- MPRIS con nombre único por proceso (evita el pánico NameTaken con dos
  instancias). Sin probar.

## Pendiente (0.4.0)
Editor de etiquetas en Tools, gapless, playlists inteligentes, scrobbling
(ListenBrainz; Last.fm necesita API key), conversión de formatos, más
formatos/CUE. Ventana "Playback Speed" → barra (ver GUIA-UI).
