//! Convert decoded PCM to the output device format.
//!
//! The cpal stream is opened once at the device mix rate (often 48 kHz on
//! Windows). Files are usually 44.1 kHz. Playing file-rate frames at the
//! device rate makes them fast and sharp. This module remaps channels and
//! resamples so tempo and pitch stay correct.

use rubato::{FftFixedOut, Resampler};

const FFT_CHUNK_OUT: usize = 256;
const FFT_SUB_CHUNKS: usize = 2;

/// Interleaved device-format converter. Identity when rates already match.
pub struct OutputConverter {
    src_rate: u32,
    src_ch: usize,
    dst_rate: u32,
    dst_ch: usize,
    /// Tape-style playback rate (1.0 = normal). Multiplies the source rate
    /// so the resampler plays faster/slower without pitch-shifting.
    rate: f64,
    /// When true the tempo changes but the pitch stays constant
    /// (time-stretch instead of plain resampling).
    pitch_lock: bool,
    /// Transposición en semitonos (−12…+12), independiente de la velocidad.
    semitones: f64,
    /// Calidad del time-stretch (WSOLA).
    quality: StretchQuality,
    kernel: RateKernel,
    /// Time-stretch stage (only used with `pitch_lock`).
    stretcher: Option<TimeStretcher>,
    /// Etapa de velocidad tipo cinta (sin pitch lock): interpolación con
    /// paso variable que se cambia en caliente, sin reconstruir nada.
    varispeed: Varispeed,
    /// Remapped (dst_ch) source waiting to feed the FFT resampler.
    pending: Vec<f32>,
    pending_off: usize,
    leftover: Vec<f32>,
    leftover_off: usize,
    flushed: bool,
}


/// Calidad del time-stretch: segmentos más largos y búsqueda más fina suenan
/// más limpios en música sostenida, a cambio de más CPU y algo de "eco" en
/// golpes secos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StretchQuality {
    Fast,
    #[default]
    Normal,
    High,
}

impl StretchQuality {
    pub fn from_index(i: u8) -> Self {
        match i {
            0 => Self::Fast,
            2 => Self::High,
            _ => Self::Normal,
        }
    }
    pub fn index(self) -> u8 {
        match self {
            Self::Fast => 0,
            Self::Normal => 1,
            Self::High => 2,
        }
    }
    /// (segmento ms, tolerancia ms, paso de búsqueda en frames)
    fn params(self) -> (f64, f64, usize) {
        match self {
            Self::Fast => (0.030, 0.006, 4),
            Self::Normal => (0.040, 0.010, 2),
            Self::High => (0.060, 0.015, 1),
        }
    }
}

/// Transposición permitida (semitonos).
pub const MAX_SEMITONES: f64 = 12.0;

/// Velocidad mínima (0× sería pausa) y máxima de reproducción.
pub const MIN_RATE: f64 = 0.10;
pub const MAX_RATE: f64 = 4.0;

/// Etapa de time-stretch: cambia el tempo manteniendo el tono (WSOLA).
///
/// Se toman segmentos de `frame` muestras de la entrada, separados `rate`
/// veces el salto de salida, y se solapan con ventana de Hann al 50 %. Cada
/// segmento se desplaza hasta ±`tolerance` frames para que encaje en forma de
/// onda con la continuación natural del anterior (evita el "chorus"). El tono
/// no cambia porque las muestras no se re-muestrean, solo se reordenan.
struct TimeStretcher {
    /// Velocidad (1.0 = normal; 2.0 = el doble de rápido).
    rate: f64,
    channels: usize,
    /// Frames por segmento (≈ 40 ms) y salto de salida (mitad).
    frame: usize,
    hop_out: usize,
    tolerance: usize,
    /// Paso de la búsqueda de encaje (1 = cada frame).
    search_step: u64,
    window: Vec<f32>,
    /// Entrada pendiente (intercalada) y su posición absoluta en frames.
    input: Vec<f32>,
    input_start: u64,
    /// Posición nominal (absoluta, en frames) del próximo segmento.
    next_nominal: f64,
    /// Inicio del último segmento elegido.
    prev_start: Option<u64>,
    /// Acumulador del solapamiento (frame * channels).
    ola: Vec<f32>,
}

impl TimeStretcher {
    fn new(rate: f64, channels: usize, sample_rate: u32, quality: StretchQuality) -> Option<Self> {
        let channels = channels.max(1);
        let rate = rate.clamp(MIN_RATE, MAX_RATE);
        let sr = sample_rate.max(8_000) as usize;
        let (seg, tol, search_step) = quality.params();
        let frame = ((sr as f64 * seg) as usize / 2 * 2).max(64);
        let hop_out = frame / 2;
        let tolerance = (sr as f64 * tol) as usize;
        // Hann periódica: con salto frame/2 las ventanas suman exactamente 1.
        let window = (0..frame)
            .map(|i| {
                let x = std::f32::consts::PI * 2.0 * i as f32 / frame as f32;
                0.5 - 0.5 * x.cos()
            })
            .collect();
        Some(Self {
            rate,
            channels,
            frame,
            hop_out,
            tolerance,
            search_step: search_step as u64,
            window,
            input: Vec::new(),
            input_start: 0,
            next_nominal: 0.0,
            prev_start: None,
            ola: vec![0.0; frame * channels],
        })
    }

