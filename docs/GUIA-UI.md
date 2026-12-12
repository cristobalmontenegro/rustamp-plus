# Guía de interfaz de RustAMP+

Regla del usuario (2026-12-12): *"si necesita escalas piensa usar barra como en las otras funciones, debemos dejar las cosas homogéneas"*.

- **Valores numéricos con rango** (volumen, crossfade, LUFS, BPM, semitonos, desfase de letras, calidad de conversión en kbps…): siempre la misma **barra** que el volumen. Se arrastra, se hace clic, se mueve con la rueda; doble clic vuelve al valor por defecto; muestra el valor con su unidad.
- **Elecciones de 2 a 4 opciones** (Pista/Álbum, Rápida/Normal/Alta…): un **selector segmentado**, igual en todas partes.
- **Encendido/apagado**: el mismo **interruptor** ON/OFF en todas partes.
- **Acciones que tocan archivos** (Tools): elegir → vista previa (simular, nada se toca) → confirmar → ver el avance paso a paso → resumen con **Deshacer**. Siempre explicar qué hace y qué NO hace, y avisar de conflictos.
- Todo lo que use internet es opcional y se puede apagar.

## Auditoría 0.3.0

- Settings (Mix, Normalize, BPM Sync, Pitch): barra + doble clic = valor por
  defecto + rueda; ON/OFF con el mismo interruptor; selector segmentado para
  Modo (Track/Album) y Calidad (Fast/Normal/High).
- EQ (bandas y preamp) y balance: doble clic vuelve a 0 / centro.
- Volumen y posición: sin reinicio con doble clic (a propósito: un doble clic
  accidental no debe subir el volumen).
- Velocidad en la ventana principal: − / + con el valor en medio (clic
  derecho = 1.00×). No hay sitio para una barra; queda así.
- Ventana "Playback Speed" (botones 0.50×…2.00×): no tiene acceso desde la
  interfaz actual; pendiente pasarla a barra si se vuelve a usar.
