# Licencias de RustAMP+

Revisión para publicar el repositorio y los binarios (2026-12-12). La lista
completa, crate por crate y con el texto de cada licencia, está en
[THIRD-PARTY-LICENSES.txt](../THIRD-PARTY-LICENSES.txt) (624 crates). Este
documento resume qué hay, qué pide cada licencia y cómo se cumple.

## Nuestro código

- **MIT OR Apache-2.0**, a elección de quien lo use, igual que RustAMP de
  oofz, del que es fork. Textos: `LICENSE-MIT`, `LICENSE-APACHE` (los
  originales, sin cambios). La atribución al proyecto original está en `NOTICE`.
- Iconos (SVG en `crates/rustamp-skin/assets/icons`), icono de la app, temas
  (Dark Studio, Dark Studio Pixel, RUSTAMP Classic) y presets de ecualizador:
  propios del proyecto, misma licencia.

## Cómo se controla

| Qué | Dónde |
|---|---|
| Licencias permitidas; GPL/AGPL y cualquier otra rechazadas | `deny.toml` (cargo-deny), job *Licencias* del CI |
| Única excepción: LGPL para LAME | `deny.toml`, `exceptions` |
| THIRD-PARTY-LICENSES.txt al día con `Cargo.lock` | `scripts/third_party.py --check` en el CI |
| El programa también compila sin LAME | CI: `cargo check -p rustamp-app --no-default-features` |
| Textos de licencia en cada paquete | workflow *Release* (tar.gz, AppImage, zip, instalador, .app) |
| Dentro del programa | Settings → Appearance → **About & licenses**, o `rustamp --licenses` |

Licencias permitidas: MIT, Apache-2.0 (también con LLVM-exception),
BSD-2-Clause, BSD-3-Clause, ISC, Zlib, BSL-1.0, Unicode-3.0, Unlicense, 0BSD,
MPL-2.0, CDLA-Permissive-2.0. Para la fuente, OFL-1.1.

## Resultado por grupo

| Dependencia | Licencia | Qué pide | Cómo cumplimos |
|---|---|---|---|
| ~560 crates (winit, cpal, image, reqwest, rustls, serde, lofty, rustfft, flacenc, hound…) | MIT y/o Apache-2.0, BSD, ISC, Zlib, BSL-1.0, Unicode-3.0 | Incluir el aviso de copyright y el texto de la licencia | Texto completo de cada crate en THIRD-PARTY-LICENSES.txt, dentro de cada paquete y del programa |
| symphonia y sus códecs (16 crates), option-ext | MPL-2.0 | Copyleft por archivo: si se modifican sus archivos, publicar esos cambios; avisar dónde está el código | Se usan sin modificar; enlace al código y texto MPL en THIRD-PARTY y `LICENSES/MPL-2.0.txt` |
| webpki-roots | CDLA-Permissive-2.0 | Incluir el texto | `LICENSES/CDLA-Permissive-2.0.txt` y THIRD-PARTY |
| r-efi | MIT OR Apache-2.0 OR LGPL-2.1+ | Elegir una | Elegimos MIT/Apache (además no entra en el ejecutable de escritorio) |
| rusty-chromaprint | MIT | Aviso y texto | Es un port de Chromaprint, que es MIT desde la versión 1.4 (la parte LGPL de Chromaprint era el remuestreo de FFmpeg, que no se porta). Sin conflicto |
| ape-decoder | MIT OR Apache-2.0 | Aviso y texto | Basado en el SDK de Monkey's Audio, BSD-3-Clause desde 2023: atribución en `NOTICE` |
| wavicle | MIT OR Apache-2.0 | Aviso y texto | Partes derivadas de WavPack (BSD-3-Clause): atribución en `NOTICE` |
| opus-decoder, opus-rs | MIT/Apache, BSD-3-Clause | Aviso y texto | Ports de libopus (BSD-3-Clause): atribución en `NOTICE` |
| aotuv_lancer_vorbis_sys, ogg_next_sys, vorbis_rs, ogg | BSD-3-Clause | Aviso y texto (también de libvorbis/libogg en C que traen dentro) | Los `COPYING` de libvorbis y libogg van en THIRD-PARTY |
| ebur128 | MIT | Aviso y texto | Port de libebur128 (MIT) |
| **LAME** (mp3lame-sys, mp3lame-encoder) | **LGPL** (LAME: LGPL-2.0+; crates: LGPL-3.0) | Ver la sección LAME | Ver la sección LAME |
| Silkscreen (fuente) | OFL-1.1 | Incluir copyright y licencia; no venderla sola | `LICENSES/OFL-1.1.txt` (antes solo había un resumen: ahora va el texto completo) |
| libxdo (solo dentro del AppImage) | BSD-3-Clause | Aviso y texto | `usr/share/doc/libxdo3/copyright` dentro del AppImage; mención en `NOTICE` |
| ffmpeg (WMA) | LGPL/GPL | — | **No se distribuye.** Solo se usa si el usuario ya lo tiene instalado, como programa aparte |
| spotdl (descargas) | MIT | — | No se distribuye; programa aparte opcional |
| Herramientas de empaquetado (appimagetool, Inno Setup) | MIT / licencia de Inno Setup | Permiten distribuir lo que generan | Nada que incluir |