    /// Frames de origen que faltan (además de los ya pendientes) para poder
    /// producir `out_frames` frames de salida.
    fn src_frames_wanted(&self, out_frames: usize) -> usize {
        if out_frames == 0 {
            return 0;
        }
        let segments = out_frames.div_ceil(self.hop_out).max(1) as f64;
        let hop_in = self.hop_out as f64 * self.rate;
        let last_nominal = self.next_nominal + (segments - 1.0) * hop_in;
        let end_needed =
            last_nominal.ceil() as u64 + self.tolerance as u64 + self.frame as u64;
        let have = self.input_start + self.input_frames() as u64;
        (end_needed.saturating_sub(have) as usize).max(1)
    }

    fn input_frames(&self) -> usize {
        self.input.len() / self.channels
    }

    /// Suma de canales del frame absoluto `abs` (para la correlación).
    fn mono_at(&self, abs: u64) -> f32 {
        let i = (abs - self.input_start) as usize * self.channels;
        self.input[i..i + self.channels].iter().sum()
    }

    /// Elige el inicio del segmento cerca de `nominal` que mejor encaja con la
    /// continuación natural del segmento anterior.
    fn best_start(&self, nominal: u64) -> u64 {
        let Some(prev) = self.prev_start else {
            return nominal;
        };
        let natural = prev + self.hop_out as u64;
        let lo = nominal.saturating_sub(self.tolerance as u64).max(self.input_start);
        let hi = nominal + self.tolerance as u64;
        let len = self.hop_out;
        let mut best = nominal.max(lo);
        let mut best_score = f32::MIN;
        let mut cand = lo;
        while cand <= hi {
            let mut dot = 0.0f32;
            let mut energy = 1e-9f32;
            let mut k = 0;
            while k < len {
                let a = self.mono_at(natural + k as u64);
                let b = self.mono_at(cand + k as u64);
                dot += a * b;
                energy += b * b;
                k += 2;
            }
            let score = dot / energy.sqrt();
            if score > best_score {
                best_score = score;
                best = cand;
            }
            cand += self.search_step;
        }
        best
    }

    /// Procesa el audio pendiente y deja el resultado en `out`.
    fn process(&mut self, src: &[f32], out: &mut Vec<f32>) {
        self.input.extend_from_slice(src);
        let ch = self.channels;
        let hop_in = self.hop_out as f64 * self.rate;
        loop {
            let nominal = self.next_nominal.round() as u64;
            let end_needed = (nominal + self.tolerance as u64 + self.frame as u64)
                .max(self.prev_start.map_or(0, |p| p + self.hop_out as u64 * 2));
            if end_needed > self.input_start + self.input_frames() as u64 {
                break;
            }
            let start = self.best_start(nominal);
            let offset = (start - self.input_start) as usize * ch;
            for i in 0..self.frame {
                let w = self.window[i];
                for c in 0..ch {
                    self.ola[i * ch + c] += self.input[offset + i * ch + c] * w;
                }
            }
            // La primera mitad ya está completa: sale y se desplaza.
            out.extend_from_slice(&self.ola[..self.hop_out * ch]);
            self.ola.copy_within(self.hop_out * ch.., 0);
            let tail = self.ola.len() - self.hop_out * ch;
            self.ola[tail..].fill(0.0);
            self.prev_start = Some(start);
            self.next_nominal += hop_in;
            // Descartar la entrada que ya no se puede volver a usar.
            let keep_from = (self.next_nominal as u64)
                .saturating_sub(self.tolerance as u64)
                .min(start + self.hop_out as u64);
            if keep_from > self.input_start {
                let drop = ((keep_from - self.input_start) as usize).min(self.input_frames());
                self.input.drain(..drop * ch);
                self.input_start += drop as u64;
            }
        }
    }

    /// Origen ya recibido que todavía no salió (frames de origen).
    fn buffered_src(&self) -> f64 {
        (self.input_start + self.input_frames() as u64) as f64 - self.next_nominal
    }

    /// Cambia el tempo en caliente (se aplica desde el próximo segmento).
    fn set_rate(&mut self, rate: f64) {
        self.rate = rate.clamp(MIN_RATE, MAX_RATE);
    }

    fn reset(&mut self) {
        self.input.clear();
        self.input_start = 0;
        self.next_nominal = 0.0;
        self.prev_start = None;
        self.ola.fill(0.0);
    }

}

/// Velocidad tipo cinta: lee la entrada con paso `step` (1.0 = normal) e
/// interpola linealmente. El paso se acerca al objetivo con una rampa de
/// ~30 ms, así los cambios de velocidad no producen saltos ni clics.
struct Varispeed {
    channels: usize,
    step: f64,
    target: f64,
    /// Fracción de la distancia al objetivo que se recorre por frame.
    alpha: f64,
    buf: Vec<f32>,
    /// Posición de lectura (en frames, fraccionaria) dentro de `buf`.
    pos: f64,
}

