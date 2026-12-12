# Revisión: "Organizar" pulsado en Tools (2026-12-12)

**Resultado: no se movió, renombró ni re-etiquetó ningún archivo.**

Cómo se comprobó (solo lectura):
- La carpeta que usaba Tools por defecto era la de "Música" del sistema, que en este PC está configurada como la carpeta personal entera (`XDG_MUSIC_DIR="$HOME/"`). Organizar habría movido cada MP3 a `~/<Artista>/`.
- No existe ninguna carpeta nueva en `~` ni en `~/Music` desde el 10-12 (solo `.ssh`, `.cargo` y similares, de otros programas).
- Ningún archivo `.mp3` de la carpeta personal (fuera de la carpeta de red) tiene fecha de cambio (ctime) posterior al 10-12: un movimiento, cambio de nombre o de etiquetas la habría actualizado.
- Las canciones tienen etiqueta de Artista (p. ej. una de Adele), así que si Organizar hubiera llegado a moverlas existirían esas carpetas: no existen.
- Se ve que Organizar recorrió una carpeta de red montada en la carpeta personal (muy lenta) alrededor de las 21:08: su caché se actualizó a esa hora. Eso es solo lectura. Cualquier archivo de esa carpeta habría ido a una carpeta local `~/<Artista>/`, y no hay ninguna.

No hay nada que deshacer; no se preparó script de reversión.

Arreglos para que no vuelva a pasar (v0.3.0):
- Tools se niega a trabajar en la carpeta personal entera o en la raíz del disco.
- Nada se toca sin vista previa ("Simular") y confirmación; cada cambio queda en un historial con "Deshacer".
- No entra en carpetas ocultas ni sigue enlaces simbólicos.