## LAME (codificador MP3)

**Qué es.** LAME es la única pieza con licencia copyleft "fuerte" en el
programa. La LGPL permite usarla desde un programa con otra licencia (el
nuestro, MIT/Apache) siempre que quien recibe el binario pueda **obtener el
código de LAME y reemplazarlo por una versión modificada**.

**Cómo lo cumplimos** (LGPL-2.1 §6 / LGPL-3.0 §4):

1. **Aviso**: `NOTICE`, THIRD-PARTY-LICENSES.txt y la ventana *About &
   licenses* dicen que el programa usa LAME bajo LGPL, con los textos
   completos (`LICENSES/LGPL-2.0.txt`, `LGPL-3.0.txt`, `GPL-3.0.txt`).
2. **Código de LAME**: cada release publica
   `LAME-source-mp3lame-sys-<versión>.tar.gz`, el código exacto que se
   compiló, con su suma SHA-256. También está en crates.io (mp3lame-sys).
3. **Poder reemplazarlo**: RustAMP+ es de código abierto, así que cualquiera
   puede recompilarlo con su propia versión de LAME:
   ```bash
   # 1. Código de RustAMP+ (repositorio o "Source code" del release)
   # 2. Descomprimir LAME-source-mp3lame-sys-0.2.0.tar.gz junto a él y modificarlo
   # 3. En el Cargo.toml de la raíz:
   #      [patch.crates-io]
   #      mp3lame-sys = { path = "../mp3lame-sys-0.2.0" }
   cargo build --release -p rustamp-app
   ```
4. **Sin LAME**: `cargo build --release -p rustamp-app --no-default-features`
   produce un RustAMP+ sin MP3 en Tools → Convertir (todo lo demás igual,
   incluso reproducir MP3, que usa symphonia).
5. No se restringe la ingeniería inversa ni la modificación (nuestra licencia
   es MIT/Apache).

**Por qué enlazado estático y no una biblioteca aparte (.dll/.so/.dylib).**
La LGPL acepta las dos formas; con el código abierto, la estática se cumple
con los puntos de arriba. Separarla en una biblioteca dinámica obligaría a
compilar y empaquetar LAME a mano en Windows, macOS (universal) y Linux, y
cargarla en tiempo de ejecución; sin poder ejecutar el CI de release (bloqueado
ahora por la facturación de GitHub Actions) no se puede probar en Windows ni
macOS, y un paquete roto es peor que una solución correcta y probada. Si más
adelante se prefiere, se puede pasar a dinámica sin cambiar nada para el usuario.

Las patentes del MP3 expiraron en 2017: codificar MP3 no requiere licencia.

## Marcas

- Ni el programa, ni los paquetes, ni los temas incluyen el nombre, logotipos,
  skins ni otros recursos de Winamp. El acceso directo de Linux ya no usa
  "winamp" como palabra clave de búsqueda.
- En la documentación, cualquier mención a otros reproductores es solo
  descriptiva ("al estilo de los reproductores clásicos").
- El nombre "RustAMP" viene del proyecto original de oofz (atribución en `NOTICE`).

## Para mantenerlo así

- Al agregar una dependencia: `cargo deny check licenses` (lo hace el CI) y
  `python3 scripts/third_party.py` para regenerar THIRD-PARTY-LICENSES.txt
  (el CI falla si quedó viejo).
- Nunca empaquetar ffmpeg ni ningún binario GPL.
- Recursos gráficos o fuentes nuevos: solo propios o con licencia libre, con
  su texto en `LICENSES/`.