impl Varispeed {
    fn new(channels: usize, sample_rate: u32, rate: f64) -> Self {
        let rate = rate.clamp(MIN_RATE, MAX_RATE);
        Self {
            channels: channels.max(1),
            step: rate,
            target: rate,
            alpha: 1.0 / (0.03 * sample_rate.max(1) as f64),
            buf: Vec::new(),
            pos: 0.0,
        }
    }

    fn set_target(&mut self, rate: f64) {
        self.target = rate.clamp(MIN_RATE, MAX_RATE);
    }

    fn buffered_frames(&self) -> f64 {
        (self.buf.len() / self.channels) as f64 - self.pos
    }

    /// Frames de origen que faltan para producir `out_frames` frames.
    fn src_frames_wanted(&self, out_frames: usize) -> usize {
        if out_frames == 0 {
            return 0;
        }
        // Con el objetivo: si la rampa aún no llegó, el bucle del motor pide más.
        let need = (out_frames as f64 * self.target).ceil() + 2.0;
        ((need - self.buffered_frames()).ceil().max(1.0)) as usize
    }

    fn process(&mut self, src: &[f32], out: &mut Vec<f32>) {
        let ch = self.channels;
        // A 1.0× exacto (y alineado a frame) es una copia: sin latencia de
        // interpolación, la salida es idéntica a la entrada.
        if self.step == 1.0 && self.target == 1.0 && self.pos == 0.0 {
            if !self.buf.is_empty() {
                out.extend_from_slice(&self.buf);
                self.buf.clear();
            }
            out.extend_from_slice(src);
            return;
        }
        self.buf.extend_from_slice(src);
        let frames = self.buf.len() / ch;
        while self.pos + 1.0 < frames as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            let a = i * ch;
            let b = a + ch;
            for c in 0..ch {
                let x0 = self.buf[a + c];
                let x1 = self.buf[b + c];
                out.push(x0 + (x1 - x0) * f);
            }
            self.step += (self.target - self.step) * self.alpha;
            if (self.step - self.target).abs() < 1e-9 {
                self.step = self.target;
            }
            self.pos += self.step;
        }
        let drop = (self.pos as usize).min(frames.saturating_sub(1));
        if drop > 0 {
            self.buf.drain(..drop * ch);
            self.pos -= drop as f64;
        }
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.pos = 0.0;
        self.step = self.target;
    }
}

enum RateKernel {
    Identity,
    Fft {
        resampler: Box<FftFixedOut<f32>>,
        in_bufs: Vec<Vec<f32>>,
        out_bufs: Vec<Vec<f32>>,
    },
    Linear(LinearState),
}

struct LinearState {
    /// Source frames advanced per destination frame (`src_rate / dst_rate`).
    step: f64,
    frac: f64,
    prev: Vec<f32>,
    have_prev: bool,
}

impl OutputConverter {
    pub fn new() -> Self {
        Self {
            src_rate: 0,
            src_ch: 0,
            dst_rate: 0,
            dst_ch: 0,
            rate: 1.0,
            pitch_lock: false,
            semitones: 0.0,
            quality: StretchQuality::Normal,
            kernel: RateKernel::Identity,
            stretcher: None,
            varispeed: Varispeed::new(1, 44_100, 1.0),
            pending: Vec::new(),
            pending_off: 0,
            leftover: Vec::new(),
            leftover_off: 0,
            flushed: false,
        }
    }

    /// Frecuencia de entrada del kernel. La velocidad la aplican antes
    /// `varispeed` o `stretcher`, así que el kernel (src → dispositivo) no
    /// cambia nunca al mover la velocidad: no hay que reconstruirlo ni vaciar
    /// buffers (eso era lo que cortaba el audio en cada paso de 0.01×).
    fn effective_src_rate(&self) -> u32 {
        self.src_rate.max(1)
    }

    /// Factor de tono de la transposición (2^(st/12)).
    fn pitch_factor(&self) -> f64 {
        2f64.powf(self.semitones / 12.0)
    }

    /// Reparto entre etapas: (tempo del stretcher, paso de la varispeed).
    /// La varispeed cambia tono y tempo a la vez; el stretcher solo tempo.
    /// Velocidad final = tempo × paso; tono final = paso.
    fn stage_rates(&self) -> (Option<f64>, f64) {
        let p = self.pitch_factor();
        let step = if self.pitch_lock { p } else { self.rate * p };
        let needs_stretch = self.pitch_lock || (p - 1.0).abs() > 1e-9;
        (needs_stretch.then(|| self.rate / step), step)
    }

