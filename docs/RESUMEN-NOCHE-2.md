# Resumen noche 2 (2026-12-12)

## Publicado

### v0.3.0
https://github.com/cristobalmontenegro/rustamp-plus/releases/tag/v0.3.0
Tools seguro (simular → confirmar → deshacer), ordenar playlists, crossfade al
saltar, carátula grande, Normalize por pista/álbum, pestaña Pitch, botón BPM
Sync. Detalle: `docs/release-notes/v0.3.0.md`.

### v0.4.0
Detalle: `docs/release-notes/v0.4.0.md`.

- **Letras** (botón junto a ⓘ, Alt+L): `.lrc`, SYLT, USLT; LRCLIB solo con
  *Online* activado; clic en una línea = ir a ese momento; barra de desfase;
  *Save .lrc* con confirmación, sin sobrescribir.
- **Tools → Editar etiquetas**: varios archivos o uno (filtro por nombre),
  *Vaciar*, carátula (no cambiar / quitar / imagen), avisos, deshacer.
- **Tools → Convertir formato**: copias FLAC/WAV en `convertido/`, etiquetas y
  carátula, nunca sobrescribe, aviso si el original es con pérdida, deshacer.
- **Gapless** con Mix apagado (Settings → Mix → Mix OFF: Gapless / Short gap).
- Botones **EQ / Playlist / Tools** como iconos.
- Dos instancias abiertas: sin error de los controles multimedia.

### v0.4.1
- **Playlists inteligentes** (Ordenar → Smart playlist): tonalidad que mezcla,
  BPM ±6%, más escuchadas, nunca escuchadas, añadidas en 30 días. Siempre una
  playlist nueva. Contador de reproducciones local.

## Cómo lo probé
Siempre con una copia de la configuración (`XDG_CONFIG_HOME` aparte) y copias
de canciones en una carpeta de pruebas; nunca con tu música ni tu config.

- Letras: `.lrc` de prueba (línea resaltada, clic → salto a 56 s, desfase
  +5,1 s), LRCLIB con Adele (sincronizadas), *Save .lrc* escribió solo en la copia.
- Editor de etiquetas: cambié Álbum y Género en dos copias, comprobé con
  `ffprobe`, Deshacer devolvió los valores originales.
- Conversión: dos MP3 → FLAC; `flac -t` OK, etiquetas copiadas, se reproduce,
  los MP3 originales con el mismo md5 que antes.
- Gapless: seno de 8 s partido en `a.wav` + `b.wav`, grabé la salida:
  8000 ms seguidos sin silencio; con *Short gap* aparecen ~20 ms.
- Smart playlists: con Heaven (9B) sonando, "Key that mixes" creó una lista
  con 8B, 9B y 10B; tras escuchar media canción, "Most played" la incluyó.
- `cargo test --workspace --release` en verde; CI en Linux, Windows y macOS.

## Quedó para después
- Scrobbling (ListenBrainz; Last.fm necesita una API key propia → decisión tuya).
- Lectura de hojas CUE (un archivo con varias pistas).
- Conversión a MP3/OGG: no hay codificador libre en Rust puro; habría que
  depender de un programa externo (ffmpeg/lame). Decisión pendiente.

## Problemas conocidos
- Windows y macOS solo compilados y empaquetados en CI; probados a mano solo en Linux.
- En la conversión desde MP3 la copia puede durar unos milisegundos más
  (relleno del codificador MP3 original).
