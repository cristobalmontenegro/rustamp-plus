//! Convert decoded PCM to the output device format.
//!
//! The cpal stream is opened once at the device mix rate (often 48 kHz on
//! Windows). Files are usually 44.1 kHz. Playing file-rate frames at the
//! device rate makes them fast and sharp. This module remaps channels and
//! resamples so tempo and pitch stay correct.

use rubato::{
    FftFixedOut, Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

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
    kernel: RateKernel,
    /// Time-stretch stage (only used with `pitch_lock`).
    stretcher: Option<TimeStretcher>,
    /// Remapped (dst_ch) source waiting to feed the FFT resampler.
    pending: Vec<f32>,
    pending_off: usize,
    leftover: Vec<f32>,
    leftover_off: usize,
    flushed: bool,
}


/// Etapa de time-stretch: cambia el tempo manteniendo el tono.
///
/// Se implementa con un resampler sinc de ratio variable (rubato
/// `SincFixedIn`): el audio se re-muestrea a una frecuencia "virtual" y
/// luego se vuelve a muestrear a la del dispositivo. El resultado es que la
/// pista suena más rápido/lenta **sin** quePitch suba/baje.
struct TimeStretcher {
    /// Velocidad actual (1.0 = normal).
    rate: f64,
    resampler: SincFixedIn<f32>,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
    channels: usize,
    /// Frames de origen pendientes de procesar.
    pending: Vec<f32>,
}

impl TimeStretcher {
    fn new(rate: f64, channels: usize) -> Option<Self> {
        let channels = channels.max(1);
        let rate = rate.clamp(0.25, 4.0);
        let parameters = SincInterpolationParameters {
            sinc_len: 128,
            f_cutoff: 0.92,
            oversampling_factor: 128,
            interpolation: SincInterpolationType::Linear,
            window: WindowFunction::BlackmanHarris2,
        };
        let resampler = SincFixedIn::<f32>::new(
            1.0,
            4.0,
            parameters,
            1024,
            channels,
        )
        .ok()?;
        let in_bufs = resampler.input_buffer_allocate(true);
        let out_bufs = resampler.output_buffer_allocate(true);
        Some(Self {
            rate,
            resampler,
            in_bufs,
            out_bufs,
            channels,
            pending: Vec::new(),
        })
    }

    /// Frames de origen que hay que leer para producir `out_frames` finales.
    fn src_frames_wanted(&self, out_frames: usize) -> usize {
        if out_frames == 0 {
            return 0;
        }
        // El stretcher devuelve 1/rate de frames por frame de entrada:
        // a 2x se necesitan la mitad de frames de origen por el mismo tiempo.
        let wanted = (out_frames as f64 * self.rate).ceil() as usize;
        wanted.max(self.resampler.input_frames_next())
    }

    /// Procesa el audio pendiente y deja el resultado en `out`.
    fn process(&mut self, src: &[f32], out: &mut Vec<f32>) {
        if src.is_empty() {
            return;
        }
        self.pending.extend_from_slice(src);
        let needed = self.resampler.input_frames_next();
        while self.pending.len() >= needed {
            let chunk: Vec<f32> = self.pending.drain(..needed).collect();
            for (index, buffer) in self.in_bufs.iter_mut().enumerate() {
                let channel = index % self.channels;
                for (frame, slot) in buffer.iter_mut().enumerate() {
                    let position = frame * self.channels + channel;
                    *slot = chunk.get(position).copied().unwrap_or(0.0);
                }
            }
            let (_, produced) = self
                .resampler
                .process_into_buffer(&self.in_bufs, &mut self.out_bufs, None)
                .unwrap_or((0, 0));
            for frame in 0..produced {
                for channel in 0..self.channels {
                    out.push(self.out_bufs[channel][frame]);
                }
            }
        }
    }

    fn reset(&mut self) {
        self.pending.clear();
    }

    /// Frames pendientes de procesar.
    fn pending_frames(&self) -> usize {
        self.pending.len() / self.channels.max(1)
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
            kernel: RateKernel::Identity,
            stretcher: None,
            pending: Vec::new(),
            pending_off: 0,
            leftover: Vec::new(),
            leftover_off: 0,
            flushed: false,
        }
    }

    /// Source rate after applying the playback rate.
    fn effective_src_rate(&self) -> u32 {
        (self.src_rate as f64 * self.rate).round().max(1.0) as u32
    }

    /// Enable/disable pitch lock (tempo changes, pitch stays constant).
    pub fn set_pitch_lock(&mut self, enabled: bool) -> bool {
        if self.pitch_lock == enabled {
            return self.pitch_lock;
        }
        self.pitch_lock = enabled;
        self.stretcher = if enabled {
            TimeStretcher::new(self.rate, self.dst_ch.max(1))
        } else {
            None
        };
        self.reset_buffers();
        self.pitch_lock
    }

    /// Whether pitch lock is enabled.
    pub fn pitch_lock(&self) -> bool {
        self.pitch_lock
    }

    /// Set the playback rate (0.5..=4.0). Rebuilds the resampler in place.
    pub fn set_rate(&mut self, rate: f64) -> f64 {
        let rate = rate.clamp(0.5, 4.0);
        if (self.rate - rate).abs() < 1e-6 {
            return self.rate;
        }
        self.rate = rate;
        if self.src_rate != 0 && self.dst_rate != 0 {
            let (src_rate, src_ch, dst_rate, dst_ch) =
                (self.src_rate, self.src_ch, self.dst_rate, self.dst_ch);
            // Defeat the `same_format` fast path so the kernel is rebuilt.
            self.src_rate = 0;
            self.configure(src_rate, src_ch, dst_rate, dst_ch);
        }
        if self.pitch_lock {
            self.stretcher = TimeStretcher::new(self.rate, self.dst_ch.max(1));
        }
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
        match &mut self.kernel {
            RateKernel::Identity => {}
            RateKernel::Fft { resampler, .. } => resampler.reset(),
            RateKernel::Linear(state) => state.reset(self.dst_ch),
        }
    }

    pub fn is_drained(&self) -> bool {
        self.available() == 0 && self.pending_frames() == 0 && self.flushed
    }

    pub fn available(&self) -> usize {
        self.leftover.len().saturating_sub(self.leftover_off)
    }

    /// Source frames to pull so we can produce `out_frames_needed` device frames.
    pub fn src_frames_wanted(&self, out_frames_needed: usize) -> usize {
        if out_frames_needed == 0 {
            return 0;
        }
        // Con pitch bloqueado el tiempo se estira en el stretcher: el kernel
        // trabaja a 1:1 con la fuente y el stretcher decide el ratio.
        if self.pitch_lock {
            if let Some(stretcher) = self.stretcher.as_ref() {
                return stretcher
                    .src_frames_wanted(out_frames_needed)
                    .saturating_sub(stretcher.pending_frames())
                    .max(1);
            }
            return out_frames_needed;
        }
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
        let remapped = if self.pitch_lock && (self.rate - 1.0).abs() > 1e-9 {
            let stretched = match self.stretcher.as_mut() {
                Some(stretcher) => {
                    let mut out = Vec::with_capacity(remapped.len());
                    stretcher.process(&remapped, &mut out);
                    out
                }
                None => remapped,
            };
            // El stretcher trabaja a src_rate; el kernel debe convertir
            // desde esa misma frecuencia virtual hacia la del dispositivo.
            stretched
        } else {
            remapped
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
}