    /// Aplica el reparto de etapas en caliente (crea o quita el stretcher
    /// solo cuando hace falta).
    fn update_stages(&mut self) {
        let (tempo, step) = self.stage_rates();
        match (tempo, self.stretcher.as_mut()) {
            (Some(t), Some(st)) => st.set_rate(t),
            (Some(t), None) => {
                self.stretcher = TimeStretcher::new(t, self.dst_ch.max(1), self.src_rate, self.quality);
            }
            (None, Some(_)) => self.stretcher = None,
            (None, None) => {}
        }
        self.varispeed.set_target(step);
    }

    /// Enable/disable pitch lock (tempo changes, pitch stays constant).
    pub fn set_pitch_lock(&mut self, enabled: bool) -> bool {
        if self.pitch_lock == enabled {
            return self.pitch_lock;
        }
        self.pitch_lock = enabled;
        self.update_stages();
        self.pitch_lock
    }

    /// Transposición en semitonos (−12…+12, pasos libres). No cambia la
    /// velocidad.
    pub fn set_transpose(&mut self, semitones: f64) -> f64 {
        let st = semitones.clamp(-MAX_SEMITONES, MAX_SEMITONES);
        if (self.semitones - st).abs() > 1e-9 {
            self.semitones = st;
            self.update_stages();
        }
        self.semitones
    }

    pub fn transpose(&self) -> f64 {
        self.semitones
    }

    /// Calidad del time-stretch (se aplica rehaciendo el stretcher).
    pub fn set_quality(&mut self, quality: StretchQuality) {
        if self.quality == quality {
            return;
        }
        self.quality = quality;
        if let (Some(t), Some(_)) = (self.stage_rates().0, self.stretcher.as_ref()) {
            self.stretcher = TimeStretcher::new(t, self.dst_ch.max(1), self.src_rate, quality);
        }
    }

    pub fn quality(&self) -> StretchQuality {
        self.quality
    }

    /// Whether pitch lock is enabled.
    pub fn pitch_lock(&self) -> bool {
        self.pitch_lock
    }

    /// Set the playback rate (MIN_RATE..=MAX_RATE). Se aplica en caliente:
    /// sin reconstruir el resampler ni vaciar buffers; el paso de la etapa
    /// de velocidad se acerca al nuevo valor en unos milisegundos.
    pub fn set_rate(&mut self, rate: f64) -> f64 {
        let rate = rate.clamp(MIN_RATE, MAX_RATE);
        if (self.rate - rate).abs() < 1e-6 {
            return self.rate;
        }
        self.rate = rate;
        self.update_stages();
        self.rate
    }

    /// Current playback rate (1.0 = normal).
    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn configure(&mut self, src_rate: u32, src_ch: usize, dst_rate: u32, dst_ch: usize) {
        let src_ch = src_ch.max(1);
        let dst_ch = dst_ch.max(1);
        let src_rate = src_rate.max(1);
        let dst_rate = dst_rate.max(1);
        let same_format = self.src_rate == src_rate
            && self.src_ch == src_ch
            && self.dst_rate == dst_rate
            && self.dst_ch == dst_ch
            && self.src_rate != 0;
        self.src_rate = src_rate;
        self.src_ch = src_ch;
        self.dst_rate = dst_rate;
        self.dst_ch = dst_ch;
        self.reset_buffers();
        // El stretcher depende de la frecuencia de origen (tamaño de segmento).
        let (tempo, step) = self.stage_rates();
        self.stretcher = tempo.and_then(|t| TimeStretcher::new(t, dst_ch, src_rate, self.quality));
        self.varispeed = Varispeed::new(dst_ch, src_rate, step);
        if same_format {
            match &mut self.kernel {
                RateKernel::Identity => {}
                RateKernel::Fft { resampler, .. } => resampler.reset(),
                RateKernel::Linear(state) => state.reset(dst_ch),
            }
            return;
        }
        let eff_src = self.effective_src_rate();
        self.kernel = if eff_src == dst_rate {
            RateKernel::Identity
        } else {
            match FftFixedOut::<f32>::new(
                eff_src as usize,
                dst_rate as usize,
                FFT_CHUNK_OUT,
                FFT_SUB_CHUNKS,
                dst_ch,
            ) {
                Ok(resampler) => {
                    let in_bufs = resampler.input_buffer_allocate(true);
                    let out_bufs = resampler.output_buffer_allocate(true);
                    RateKernel::Fft {
                        resampler: Box::new(resampler),
                        in_bufs,
                        out_bufs,
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        target: "rustamp_audio",
                        error = %err,
                        src_rate,
                        dst_rate,
                        "fft resampler construction failed; using linear interpolation"
                    );
                    RateKernel::Linear(LinearState::new(eff_src, dst_rate, dst_ch))
                }
            }
        };
    }

    pub fn reset(&mut self) {
        self.reset_buffers();
        if let Some(stretcher) = self.stretcher.as_mut() {
            stretcher.reset();
        }
        self.varispeed.reset();
        match &mut self.kernel {
            RateKernel::Identity => {}
            RateKernel::Fft { resampler, .. } => resampler.reset(),
            RateKernel::Linear(state) => state.reset(self.dst_ch),
        }
    }

