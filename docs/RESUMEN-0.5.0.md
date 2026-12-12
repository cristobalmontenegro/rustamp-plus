# Resumen de la ronda 0.5.0 (2026-12-12)

Detalle para usuarios: `docs/release-notes/v0.5.0.md`. Estado de cada pedido:
`docs/PENDIENTES.md` (filas 48–52, todas ✅).

## Qué se hizo

| Pedido | Resultado |
|---|---|
| Autosave .lrc y Analyze con letras | Settings → Lyrics, dos interruptores nuevos. Nunca sobrescribe; avisa de carpetas de solo lectura. |
| Error 503 de MusicBrainz | Ritmo de 1 consulta/s, reintentos y pausa de 30 s tras un 503; mensaje claro en Track Info. |
| Pendientes de 0.4 | Opus, WavPack, APE, WMA (con ffmpeg si está), hojas CUE, editor de reglas de playlists inteligentes, POPM como estrellas. |
| Convertir sin ffmpeg | MP3 (LAME), Ogg Vorbis y Opus compilados dentro del programa. CI verde en Linux, Windows y macOS. |
| Scrobbling "ambos" | ListenBrainz completo. Last.fm terminado en el código, pero apagado hasta que existan los secretos (ver abajo). |

## Cómo lo probé
Siempre con una configuración aparte (`XDG_CONFIG_HOME` en una carpeta de
pruebas) y copias de canciones; nunca con tu música ni tu configuración.

- **Conversión**: pruebas automáticas de ida y vuelta para las 8 calidades
  (duración, nivel, tono de 440 Hz y etiquetas). En vivo, dos MP3 → Opus desde
  Tools: duración igual al original, carátula y etiquetas copiadas, y la
  señal coincide con el original sin desfase (22 dB de relación señal/ruido,
  normal para un códec con pérdida).
- **Scrobbling**: 6 pruebas con un servidor simulado (nada se envía con OFF,
  formato de ListenBrainz, firma de Last.fm, cola que sobrevive a reiniciar,
  token rechazado). En vivo con un ListenBrainz simulado en mi equipo: pegar
  token → "Connected as tester"; "escuchando ahora" y la escucha al pasar la
  mitad; sin red la escucha quedó en cola y salió sola al volver; con OFF no
  salió nada. Los archivos de cuenta y cola quedan con permisos 0600.
- **Letras, formatos, CUE y reglas**: probados en vivo antes de cada commit
  (ver los mensajes de commit).

## Last.fm: lo que falta (solo tú)
1. Entra a https://www.last.fm/api/account/create con tu cuenta. Nombre
   `RustAMP+`, descripción "Reproductor de música de escritorio", Callback URL
   vacío.
2. Te da una **API key** y un **Shared secret**. No los pegues en el chat;
   en una terminal (cada comando te pide el valor sin mostrarlo):
   ```
   gh secret set LASTFM_API_KEY -R cristobalmontenegro/rustamp-plus
   gh secret set LASTFM_API_SECRET -R cristobalmontenegro/rustamp-plus
   ```
3. Avísame y publico una versión nueva: desde esa, Settings → Scrobble →
   Last.fm → **Connect** funciona. La prueba real con Last.fm queda para ese
   momento (hasta ahora solo con servidor simulado).

Para compilar en tu equipo con Last.fm: exportar `LASTFM_API_KEY` y
`LASTFM_API_SECRET` antes de `scripts/empaquetar.sh`.

## Notas
- **LAME es LGPL-3.0**: va compilado dentro del programa. Cumple la licencia
  mientras el código fuente esté disponible para quien recibe el programa
  (NOTICE lo explica). Si algún día el repositorio pasa a ser público, no
  hay que hacer nada más; si repartes binarios a terceros con el repositorio
  privado, conviene darles también el código.
- WMA sigue necesitando ffmpeg instalado: no existe un decodificador libre en Rust.
