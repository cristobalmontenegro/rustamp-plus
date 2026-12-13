# Cambios

Las notas completas de cada versión están en `docs/release-notes/`.

## 0.6.0 — 2026-12-13

- Modo DJ: mezclas con los beats alineados (tempo igualado, entrada en un
  tiempo fuerte, 4/8/16/32 compases, intercambio de graves). Ventana DJ con
  forma de onda y compases para elegir dónde entra la siguiente pista y
  dónde empieza la mezcla. Si la rejilla no es fiable, mezcla normal.
- Arreglado: con aleatorio activo la música se paraba ~30 s antes del final
  de la última pista del orden (se preparaba una mezcla sin pista siguiente).
  Aleatorio ahora empieza por la pista elegida y recorre toda la lista.
- Arreglado: al reanudar con Play ya no vuelve a empezar la pista.
- Limitador de picos (−1 dBFS) en la salida: antes una mezcla de dos pistas
  fuertes recortaba (distorsión). Los cambios de normalización entre pistas
  son graduales.
- Saltos de posición exactos (antes podían caer unos ms antes).

## 0.5.2 — 2026-12-13

- Playlists inteligentes: arreglado que la regla quedara vacía (el ejemplo
  gris parecía un valor). Reglas con valor inicial, barra para números,
  listas para campo/condición/tonalidad, sugerencias de género y artista,
  vista previa en vivo con "X de N" y tabla de pistas, "Analizar ahora", y
  la playlist guardada se abre en la ventana Playlist.

## 0.5.1 — 2026-12-13

- Primera versión publicada de la serie 0.5 (0.5.0 no se publicó): incluye
  todo lo de abajo.
- Repositorio público. Licencias revisadas (docs/LICENCIAS.md); el código
  fuente de LAME va adjunto a cada release.

## 0.5.0 — 2026-12-12 (no publicada)

- Tools → Convertir: también MP3 (LAME), Ogg Vorbis y Opus, con calidades;
  incluidos en el programa, sin instalar nada.
- Formatos nuevos: Opus, WavPack, APE (WMA con ffmpeg si está instalado) y
  hojas CUE (cada pista de la hoja es una entrada, corte exacto).
- Playlists inteligentes con reglas propias (Tools → Playlists inteligentes),
  vista previa y actualización automática.
- Scrobbling a ListenBrainz y Last.fm, apagado por defecto (Settings → Scrobble).
- Settings → Lyrics: guardar .lrc automáticamente; Analyze también busca letras.
- MusicBrainz: sin errores 503 (ritmo de 1 consulta/s, reintentos y pausa).
- Track Info: la valoración (POPM) se ve como estrellas; nombres legibles.
- Licencias listas para publicar: textos completos en cada paquete y en
  Settings → Appearance → About & licenses (`rustamp --licenses`), código
  fuente de LAME en cada release, se puede compilar sin LAME, cargo-deny en
  el CI. Detalle en docs/LICENCIAS.md.

## 0.4.1 — 2026-12-12

- Playlists inteligentes (Ordenar → Smart playlist): tonalidad que mezcla con
  la actual, BPM ±6%, más escuchadas, nunca escuchadas, añadidas en 30 días.
  Siempre crean una playlist nueva.
- Contador de reproducciones local (mitad de la pista o 4 minutos).

## 0.4.0 — 2026-12-12

- Ventana de letras sincronizadas (.lrc, SYLT, USLT; LRCLIB opcional), clic
  para ir a la línea, desfase por pista, guardar .lrc con confirmación.
- Tools → Editar etiquetas: varios archivos o uno (filtro), Vaciar, carátula,
  avisos al reemplazar o borrar, vista previa y deshacer.
- Tools → Convertir formato: copias FLAC/WAV en `convertido/`, etiquetas y
  carátula incluidas, nunca sobrescribe, deshacer.
- Gapless: sin mezcla, la siguiente pista empieza sin silencio (Settings → Mix).
- Botones EQ, Playlist y Tools como iconos en la ventana principal.
- Dos instancias abiertas ya no fallan con los controles multimedia.

## 0.3.0 — 2026-12-12

- Tools: panel nuevo con simular → confirmar → aplicar, historial y deshacer;
  duplicados con escucha y elección de la copia a conservar. CLI simula por defecto.
- Ordenar playlist (título, artista, BPM, duración, tonalidad, archivo), guardar
  con el mismo nombre, deshacer orden, guardar como.
- Crossfade en Siguiente/Anterior/doble clic; Anterior directo con Mix.
- Carátula en grande con doble clic.
- Normalize por pista o álbum, etiquetas ReplayGain/R128, tope −1 dBTP.
- Settings → Pitch: pitch fijo, transponer ±12 semitonos, calidad.
- Botón BPM Sync (metrónomo) en la ventana principal.
- Doble clic en las barras: valor por defecto.

## 0.2.1 — 2026-12-12

- Barras para Normalize (-30 a -5 LUFS) y BPM Sync (40-240 BPM, medio/doble tiempo).
- Track Info: créditos de etiquetas, MusicBrainz y Wikipedia (opcional); Show in folder.
- Renombrar playlists; duración en cada fila.
- Paneles que suben con la ventana principal; botones que se repintan al instante.
- Botón Settings como toggle; iconos nuevos de Repeat; cursor y repintado al redimensionar.
- Icono del archivo del programa en el gestor de archivos (Linux).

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