    pub fn is_drained(&self) -> bool {
        self.available() == 0 && self.pending_frames() == 0 && self.flushed
    }

    /// Frames de origen que ya entraron pero todavía no han sonado (lo que
    /// hay en cola en cada etapa, pasado a frames de origen). Sirve para
    /// saber qué parte de la pista se oye en este momento (modo DJ).
    pub fn buffered_src_frames(&self) -> f64 {
        let (tempo, step) = self.stage_rates();
        let tempo = tempo.unwrap_or(1.0);
        let dst_ch = self.dst_ch.max(1);
        let k = self.effective_src_rate() as f64 / self.dst_rate.max(1) as f64;
        let left = (self.available() / dst_ch) as f64;
        let delay = match &self.kernel {
            RateKernel::Fft { resampler, .. } => resampler.output_delay() as f64,
            _ => 0.0,
        };
        let post_vs = (left + delay) * k + self.pending_frames() as f64;
        let post_stretch = post_vs * step + self.varispeed.buffered_frames();
        post_stretch * tempo + self.stretcher.as_ref().map_or(0.0, |s| s.buffered_src())
    }

    /// Frames de origen por frame de salida (velocidad × frecuencias).
    pub fn src_per_out(&self) -> f64 {
        self.rate * self.effective_src_rate() as f64 / self.dst_rate.max(1) as f64
    }

    pub fn available(&self) -> usize {
        self.leftover.len().saturating_sub(self.leftover_off)
    }

    /// Source frames to pull so we can produce `out_frames_needed` device frames.
    pub fn src_frames_wanted(&self, out_frames_needed: usize) -> usize {
        if out_frames_needed == 0 {
            return 0;
        }
        // Primero lo que pide el kernel (a la frecuencia de origen) y luego
        // cuánto origen necesita la etapa de velocidad para producirlo.
        let kernel_want = self.kernel_frames_wanted(out_frames_needed);
        let vs_want = self.varispeed.src_frames_wanted(kernel_want);
        match self.stretcher.as_ref() {
            // Ya descuenta lo que el stretcher tiene pendiente.
            Some(stretcher) => stretcher.src_frames_wanted(vs_want),
            None => vs_want,
        }
    }

    /// Frames (a la frecuencia de origen, tras la etapa de velocidad) que el
    /// kernel necesita para producir `out_frames_needed` frames de salida.
    fn kernel_frames_wanted(&self, out_frames_needed: usize) -> usize {
        match &self.kernel {
            RateKernel::Identity => out_frames_needed,
            RateKernel::Fft { resampler, .. } => resampler
                .input_frames_next()
                .saturating_sub(self.pending_frames())
                .max(1),
            RateKernel::Linear(_) => {
                let src =
                    (out_frames_needed as f64 * self.effective_src_rate() as f64 / self.dst_rate as f64)
                        .ceil() as usize;
                src.saturating_sub(self.pending_frames()).max(1)
            }
        }
    }

    /// `src` is interleaved at the file channel count.
    pub fn push_src(&mut self, src: &[f32]) {
        if src.is_empty() || self.src_ch == 0 || self.dst_ch == 0 {
            return;
        }
        self.flushed = false;
        let remapped = remap_channels(src, self.src_ch, self.dst_ch);

        // Con pitch bloqueado el tiempo se estira antes de convertir:
        // el stretcher devuelve audio a la frecuencia virtual y el kernel
        // de abajo lo lleva a la del dispositivo.
        // Etapa de velocidad, siempre activa (a 1.0× es transparente) para que
        // pasar por 1.00× no cambie de camino ni pierda lo que hay en curso.
        // Stretcher (si hace falta: pitch fijo o transposición) y luego la
        // varispeed (a 1.0× es una copia).
        let stretched = match self.stretcher.as_mut() {
            Some(stretcher) => {
                let mut out = Vec::with_capacity(remapped.len());
                stretcher.process(&remapped, &mut out);
                out
            }
            None => remapped,
        };
        let remapped = {
            let mut out = Vec::with_capacity(stretched.len() + 16);
            self.varispeed.process(&stretched, &mut out);
            out
        };

        match &mut self.kernel {
            RateKernel::Identity => {
                self.leftover.extend_from_slice(&remapped);
            }
            RateKernel::Linear(state) => {
                state.push(&remapped, self.dst_ch, &mut self.leftover);
            }
            RateKernel::Fft { .. } => {
                self.pending.extend_from_slice(&remapped);
                self.process_fft();
            }
        }
    }

    pub fn flush(&mut self) {
        if self.flushed {
            return;
        }
        self.flushed = true;
        let dst_ch = self.dst_ch;
        match &mut self.kernel {
            RateKernel::Identity => {}
            RateKernel::Linear(state) => state.flush(dst_ch, &mut self.leftover),
            RateKernel::Fft { .. } => self.flush_fft(),
        }
    }

    fn flush_fft(&mut self) {
        self.process_fft();
        let dst_ch = self.dst_ch.max(1);
        let remain = self.pending_frames();
        let RateKernel::Fft {
            resampler,
            in_bufs,
            out_bufs,
        } = &mut self.kernel
        else {
            return;
        };
        if remain > 0 {
            deinterleave_into(&self.pending[self.pending_off..], dst_ch, in_bufs);
            if let Ok((_, n_out)) =
                resampler.process_partial_into_buffer(Some(in_bufs), out_bufs, None)
            {
                interleave_from(out_bufs, dst_ch, n_out, &mut self.leftover);
            }
        }
        if let Ok((_, n_out)) =
            resampler.process_partial_into_buffer(None::<&[Vec<f32>]>, out_bufs, None)
        {
            interleave_from(out_bufs, dst_ch, n_out, &mut self.leftover);
        }
        self.pending.clear();
        self.pending_off = 0;
    }

    pub fn take(&mut self, sample_count: usize) -> Vec<f32> {
        let avail = self.available();
        let n = avail.min(sample_count);
        let start = self.leftover_off;
        let out = self.leftover[start..start + n].to_vec();
        self.leftover_off += n;
        if self.leftover_off > 0 && self.leftover_off >= self.leftover.len() / 2 {
            self.leftover.drain(..self.leftover_off);
            self.leftover_off = 0;
        }
        out
    }

    fn reset_buffers(&mut self) {
        self.pending.clear();
        self.pending_off = 0;
        self.leftover.clear();
        self.leftover_off = 0;
        self.flushed = true;
    }

    fn pending_frames(&self) -> usize {
        self.pending.len().saturating_sub(self.pending_off) / self.dst_ch.max(1)
    }

    fn process_fft(&mut self) {
        let dst_ch = self.dst_ch.max(1);
        loop {
            let need = match &self.kernel {
                RateKernel::Fft { resampler, .. } => resampler.input_frames_next(),
                _ => return,
            };
            if need == 0 {
                break;
            }
            let have = self.pending.len().saturating_sub(self.pending_off) / dst_ch;
            if have < need {
                break;
            }
            let start = self.pending_off;
            let end = start + need * dst_ch;
            let RateKernel::Fft {
                resampler,
                in_bufs,
                out_bufs,
            } = &mut self.kernel
            else {
                return;
            };
            deinterleave_into(&self.pending[start..end], dst_ch, in_bufs);
            match resampler.process_into_buffer(in_bufs, out_bufs, None) {
                Ok((_, n_out)) => {
                    interleave_from(out_bufs, dst_ch, n_out, &mut self.leftover);
                }
                Err(_) => break,
            }
            self.pending_off = end;
            if self.pending_off > 0 && self.pending_off >= self.pending.len() / 2 {
                self.pending.drain(..self.pending_off);
                self.pending_off = 0;
            }
        }
    }
}

impl LinearState {
    fn new(src_rate: u32, dst_rate: u32, channels: usize) -> Self {
        Self {
            step: src_rate as f64 / dst_rate.max(1) as f64,
            frac: 0.0,
            prev: vec![0.0; channels],
            have_prev: false,
        }
    }

    fn reset(&mut self, channels: usize) {
        self.frac = 0.0;
        self.prev.clear();
        self.prev.resize(channels, 0.0);
        self.have_prev = false;
    }

    fn push(&mut self, remapped: &[f32], channels: usize, leftover: &mut Vec<f32>) {
        if channels == 0 {
            return;
        }
        for frame in remapped.chunks_exact(channels) {
            if !self.have_prev {
                self.prev.copy_from_slice(frame);
                self.have_prev = true;
                continue;
            }
            while self.frac < 1.0 {
                let t = self.frac as f32;
                for (prev, sample) in self.prev.iter().zip(frame.iter()) {
                    leftover.push(prev + (*sample - prev) * t);
                }
                self.frac += self.step;
            }
            self.frac -= 1.0;
            self.prev.copy_from_slice(frame);
        }
    }

    fn flush(&mut self, channels: usize, leftover: &mut Vec<f32>) {
        if !self.have_prev || channels == 0 {
            return;
        }
        // Hold the last source frame for any leftover fractional output.
        while self.frac < 1.0 {
            leftover.extend_from_slice(&self.prev);
            self.frac += self.step;
            if self.step <= 0.0 {
                break;
            }
        }
        self.frac = 0.0;
    }
}

/// Remap interleaved frames from `src_ch` to `dst_ch`.
pub fn remap_channels(input: &[f32], src_ch: usize, dst_ch: usize) -> Vec<f32> {
    let src_ch = src_ch.max(1);
    let dst_ch = dst_ch.max(1);
    if src_ch == dst_ch {
        return input.to_vec();
    }
    let frames = input.len() / src_ch;
    let mut out = vec![0.0f32; frames * dst_ch];
    for i in 0..frames {
        if src_ch == 1 {
            let s = input[i];
            out[i * dst_ch] = s;
            if dst_ch > 1 {
                out[i * dst_ch + 1] = s;
            }
        } else if dst_ch == 1 {
            // Fold L/R; extra channels are ignored.
            let l = input[i * src_ch];
            let r = input[i * src_ch + 1];
            out[i] = 0.5 * (l + r);
        } else {
            let n = src_ch.min(dst_ch);
            for c in 0..n {
                out[i * dst_ch + c] = input[i * src_ch + c];
            }
        }
    }
    out
}

fn deinterleave_into(interleaved: &[f32], channels: usize, planar: &mut [Vec<f32>]) {
    let frames = interleaved.len() / channels.max(1);
    for (c, buf) in planar.iter_mut().enumerate().take(channels) {
        buf.resize(frames, 0.0);
        for i in 0..frames {
            buf[i] = interleaved[i * channels + c];
        }
    }
}

fn interleave_from(planar: &[Vec<f32>], channels: usize, frames: usize, out: &mut Vec<f32>) {
    out.reserve(frames * channels);
    for i in 0..frames {
        for c in 0..channels {
            let s = planar
                .get(c)
                .and_then(|ch| ch.get(i))
                .copied()
                .unwrap_or(0.0);
            out.push(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frames: usize, rate: u32, freq: f32) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                let t = i as f32 / rate as f32;
                (t * freq * 2.0 * std::f32::consts::PI).sin()
            })
            .collect()
    }

    fn convert_all(
        src: &[f32],
        src_rate: u32,
        src_ch: usize,
        dst_rate: u32,
        dst_ch: usize,
    ) -> Vec<f32> {
        let mut c = OutputConverter::new();
        c.configure(src_rate, src_ch, dst_rate, dst_ch);
        c.push_src(src);
        c.flush();
        c.take(c.available())
    }

    #[test]
    fn mono_to_stereo_duplicates_not_double_speed() {
        let src = vec![0.1, 0.2, 0.3, 0.4];
        let out = remap_channels(&src, 1, 2);
        assert_eq!(out.len(), 8);
        assert_eq!(out, vec![0.1, 0.1, 0.2, 0.2, 0.3, 0.3, 0.4, 0.4]);
    }

    #[test]
    fn stereo_to_mono_averages() {
        let src = vec![0.0, 1.0, 0.5, 0.5];
        let out = remap_channels(&src, 2, 1);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!((out[1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn stereo_identity_passthrough() {
        let src = vec![0.1, -0.2, 0.3, -0.4];
        assert_eq!(remap_channels(&src, 2, 2), src);
    }

    #[test]
    fn same_rate_same_channels_preserves_samples() {
        let src = sine(1024, 44100, 440.0);
        let stereo: Vec<f32> = src.iter().flat_map(|s| [*s, *s]).collect();
        let out = convert_all(&stereo, 44100, 2, 44100, 2);
        assert_eq!(out, stereo);
    }

    #[test]
    fn resample_44100_to_48000_keeps_duration() {
        let src = sine(44100, 44100, 440.0);
        let out = convert_all(&src, 44100, 1, 48000, 1);
        let out_frames = out.len();
        let duration_in = 1.0f64;
        let duration_out = out_frames as f64 / 48000.0;
        assert!(
            (duration_out - duration_in).abs() < 0.03,
            "duration_out={duration_out} frames={out_frames}"
        );
        // Naive dump of 44100 samples into a 48 kHz stream would be ~0.919 s.
        assert!(duration_out > 0.97, "played too fast: {duration_out}");
    }

    #[test]
    fn mono_44100_to_stereo_48000_is_not_double_speed() {
        let src = sine(44100, 44100, 440.0);
        let out = convert_all(&src, 44100, 1, 48000, 2);
        let frames = out.len() / 2;
        let duration_out = frames as f64 / 48000.0;
        assert!(
            (duration_out - 1.0).abs() < 0.03,
            "duration_out={duration_out} frames={frames}"
        );
        // Upmix must duplicate, not interleave consecutive mono samples as L/R.
        let mut same = 0usize;
        for frame in out.chunks_exact(2).take(1000) {
            if (frame[0] - frame[1]).abs() < 1e-6 {
                same += 1;
            }
        }
        assert!(same > 900, "left/right should match after mono upmix");
    }

    #[test]
    fn linear_fallback_keeps_duration() {
        let src = sine(8000, 8000, 440.0);
        let mut state = LinearState::new(8000, 16000, 1);
        let mut leftover = Vec::new();
        state.push(&src, 1, &mut leftover);
        state.flush(1, &mut leftover);
        let duration_out = leftover.len() as f64 / 16000.0;
        assert!(
            (duration_out - 1.0).abs() < 0.01,
            "duration_out={duration_out}"
        );
    }

    #[test]
    fn streaming_pull_matches_batch_duration() {
        let src = sine(44100, 44100, 220.0);
        let mut c = OutputConverter::new();
        c.configure(44100, 1, 48000, 2);
        let mut produced = 0usize;
        let mut off = 0usize;
        while off < src.len() {
            let want = c.src_frames_wanted(256);
            let end = (off + want).min(src.len());
            c.push_src(&src[off..end]);
            off = end;
            produced += c.take(c.available()).len();
        }
        c.flush();
        produced += c.take(c.available()).len();
        let frames = produced / 2;
        let duration_out = frames as f64 / 48000.0;
        assert!(
            (duration_out - 1.0).abs() < 0.03,
            "duration_out={duration_out} frames={frames}"
        );
    }

    #[test]
    fn reset_clears_leftover() {
        let src = sine(2048, 44100, 440.0);
        let mut c = OutputConverter::new();
        c.configure(44100, 1, 48000, 1);
        c.push_src(&src);
        assert!(c.available() > 0);
        c.reset();
        assert_eq!(c.available(), 0);
        assert!(c.is_drained());
    }

    #[test]
    fn configure_same_format_drops_previous_track() {
        let src = sine(2048, 44100, 440.0);
        let mut c = OutputConverter::new();
        c.configure(44100, 1, 48000, 1);
        c.push_src(&src);
        assert!(c.available() > 0);
        c.configure(44100, 1, 48000, 1);
        assert_eq!(c.available(), 0);
    }

    /// Frecuencia por cruces por cero (solo el tramo central, mono).
    fn freq_of(mono: &[f32], rate: u32) -> f64 {
        let a = mono.len() / 4;
        let b = mono.len() * 3 / 4;
        let part = &mono[a..b];
        let mut crossings = Vec::new();
        for i in 1..part.len() {
            if part[i - 1] < 0.0 && part[i] >= 0.0 {
                let f = part[i - 1] / (part[i - 1] - part[i]);
                crossings.push(i as f64 - 1.0 + f as f64);
            }
        }
        let n = crossings.len() - 1;
        n as f64 * rate as f64 / (crossings[n] - crossings[0])
    }

    /// Pasa el tono por el conversor en trozos (como el motor).
    fn run(rate: f64, lock: bool, semis: f64, q: StretchQuality) -> (Vec<f32>, usize) {
        let sr = 44_100;
        let src = sine(sr as usize * 4, sr, 440.0);
        let mut c = OutputConverter::new();
        c.set_quality(q);
        c.set_rate(rate);
        c.set_pitch_lock(lock);
        c.set_transpose(semis);
        c.configure(sr, 1, sr, 1);
        let mut out = Vec::new();
        for chunk in src.chunks(1024) {
            c.push_src(chunk);
            out.extend(c.take(c.available()));
        }
        c.flush();
        out.extend(c.take(c.available()));
        (out, src.len())
    }

    fn check(rate: f64, lock: bool, semis: f64, q: StretchQuality, want_hz: f64, want_len: f64) {
        let (out, n) = run(rate, lock, semis, q);
        let hz = freq_of(&out, 44_100);
        let len = out.len() as f64 / n as f64;
        assert!((hz - want_hz).abs() / want_hz < 0.01, "rate {rate} lock {lock} st {semis} {q:?}: {hz:.1} Hz, quería {want_hz}");
        assert!((len - want_len).abs() < 0.03, "rate {rate} lock {lock} st {semis}: largo {len:.3}, quería {want_len:.3}");
    }

    #[test]
    fn pitch_lock_keeps_tone_at_08_and_125() {
        for q in [StretchQuality::Fast, StretchQuality::Normal, StretchQuality::High] {
            check(0.8, true, 0.0, q, 440.0, 1.0 / 0.8);
            check(1.25, true, 0.0, q, 440.0, 1.0 / 1.25);
        }
    }

    #[test]
    fn without_lock_speed_changes_tone() {
        check(1.25, false, 0.0, StretchQuality::Normal, 550.0, 0.8);
        check(0.8, false, 0.0, StretchQuality::Normal, 352.0, 1.25);
    }

    #[test]
    fn transpose_octave_doubles_frequency_same_length() {
        check(1.0, false, 12.0, StretchQuality::Normal, 880.0, 1.0);
        check(1.0, true, 12.0, StretchQuality::Normal, 880.0, 1.0);
        check(1.0, true, -12.0, StretchQuality::Normal, 220.0, 1.0);
        // Velocidad y transposición son independientes.
        check(1.25, true, 12.0, StretchQuality::Normal, 880.0, 0.8);
        // Sin pitch fijo: tono = velocidad × transposición.
        check(1.25, false, -12.0, StretchQuality::Normal, 275.0, 0.8);
    }

    #[test]
    fn toggling_lock_mid_stream_keeps_going() {
        let sr = 44_100;
        let src = sine(sr as usize * 2, sr, 440.0);
        let mut c = OutputConverter::new();
        c.set_rate(1.25);
        c.configure(sr, 1, sr, 1);
        let mut out = Vec::new();
        for (i, chunk) in src.chunks(1024).enumerate() {
            if i == 40 {
                c.set_pitch_lock(true);
            }
            c.push_src(chunk);
            out.extend(c.take(c.available()));
        }
        // Tras activar el pitch fijo, el tono vuelve a 440 Hz.
        let tail = &out[out.len() / 2..];
        let hz = freq_of(tail, sr);
        assert!((hz - 440.0).abs() < 5.0, "{hz}");
    }
}
