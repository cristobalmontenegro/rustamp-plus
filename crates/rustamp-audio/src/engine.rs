use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::Mutex;
use rustamp_core::dj::DjPlan;
use rustamp_core::eq::Equalizer;
use rustamp_core::events::{PlaybackEvent, PlaybackState, PlayerCommand, RepeatMode};
use rustamp_core::media_location::MediaLocation;
use rustamp_core::metadata::read_title;
use rustamp_core::player::PlayerStateMachine;
use rustamp_plugin_host::PluginHost;

use crate::convert::OutputConverter;
use crate::decoder::AudioDecoder;
use crate::dsp::DspChain;
use crate::spectrum::SpectrumAnalyzer;

const ENGINE_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekResult {
    pub position_ms: u64,
    pub duration_ms: u64,
}

pub struct AudioEngineHandle {
    cmd_tx: Sender<PlayerCommand>,
    event_rx: Receiver<PlaybackEvent>,
    pub state: Arc<PlayerStateMachine>,
    join: Option<JoinHandle<()>>,
}

impl Clone for AudioEngineHandle {
    fn clone(&self) -> Self {
        Self {
            cmd_tx: self.cmd_tx.clone(),
            event_rx: self.event_rx.clone(),
            state: Arc::clone(&self.state),
            join: None,
        }
    }
}

impl AudioEngineHandle {
    pub fn send(&self, cmd: PlayerCommand) {
        if let Some(audio_cmd) = self.state.apply_command(&cmd) {
            let _ = self.cmd_tx.send(audio_cmd);
        }
    }

    pub fn try_recv_event(&self) -> Option<PlaybackEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn drain_events(&self) -> Vec<PlaybackEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

impl Drop for AudioEngineHandle {
    fn drop(&mut self) {
        // Only the owning handle (with join) shuts down the engine. Clones share
        // cmd_tx but must not join / must not send Shutdown on drop.
        if let Some(join) = self.join.take() {
            let _ = self.cmd_tx.send(PlayerCommand::Shutdown);
            // Bounded join — never freeze process exit on a stuck audio thread.
            let (done_tx, done_rx) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let _ = join.join();
                let _ = done_tx.send(());
            });
            match done_rx.recv_timeout(ENGINE_JOIN_TIMEOUT) {
                Ok(()) => {}
                Err(_) => {
                    tracing::warn!(
                        target: "rustamp_audio",
                        timeout_ms = ENGINE_JOIN_TIMEOUT.as_millis(),
                        "audio engine join timed out; detaching thread"
                    );
                }
            }
        }
    }
}

pub struct AudioEngine;

impl AudioEngine {
    pub fn start(state: Arc<PlayerStateMachine>) -> AudioEngineHandle {
        Self::start_with_plugins(state, PluginHost::new())
    }

    pub fn start_with_plugins(
        state: Arc<PlayerStateMachine>,
        plugin_host: PluginHost,
    ) -> AudioEngineHandle {
        let (cmd_tx, cmd_rx) = unbounded();
        let (event_tx, event_rx) = unbounded();
        let state_clone = Arc::clone(&state);

        let join = thread::Builder::new()
            .name("rustamp-audio".into())
            .spawn(move || {
                audio_thread(state_clone, cmd_rx, event_tx, plugin_host);
            })
            .expect("spawn audio thread");

        AudioEngineHandle {
            cmd_tx,
            event_rx,
            state,
            join: Some(join),
        }
    }

    pub fn seek_test(location: MediaLocation, seek_ms: u64) -> Result<SeekResult, String> {
        let mut decoder = AudioDecoder::open(location).map_err(|e| e.to_string())?;
        decoder.seek_to_ms(seek_ms).map_err(|e| e.to_string())?;
        Ok(SeekResult {
            position_ms: seek_ms,
            duration_ms: decoder.duration_ms,
        })
    }
}

/// Pista completa decodificada e invertida frame a frame (reproducción hacia
/// atrás). Se prepara en el hilo de apertura, fuera del mutex de reproducción,
/// para que el callback de audio no se bloquee mientras se decodifica.
struct ReversedPcm {
    pcm: Vec<f32>,
    rate: u32,
    channels: usize,
}

fn decode_reversed(decoder: &mut AudioDecoder) -> ReversedPcm {
    let mut all: Vec<f32> = Vec::new();
    let mut rate = decoder.spec.rate;
    let mut ch = decoder.spec.channels.count().max(1);
    while let Ok(Some((spec, interleaved))) = decoder.next_interleaved() {
        if spec.rate != 0 {
            rate = spec.rate;
        }
        ch = spec.channels.count().max(1);
        if !interleaved.is_empty() {
            all.extend_from_slice(&interleaved);
        }
    }
    ReversedPcm {
        pcm: reverse_interleaved_frames(&all, ch),
        rate,
        channels: ch,
    }
}

/// Invierte el orden de los frames de un PCM intercalado de `channels` canales.
fn reverse_interleaved_frames(pcm: &[f32], channels: usize) -> Vec<f32> {
    let frame = channels.max(1);
    let total_frames = pcm.len() / frame;
    let mut reversed = Vec::with_capacity(total_frames * frame);
    for i in (0..total_frames).rev() {
        let start = i * frame;
        reversed.extend_from_slice(&pcm[start..start + frame]);
    }
    reversed
}

/// En reversa el buffer invertido se lee de 0 a `total_frames`, pero la
/// posición que ve el usuario sigue siendo la de la pista (hacia delante).
/// Frame del buffer invertido que corresponde a la posición `forward_frame`.
fn reverse_offset_for_position(total_frames: u64, forward_frame: u64) -> u64 {
    total_frames - forward_frame.min(total_frames)
}

struct PlaybackContext {
    decoder: Option<AudioDecoder>,
    position_samples: u64,
    paused: bool,
    sample_rate: u32,
    channels: usize,
    output_rate: u32,
    output_channels: usize,
    pcm_buffer: Vec<f32>,
    read_offset: usize,
    eof: bool,
    converter: OutputConverter,
    /// El buffer actual es la pista entera invertida (reproducción hacia atrás).
    /// `position_samples` sigue midiendo la posición en la pista hacia delante
    /// y baja a medida que se reproduce.
    reverse: bool,
    /// Modo pedido por el usuario; se aplica al instalar la siguiente apertura.
    reverse_requested: bool,
    /// La pista entera está en memoria (`pcm_buffer`, invertida). Se puede
    /// leer en los dos sentidos desde `position_samples`, así que activar o
    /// quitar la reversa es solo cambiar el sentido: sin reabrir, sin seek y
    /// sin vaciar el conversor (sin cortes).
    mem: bool,
    /// Frames de la pista invertida (solo en reversa).
    reverse_total_frames: u64,
    /// Apertura (gen) que debe conservar la posición actual al instalarse
    /// (cambio de sentido a mitad de pista).
    keep_position_gen: Option<u64>,
    /// Apertura en pausa en una posición (gen, ms): ver `CueTrack`.
    cue: Option<(u64, u64)>,
    /// Mezcla solapada: la pista anterior sigue sonando aquí, bajando,
    /// mientras la nueva sube (fundido de potencia constante).
    tail: Option<Box<PlaybackContext>>,
    /// Frames de salida del fundido (total, hechos) para la pista saliente.
    tail_fade: (u64, u64),
    /// Fundido de entrada de la pista nueva (total, hechos).
    fade_in: Option<(u64, u64)>,
    /// Gapless: `tail` suena entera, sin fundido, y la nueva empieza
    /// justo cuando se acaba (sin silencio por la apertura).
    tail_gapless: bool,
    // --- Modo DJ ---
    /// Plan de la próxima mezcla con beats (lo manda la app).
    dj_plan: Option<DjPlan>,
    /// Pista entrante ya abierta, en su punto de entrada y con el conversor
    /// en marcha (lista para sonar sin latencia).
    dj_next: Option<Box<PlaybackContext>>,
    dj_next_meta: Option<DjNextMeta>,
    /// Disparo: cuando la saliente suena en `out_start_src`.
    dj_arm: Option<DjArm>,
    dj_loading: bool,
    /// El plan no se pudo cumplir: mezcla normal.
    dj_missed: bool,
    /// La mezcla DJ empezó en el callback; el hilo de audio avisa a la app.
    dj_started: Option<DjNextMeta>,
    /// Frames de silencio antes de la entrante (ajuste fino de fase).
    in_delay: usize,
    /// Intercambio de graves durante la mezcla DJ.
    bass: Option<BassSwap>,
    /// Ya empezó una mezcla DJ (solo para renderizar por separado).
    dj_mixed: bool,
    /// Durante la mezcla DJ: rejillas emparejadas para mantener la fase.
    beat_sync: Option<BeatSync>,
    /// Render de verificación: solo la saliente o solo la entrante.
    solo: DjSolo,
}

/// Qué suena en un render de verificación del modo DJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DjSolo {
    #[default]
    Both,
    Outgoing,
    Incoming,
}

/// Datos de la entrante para avisar a la app cuando empieza a sonar.
#[derive(Debug, Clone)]
struct DjNextMeta {
    location: MediaLocation,
    title: String,
    duration_ms: u64,
    rate: f64,
}

#[derive(Debug, Clone, Copy)]
struct DjArm {
    /// Punto de salida (frames de origen de la saliente).
    out_start_src: f64,
    /// Duración de la mezcla (frames de origen de la saliente).
    fade_track_src: f64,
    /// Si se llega más tarde que esto, no se mezcla con beats.
    max_late_src: f64,
    tempo_ratio: f64,
    bass_swap: bool,
}

/// Mezcla DJ en curso. La entrante va a la velocidad de la saliente ×
/// `tempo_ratio` (fija) y una corrección lenta (hasta ±3 %, en rampa de 2 %/s; error
/// promediado ~1 s) la mantiene sobre los pulsos de la saliente: la rejilla
/// de cada pulso tiene unos ms de ruido y seguirla al pie de la letra hacía
/// saltar la velocidad (la mezcla sonaba estirada y entrecortada).
struct BeatSync {
    out_beats: Vec<f64>,
    in_beats: Vec<f64>,
    /// Velocidad nominal de la entrante.
    base_rate: f64,
    tempo_ratio: f64,
    /// Desfase promediado (s de la entrante, + = adelantada).
    err: Option<f64>,
    /// Corrección aplicada ahora (fracción de la velocidad).
    nudge: f64,
}

/// Corrección máxima de velocidad del seguimiento de pulsos.
const BEAT_SYNC_MAX_NUDGE: f64 = 0.03;
/// Promedio del desfase (s de reloj).
const BEAT_SYNC_SMOOTH_S: f64 = 0.5;
/// En cuánto tiempo se quiere cerrar el desfase (s).
const BEAT_SYNC_HORIZON_S: f64 = 1.0;
/// Cambio máximo de la corrección por segundo (sin saltos audibles).
const BEAT_SYNC_SLEW_PER_S: f64 = 0.02;

/// Graves (< ~180 Hz): la entrante entra sin graves y a mitad de la mezcla
/// se intercambian (como girar el EQ de graves en una mesa de DJ).
struct BassSwap {
    total: u64,
    done: u64,
    /// Frames de la rampa del intercambio.
    ramp: u64,
    alpha: f32,
    lp_in: Vec<f32>,
    lp_out: Vec<f32>,
}

impl BassSwap {
    fn new(total: u64, rate: u32, channels: usize) -> Self {
        let fc = 180.0f32;
        let alpha = 1.0 - (-std::f32::consts::TAU * fc / rate.max(1) as f32).exp();
        Self {
            total: total.max(1),
            done: 0,
            ramp: (total / 16).max(1),
            alpha,
            lp_in: vec![0.0; channels.max(1)],
            lp_out: vec![0.0; channels.max(1)],
        }
    }

    /// Ganancia de graves de la entrante en el frame `i` (la saliente, 1 − g).
    fn gain_in(&self, i: u64) -> f32 {
        let mid = self.total / 2;
        let start = mid.saturating_sub(self.ramp / 2);
        let t = (self.done + i).saturating_sub(start) as f32 / self.ramp as f32;
        t.clamp(0.0, 1.0)
    }

    /// Quita a `frame` la parte de graves que no toca: `x − (1 − g)·graves`.
    fn apply(lp: &mut [f32], alpha: f32, frame: &mut [f32], g: f32) {
        for (c, s) in frame.iter_mut().enumerate() {
            if let Some(state) = lp.get_mut(c) {
                *state += alpha * (*s - *state);
                *s -= (1.0 - g) * *state;
            }
        }
    }
}

impl PlaybackContext {
    fn new() -> Self {
        Self {
            decoder: None,
            position_samples: 0,
            paused: false,
            sample_rate: 44100,
            channels: 2,
            output_rate: 44100,
            output_channels: 2,
            pcm_buffer: Vec::new(),
            read_offset: 0,
            eof: false,
            converter: OutputConverter::new(),
            reverse: false,
            reverse_requested: false,
            mem: false,
            reverse_total_frames: 0,
            keep_position_gen: None,
            cue: None,
            tail: None,
            tail_fade: (0, 0),
            fade_in: None,
            tail_gapless: false,
            dj_plan: None,
            dj_next: None,
            dj_next_meta: None,
            dj_arm: None,
            dj_loading: false,
            dj_missed: false,
            dj_started: None,
            in_delay: 0,
            bass: None,
            dj_mixed: false,
            beat_sync: None,
            solo: DjSolo::Both,
        }
    }

    /// Parte de la pista que suena ahora mismo (frames de origen).
    fn audible_src_pos(&self) -> f64 {
        self.position_samples as f64 - self.converter.buffered_src_frames()
    }

    /// Olvida el plan DJ (cambio manual de pista, stop…).
    fn clear_dj(&mut self) {
        self.dj_plan = None;
        self.dj_next = None;
        self.dj_next_meta = None;
        self.dj_arm = None;
        self.dj_loading = false;
        self.dj_missed = false;
    }

    /// Hay una mezcla DJ pendiente para la pista actual.
    fn dj_pending(&self) -> bool {
        self.dj_plan.is_some() && !self.dj_missed && self.tail.is_none()
    }

    /// Si la mezcla DJ empieza dentro de los próximos `frame_count` frames,
    /// cuántos frames suenan antes solo con la saliente.
    fn dj_frames_until_start(&mut self, frame_count: usize) -> Option<usize> {
        let arm = self.dj_arm?;
        if self.dj_next.is_none() || self.tail.is_some() || self.decoder.is_none() || self.reverse || self.mem {
            return None;
        }
        let remaining = arm.out_start_src - self.audible_src_pos();
        if remaining < -arm.max_late_src {
            // Se pasó el punto (seek, hilo atascado): mezcla normal.
            self.dj_arm = None;
            self.dj_next = None;
            self.dj_missed = true;
            return None;
        }
        let spf = self.converter.src_per_out().max(1e-9);
        let n = if remaining <= 0.0 { 0 } else { (remaining / spf).ceil() as usize };
        (n < frame_count).then_some(n)
    }

    /// Empieza la mezcla DJ: la saliente pasa a `tail` y la entrante, ya en
    /// marcha desde su punto de entrada, sube a la vez.
    fn begin_dj_mix(&mut self) {
        let (Some(next), Some(arm)) = (self.dj_next.take(), self.dj_arm.take()) else {
            return;
        };
        let next = *next;
        let residual = self.audible_src_pos() - arm.out_start_src;
        let spf = self.converter.src_per_out().max(1e-9);
        let fade_frames = ((arm.fade_track_src / spf) as u64).max(1);
        let mut tail = PlaybackContext::new();
        tail.output_rate = self.output_rate;
        tail.output_channels = self.output_channels;
        std::mem::swap(&mut tail.decoder, &mut self.decoder);
        std::mem::swap(&mut tail.pcm_buffer, &mut self.pcm_buffer);
        std::mem::swap(&mut tail.converter, &mut self.converter);
        tail.read_offset = self.read_offset;
        tail.eof = self.eof;
        tail.sample_rate = self.sample_rate;
        tail.channels = self.channels;
        tail.position_samples = self.position_samples;
        self.decoder = next.decoder;
        self.pcm_buffer = next.pcm_buffer;
        self.converter = next.converter;
        self.read_offset = next.read_offset;
        self.eof = next.eof;
        self.sample_rate = next.sample_rate;
        self.channels = next.channels;
        self.position_samples = next.position_samples;
        self.tail = Some(Box::new(tail));
        self.tail_fade = (fade_frames, 0);
        self.fade_in = Some((fade_frames, 0));
        self.tail_gapless = false;
        // Ajuste fino: lo que la saliente se pasó (o le faltó) del punto.
        let k = (residual / spf).round() as i64;
        self.in_delay = 0;
        if k > 0 {
            let _ = self.read_output_frames(k as usize);
        } else if k < 0 {
            self.in_delay = (-k) as usize;
        }
        self.bass = arm
            .bass_swap
            .then(|| BassSwap::new(fade_frames, self.output_rate, self.output_channels));
        self.dj_started = self.dj_next_meta.take();
        self.beat_sync = self.dj_plan.as_ref().and_then(|p| {
            Some(BeatSync {
                out_beats: p.out_beats.clone(),
                in_beats: p.in_beats.clone(),
                base_rate: self.converter.rate(),
                tempo_ratio: p.tempo_ratio,
                err: None,
                nudge: 0.0,
            })
        });
        self.dj_plan = None;
        self.dj_mixed = true;
    }

    /// Empieza la mezcla solapada: lo que suena pasa a `tail` (sigue
    /// sonando y baja durante `fade_ms`) y el contexto queda libre para
    /// abrir la pista siguiente, que subirá en el mismo tiempo.
    fn begin_crossfade(&mut self, fade_ms: u32) {
        self.end_beat_sync();
        let mut tail = PlaybackContext::new();
        tail.output_rate = self.output_rate;
        tail.output_channels = self.output_channels;
        std::mem::swap(&mut tail.decoder, &mut self.decoder);
        std::mem::swap(&mut tail.pcm_buffer, &mut self.pcm_buffer);
        std::mem::swap(&mut tail.converter, &mut self.converter);
        tail.read_offset = self.read_offset;
        tail.eof = self.eof;
        tail.sample_rate = self.sample_rate;
        tail.channels = self.channels;
        tail.position_samples = self.position_samples;
        // La pista nueva conserva velocidad y pitch.
        self.converter.set_rate(tail.converter.rate());
        self.converter.set_pitch_lock(tail.converter.pitch_lock());
        self.converter.set_quality(tail.converter.quality());
        self.converter.set_transpose(tail.converter.transpose());
        self.read_offset = 0;
        self.eof = false;
        self.position_samples = 0;
        let frames = fade_ms as u64 * self.output_rate as u64 / 1000;
        self.bass = None;
        self.in_delay = 0;
        self.tail = Some(Box::new(tail));
        self.tail_fade = (frames.max(1), 0);
        self.fade_in = Some((frames.max(1), 0));
    }

    /// Gapless: lo que suena pasa a `tail` y se reproduce hasta el final;
    /// la pista siguiente se abre ya y se encadena sin hueco.
    fn begin_gapless(&mut self) {
        self.begin_crossfade(1);
        self.fade_in = None;
        self.tail_gapless = true;
    }

    /// La mezcla empezó pero no hay pista siguiente: la saliente vuelve a
    /// ser la principal y sigue sonando hasta su final (sin corte).
    fn restore_tail(&mut self) -> bool {
        if self.decoder.is_some() {
            return false;
        }
        let Some(tail) = self.tail.take() else { return false };
        let tail = *tail;
        self.decoder = tail.decoder;
        self.pcm_buffer = tail.pcm_buffer;
        self.converter = tail.converter;
        self.read_offset = tail.read_offset;
        self.eof = tail.eof;
        self.sample_rate = tail.sample_rate;
        self.channels = tail.channels;
        self.position_samples = tail.position_samples;
        self.fade_in = None;
        self.tail_gapless = false;
        self.is_loaded()
    }

    /// Termina el seguimiento de pulsos dejando la velocidad nominal.
    fn end_beat_sync(&mut self) {
        if let Some(sync) = self.beat_sync.take() {
            self.converter.set_rate(sync.base_rate);
        }
    }

    /// Corta la mezcla en curso (stop, seek, cambio manual de pista…).
    fn cancel_crossfade(&mut self) {
        self.end_beat_sync();
        self.tail = None;
        self.fade_in = None;
        self.tail_gapless = false;
        self.bass = None;
        self.in_delay = 0;
    }

    /// Frames de salida con la mezcla solapada aplicada.
    fn read_mixed_frames(&mut self, frame_count: usize) -> Vec<f32> {
        if let Some(n) = self.dj_frames_until_start(frame_count) {
            let ch = self.output_channels.max(1);
            let mut out = if n > 0 { self.read_output_frames(n) } else { Vec::new() };
            out.resize(n * ch, 0.0);
            self.begin_dj_mix();
            out.extend(self.read_mixed_inner(frame_count - n));
            return out;
        }
        self.read_mixed_inner(frame_count)
    }

    /// Corrección lenta de la entrante hacia los pulsos de la saliente.
    fn follow_beats(&mut self, frame_count: usize) {
        if self.in_delay > 0 || !self.is_loaded() {
            return;
        }
        let Some(tail) = self.tail.as_ref() else { return };
        let t_out = tail.audible_src_pos() / tail.sample_rate.max(1) as f64;
        let t_in = self.audible_src_pos() / self.sample_rate.max(1) as f64;
        let block_s = frame_count as f64 / self.output_rate.max(1) as f64;
        let Some(sync) = self.beat_sync.as_mut() else { return };
        if sync.out_beats.len() < 2 || sync.out_beats.len() != sync.in_beats.len() {
            return;
        }
        use rustamp_core::dj::{grid_at, grid_index};
        let u = grid_index(&sync.out_beats, t_out);
        if !(0.0..=sync.out_beats.len() as f64 - 1.0).contains(&u) {
            return;
        }
        let raw = t_in - grid_at(&sync.in_beats, u);
        let a = (block_s / BEAT_SYNC_SMOOTH_S).min(1.0);
        let err = match sync.err {
            Some(e) => e + (raw - e) * a,
            None => raw,
        };
        sync.err = Some(err);
        let want = (err / BEAT_SYNC_HORIZON_S).clamp(-BEAT_SYNC_MAX_NUDGE, BEAT_SYNC_MAX_NUDGE);
        let step = BEAT_SYNC_SLEW_PER_S * block_s;
        sync.nudge += (want - sync.nudge).clamp(-step, step);
        let rate = sync.base_rate * (1.0 - sync.nudge);
        if (rate - self.converter.rate()).abs() > 1e-6 {
            self.converter.set_rate(rate);
        }
    }

    fn read_mixed_inner(&mut self, frame_count: usize) -> Vec<f32> {
        if self.beat_sync.is_some() {
            if self.tail.is_some() {
                self.follow_beats(frame_count);
            } else {
                // Fin de la mezcla: la corrección vuelve a cero con la misma
                // rampa lenta (la velocidad no salta).
                let block_s = frame_count as f64 / self.output_rate.max(1) as f64;
                let step = BEAT_SYNC_SLEW_PER_S * block_s;
                let mut done = false;
                if let Some(sync) = self.beat_sync.as_mut() {
                    sync.nudge -= sync.nudge.clamp(-step, step);
                    done = sync.nudge.abs() < 1e-9;
                    let rate = sync.base_rate * (1.0 - sync.nudge);
                    self.converter.set_rate(rate);
                }
                if done {
                    self.beat_sync = None;
                }
            }
        }
        let ch = self.output_channels.max(1);
        if self.tail_gapless {
            if let Some(tail) = self.tail.as_mut() {
                let mut out = tail.read_output_frames(frame_count);
                let tail_done = out.len() < frame_count * ch || tail.at_track_end();
                if !tail_done {
                    return out;
                }
                // Se acabó la saliente: el resto del bloque ya es la nueva.
                self.tail = None;
                self.tail_gapless = false;
                out.truncate(out.len() / ch * ch);
                let need = frame_count - out.len() / ch;
                if need > 0 && self.is_loaded() {
                    out.extend(self.read_output_frames(need));
                }
                out.resize(frame_count * ch, 0.0);
                return out;
            }
            self.tail_gapless = false;
        }
        let mut out = if self.is_loaded() {
            if self.in_delay > 0 {
                let d = self.in_delay.min(frame_count);
                self.in_delay -= d;
                let mut v = vec![0.0; d * ch];
                if d < frame_count {
                    v.extend(self.read_output_frames(frame_count - d));
                }
                v
            } else {
                self.read_output_frames(frame_count)
            }
        } else {
            Vec::new()
        };
        out.resize(frame_count * ch, 0.0);
        match self.solo {
            DjSolo::Both => {}
            DjSolo::Outgoing if self.dj_mixed => out.iter_mut().for_each(|v| *v = 0.0),
            DjSolo::Incoming if !self.dj_mixed => out.iter_mut().for_each(|v| *v = 0.0),
            _ => {}
        }
        let main_loaded = self.is_loaded();
        // Intercambio de graves (mezcla DJ): ganancia de graves por frame.
        let bass_gains: Option<Vec<f32>> = self.bass.as_ref().map(|b| {
            (0..frame_count as u64).map(|i| b.gain_in(i)).collect()
        });
        if let (Some(b), Some(g)) = (self.bass.as_mut(), bass_gains.as_ref()) {
            let alpha = b.alpha;
            for (i, frame) in out.chunks_mut(ch).enumerate() {
                BassSwap::apply(&mut b.lp_in, alpha, frame, g[i]);
            }
        }
        // Subida de la pista nueva.
        if let Some((total, done)) = self.fade_in.as_mut() {
            if main_loaded {
                for frame in out.chunks_mut(ch) {
                    let t = (*done as f64 / *total as f64).min(1.0);
                    let g = (t * std::f64::consts::FRAC_PI_2).sin() as f32;
                    for s in frame.iter_mut() {
                        *s *= g;
                    }
                    *done += 1;
                }
                if *done >= *total {
                    self.fade_in = None;
                }
            } else {
                for s in out.iter_mut() {
                    *s = 0.0;
                }
            }
        }
        // Bajada de la saliente, sumada encima.
        if let Some(tail) = self.tail.as_mut() {
            let mut tail_samples = tail.read_output_frames(frame_count);
            if self.solo == DjSolo::Incoming {
                tail_samples.iter_mut().for_each(|v| *v = 0.0);
            }
            if let (Some(b), Some(g)) = (self.bass.as_mut(), bass_gains.as_ref()) {
                let alpha = b.alpha;
                for (i, frame) in tail_samples.chunks_mut(ch).enumerate() {
                    BassSwap::apply(&mut b.lp_out, alpha, frame, 1.0 - g[i]);
                }
            }
            let (total, done) = &mut self.tail_fade;
            for (i, frame) in out.chunks_mut(ch).enumerate() {
                let t = (*done as f64 / *total as f64).min(1.0);
                let g = (t * std::f64::consts::FRAC_PI_2).cos() as f32;
                for (c, s) in frame.iter_mut().enumerate() {
                    if let Some(v) = tail_samples.get(i * ch + c) {
                        *s += v * g;
                    }
                }
                *done += 1;
            }
            let finished = *done >= *total || tail.at_track_end() || tail_samples.is_empty();
            if finished {
                self.tail = None;
                self.bass = None;
            }
        }
        if let Some(b) = self.bass.as_mut() {
            b.done += frame_count as u64;
        }
        out
    }

    fn set_output_format(&mut self, rate: u32, channels: usize) {
        self.output_rate = rate.max(1);
        self.output_channels = channels.max(1);
        self.converter.configure(
            self.sample_rate.max(1),
            self.channels.max(1),
            self.output_rate,
            self.output_channels,
        );
    }

    fn position_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            return 0;
        }
        self.position_samples * 1000 / self.sample_rate as u64
    }

    /// Hay una pista cargada (decodificador o buffer invertido).
    fn is_loaded(&self) -> bool {
        self.decoder.is_some() || (self.mem && !self.pcm_buffer.is_empty())
    }

    /// Install an already-opened decoder. Opening remote media must happen
    /// *outside* the playback mutex so the cpal callback never blocks on network.
    fn install_decoder(
        &mut self,
        decoder: AudioDecoder,
        title: String,
        reversed: Option<ReversedPcm>,
    ) -> (u64, String) {
        self.end_beat_sync();
        let duration_ms = decoder.duration_ms;
        let sample_rate = decoder.spec.rate;
        let channels = decoder.spec.channels.count().max(1);
        self.position_samples = 0;
        self.sample_rate = sample_rate;
        self.channels = channels;
        self.pcm_buffer.clear();
        self.read_offset = 0;
        self.eof = false;
        self.converter.configure(
            sample_rate.max(1),
            channels,
            self.output_rate.max(1),
            self.output_channels.max(1),
        );
        match reversed {
            Some(reversed) => {
                self.decoder = None;
                self.install_reversed(reversed);
            }
            None => {
                self.reverse = false;
                self.mem = false;
                self.reverse_total_frames = 0;
                self.decoder = Some(decoder);
            }
        }
        (duration_ms, title)
    }

    /// Carga la pista invertida. Empieza al final de la pista (posición =
    /// duración) y la posición baja a medida que suena.
    fn install_reversed(&mut self, reversed: ReversedPcm) {
        let ch = reversed.channels.max(1);
        let rate = reversed.rate.max(1);
        let same_format = rate == self.sample_rate && ch == self.channels;
        self.sample_rate = rate;
        self.channels = ch;
        self.reverse_total_frames = (reversed.pcm.len() / ch) as u64;
        self.pcm_buffer = reversed.pcm;
        self.read_offset = 0;
        self.position_samples = self.reverse_total_frames;
        self.eof = true;
        self.reverse = true;
        self.mem = true;
        // Mismo formato: se conserva el conversor (lo que ya tiene en cola
        // suena y enlaza con lo nuevo sin hueco).
        if !same_format {
            self.converter.configure(
                rate,
                ch,
                self.output_rate.max(1),
                self.output_channels.max(1),
            );
            self.converter.reset();
        }
    }

    /// Sigue desde `ms` sin vaciar el conversor (cambio de sentido).
    fn continue_at_ms(&mut self, ms: u64) {
        if self.mem {
            let target = (ms * self.sample_rate as u64 / 1000).min(self.reverse_total_frames);
            self.position_samples = target;
        } else {
            let _ = self.seek_ms(ms);
        }
    }

    /// Lectura de la pista en memoria en el sentido actual.
    fn read_mem_frames(&mut self, frame_count: usize) -> Vec<f32> {
        let ch = self.channels.max(1);
        let total = self.reverse_total_frames;
        let pos = self.position_samples.min(total);
        if self.reverse {
            // Hacia atrás: en el buffer invertido es leer hacia delante desde
            // `total - pos`.
            let n = (frame_count as u64).min(pos) as usize;
            let start = reverse_offset_for_position(total, pos) as usize * ch;
            let slice = self.pcm_buffer[start..start + n * ch].to_vec();
            self.position_samples = pos - n as u64;
            slice
        } else {
            // Hacia delante: el frame de la pista `p` está en `total - 1 - p`.
            let n = (frame_count as u64).min(total - pos) as usize;
            let mut out = Vec::with_capacity(n * ch);
            for k in 0..n as u64 {
                let idx = (total - 1 - (pos + k)) as usize * ch;
                out.extend_from_slice(&self.pcm_buffer[idx..idx + ch]);
            }
            self.position_samples = pos + n as u64;
            out
        }
    }

    /// No queda audio de origen por leer.
    fn source_exhausted(&self) -> bool {
        if self.mem {
            let pos = self.position_samples;
            return if self.reverse { pos == 0 } else { pos >= self.reverse_total_frames };
        }
        self.eof && self.pcm_buffer.len() <= self.read_offset
    }

    fn seek_ms(&mut self, ms: u64) -> Result<(), String> {
        if self.mem {
            // `ms` es la posición en la pista (hacia delante); la lectura en
            // memoria parte de `position_samples` en el sentido que toque.
            let total = self.reverse_total_frames;
            self.position_samples = (ms * self.sample_rate as u64 / 1000).min(total);
            self.converter.reset();
            return Ok(());
        }
        if let Some(decoder) = &mut self.decoder {
            decoder.seek_to_ms(ms).map_err(|e| e.to_string())?;
            self.position_samples = ms * self.sample_rate as u64 / 1000;
            self.pcm_buffer.clear();
            self.read_offset = 0;
            self.eof = false;
            self.converter.reset();
        }
        Ok(())
    }

    /// Returns true if any new PCM samples were appended.
    fn fill_buffer(&mut self) -> bool {
        let Some(decoder) = &mut self.decoder else {
            return false;
        };
        match decoder.next_interleaved() {
            Ok(Some((spec, interleaved))) => {
                let rate = spec.rate;
                let channels = spec.channels.count().max(1);
                if interleaved.is_empty() {
                    return false;
                }
                if rate != 0 && (rate != self.sample_rate || channels != self.channels) {
                    self.sample_rate = rate;
                    self.channels = channels;
                    self.converter.configure(
                        rate,
                        channels,
                        self.output_rate.max(1),
                        self.output_channels.max(1),
                    );
                }
                self.pcm_buffer.extend_from_slice(&interleaved);
                self.eof = false;
                true
            }
            Ok(None) => {
                self.eof = true;
                false
            }
            Err(_) => {
                self.eof = true;
                false
            }
        }
    }

    fn at_track_end(&self) -> bool {
        self.source_exhausted() && self.converter.is_drained()
    }

    fn read_source_frames(&mut self, frame_count: usize) -> Vec<f32> {
        if self.mem {
            return self.read_mem_frames(frame_count);
        }
        const MAX_FILLS: usize = 64;
        let mut fills = 0;
        loop {
            let needed = frame_count * self.channels.max(1);
            if self.pcm_buffer.len().saturating_sub(self.read_offset) >= needed
                || fills >= MAX_FILLS
            {
                break;
            }
            fills += 1;
            if !self.fill_buffer() {
                break;
            }
        }
        let needed = frame_count * self.channels.max(1);
        let available = self.pcm_buffer.len().saturating_sub(self.read_offset);
        let take = available.min(needed);
        let slice = self.pcm_buffer[self.read_offset..self.read_offset + take].to_vec();
        self.read_offset += take;
        let frames_read = take / self.channels.max(1);
        if self.read_offset > self.pcm_buffer.len() / 2 {
            self.pcm_buffer.drain(..self.read_offset);
            self.read_offset = 0;
        }
        self.position_samples += frames_read as u64;
        slice
    }

    /// Device-rate, device-channel interleaved frames for the output callback.
    fn read_output_frames(&mut self, frame_count: usize) -> Vec<f32> {
        let dst_ch = self.output_channels.max(1);
        let needed = frame_count * dst_ch;
        const MAX_STEPS: usize = 64;
        for _ in 0..MAX_STEPS {
            if self.converter.available() >= needed {
                break;
            }
            let have_frames = self.converter.available() / dst_ch;
            let still_need = frame_count.saturating_sub(have_frames);
            let src_want = self.converter.src_frames_wanted(still_need);
            let src = self.read_source_frames(src_want);
            if src.is_empty() {
                if self.eof {
                    self.converter.flush();
                }
                break;
            }
            self.converter.push_src(&src);
        }
        if self.source_exhausted() {
            self.converter.flush();
        }
        self.converter.take(needed)
    }
}

enum OpenResult {
    Ok {
        gen: u64,
        location: MediaLocation,
        decoder: AudioDecoder,
        title: String,
        reversed: Option<ReversedPcm>,
    },
    Err {
        gen: u64,
        error: String,
    },
}

/// Cuánto antes del punto de salida se abre y prepara la entrante.
const DJ_PRELOAD_MS: f64 = 12_000.0;
/// Margen de retraso admitido en el disparo (después: mezcla normal).
const DJ_MAX_LATE_MS: f64 = 250.0;

/// Ajustes del conversor que la entrante copia de la saliente.
#[derive(Clone, Copy)]
struct DjConvSettings {
    output_rate: u32,
    output_channels: usize,
    rate: f64,
    pitch_lock: bool,
    quality: crate::convert::StretchQuality,
    transpose: f64,
}

/// Resultado de preparar la entrante (hilo aparte).
struct DjPrepared {
    gen: u64,
    ctx: Option<Box<PlaybackContext>>,
    meta: Option<DjNextMeta>,
}

/// Abre la entrante, la lleva a su punto de entrada y pone el conversor en
/// marcha (descartando ~1.5 s de preparación) para que suene en cuanto se
/// pida, con la cola del conversor llena como la de la saliente.
fn prepare_dj_next(location: MediaLocation, in_start_ms: f64, conv: DjConvSettings) -> Option<(PlaybackContext, DjNextMeta)> {
    let decoder = AudioDecoder::open(location.clone()).ok()?;
    let mut c = PlaybackContext::new();
    c.output_rate = conv.output_rate.max(1);
    c.output_channels = conv.output_channels.max(1);
    c.converter.set_quality(conv.quality);
    c.converter.set_pitch_lock(conv.pitch_lock);
    c.converter.set_transpose(conv.transpose);
    c.converter.set_rate(conv.rate);
    let title = match &location {
        MediaLocation::Local(p) => read_title(p).unwrap_or_else(|_| p.display().to_string()),
        other => format!("{other:?}"),
    };
    let (duration_ms, _) = c.install_decoder(decoder, title.clone(), None);
    let preroll_ms = 1500.0;
    let from = (in_start_ms - preroll_ms).max(0.0);
    c.seek_ms(from as u64).ok()?;
    let target = in_start_ms * c.sample_rate as f64 / 1000.0;
    // Descartar salida hasta que lo que sonaría sea el punto de entrada.
    let mut guard = 0;
    while c.audible_src_pos() < target - 0.5 {
        let spf = c.converter.src_per_out().max(1e-9);
        let left = ((target - c.audible_src_pos()) / spf).ceil().max(1.0) as usize;
        let got = c.read_output_frames(left.min(256));
        guard += 1;
        if got.is_empty() || guard > 20_000 || c.source_exhausted() {
            return None;
        }
    }
    let meta = DjNextMeta { location, title, duration_ms, rate: conv.rate };
    Some((c, meta))
}

/// Próxima pista según la lista (sin moverla).
fn peek_next_location(state: &Arc<PlayerStateMachine>) -> Option<MediaLocation> {
    let repeat = *state.repeat.read();
    let mut pl = state.playlist.read().clone();
    let idx = match repeat {
        RepeatMode::One => pl.current_index(),
        RepeatMode::All => pl.next_index(true),
        RepeatMode::Off => pl.next_index(false),
    }?;
    pl.entries().get(idx).map(|e| e.location.clone())
}

fn audio_thread(
    state: Arc<PlayerStateMachine>,
    cmd_rx: Receiver<PlayerCommand>,
    event_tx: Sender<PlaybackEvent>,
    plugin_host: PluginHost,
) {
    let ctx: Arc<Mutex<PlaybackContext>> = Arc::new(Mutex::new(PlaybackContext::new()));
    // AtomicBool avoids AB-BA deadlock with the cpal callback (ctx mutex).
    let playing = Arc::new(AtomicBool::new(false));
    let spectrum: Arc<Mutex<SpectrumAnalyzer>> = Arc::new(Mutex::new(SpectrumAnalyzer::new()));
    let (open_tx, open_rx) = unbounded::<OpenResult>();
    let open_gen = Arc::new(AtomicU64::new(0));
    #[cfg_attr(not(feature = "output"), allow(unused_variables))]
    let (dj_tx, dj_rx) = unbounded::<DjPrepared>();
    #[cfg_attr(not(feature = "output"), allow(unused_mut, unused_variables))]
    let mut dj_gen: u64 = 0;

    #[cfg(feature = "output")]
    {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

        let host = cpal::default_host();
        let device = host.default_output_device().expect("no output device");
        let config = device.default_output_config().expect("no output config");
        let sample_rate = config.sample_rate();
        let channels = config.channels() as usize;
        ctx.lock().set_output_format(sample_rate, channels);

        let ctx_cb = Arc::clone(&ctx);
        let playing_cb = Arc::clone(&playing);
        let state_cb = Arc::clone(&state);
        let spectrum_cb = Arc::clone(&spectrum);
        let plugin_host_cb = plugin_host;
        let mut dsp = DspChain::new(sample_rate);
        let mut last_eq = Equalizer::default();
        let mut last_vol = 255u8;
        let mut last_bal = 128u8;
        let mut last_norm_db = 0.0f32;
        let mut last_fade_ms = 0u32;
        let mut frames_since_pos = 0u32;
        let pos_write_every = (sample_rate / 20).max(1);

        let stream = device
            .build_output_stream(
                &config.into(),
                move |out: &mut [f32], _| {
                    let frame_count = out.len() / channels.max(1);
                    let mut ctx = ctx_cb.lock();

                    if !playing_cb.load(Ordering::Acquire) || ctx.paused {
                        for s in out.iter_mut() {
                            *s = 0.0;
                        }
                        return;
                    }

                    let mut samples = ctx.read_mixed_frames(frame_count);
                    if samples.len() < out.len() {
                        samples.resize(out.len(), 0.0);
                    }

                    {
                        let cfg = state_cb.config.read();
                        if cfg.volume != last_vol || cfg.balance != last_bal {
                            last_vol = cfg.volume;
                            last_bal = cfg.balance;
                            dsp.set_volume_balance(last_vol, last_bal);
                        }
                    }
                    {
                        let eq = *state_cb.equalizer.read();
                        if eq != last_eq {
                            last_eq = eq;
                            dsp.set_equalizer(eq);
                        }
                    }
                    // Ganancia de normalización (dB) sobre volumen + EQ.
                    {
                        let cfg = state_cb.config.read();
                        if (cfg.normalization_gain_db - last_norm_db).abs() > 0.01 {
                            last_norm_db = cfg.normalization_gain_db;
                            dsp.set_normalization_gain_db(last_norm_db);
                        }
                    }
                    // Fundido de entrada/salida de pista (mezcla).
                    {
                        let cfg = state_cb.config.read();
                        if cfg.crossfade_ms != last_fade_ms {
                            last_fade_ms = cfg.crossfade_ms;
                        }
                        // Solo el final de la última pista (sin siguiente con
                        // la que solapar) baja en el borde; el resto se mezcla.
                        if last_fade_ms > 0 && ctx.tail.is_none() && !ctx.reverse && !ctx.dj_pending() {
                            let dur = *state_cb.duration_ms.read();
                            let pos = ctx.position_ms();
                            let fade = last_fade_ms as f64;
                            let tail = ((dur.saturating_sub(pos)) as f64 / fade).min(1.0);
                            let gain = tail.clamp(0.0, 1.0) as f32;
                            if gain < 1.0 {
                                for sample in samples.iter_mut() {
                                    *sample *= gain;
                                }
                            }
                        }
                    }
                    dsp.process_interleaved(&mut samples, channels);
                    plugin_host_cb.process_all(&mut samples, channels as u32, sample_rate);

                    spectrum_cb.lock().push_samples(&samples, channels);
                    out.copy_from_slice(&samples[..out.len()]);

                    frames_since_pos = frames_since_pos.saturating_add(frame_count as u32);
                    if frames_since_pos >= pos_write_every {
                        frames_since_pos = 0;
                        let pos = ctx.position_ms();
                        if let Some(mut g) = state_cb.position_ms.try_write() {
                            *g = pos;
                        }
                    }
                },
                |_| {},
                None,
            )
            .expect("build stream");

        stream.play().expect("play stream");
        let _stream = stream;

        let mut last_ui_tick = Instant::now() - Duration::from_secs(1);
        loop {
            let mut shutdown = false;
            while let Ok(cmd) = cmd_rx.try_recv() {
                if matches!(cmd, PlayerCommand::Shutdown) {
                    shutdown = true;
                    break;
                }
                handle_command(cmd, &state, &ctx, &event_tx, &playing, &open_tx, &open_gen);
            }
            if shutdown {
                open_gen.fetch_add(1, Ordering::Release); // invalidate in-flight opens
                playing.store(false, Ordering::Release);
                let mut c = ctx.lock();
                c.decoder = None;
                c.pcm_buffer.clear();
                c.read_offset = 0;
                c.eof = false;
                c.converter.reset();
                break;
            }

            while let Ok(result) = open_rx.try_recv() {
                apply_open_result(result, &state, &ctx, &event_tx, &playing, &open_gen);
            }

            // Modo DJ: preparar la entrante antes del punto de salida.
            while let Ok(prep) = dj_rx.try_recv() {
                let mut c = ctx.lock();
                if prep.gen != dj_gen || !c.dj_loading {
                    continue;
                }
                c.dj_loading = false;
                match (prep.ctx, prep.meta, c.dj_plan.clone()) {
                    (Some(next), Some(meta), Some(plan)) => {
                        let sr = c.sample_rate as f64;
                        c.dj_arm = Some(DjArm {
                            out_start_src: plan.out_start_ms * sr / 1000.0,
                            fade_track_src: plan.fade_track_ms * sr / 1000.0,
                            max_late_src: DJ_MAX_LATE_MS * sr / 1000.0,
                            tempo_ratio: plan.tempo_ratio,
                            bass_swap: plan.bass_swap,
                        });
                        c.dj_next = Some(next);
                        c.dj_next_meta = Some(meta);
                    }
                    _ => {
                        c.dj_missed = true;
                        tracing::info!(target: "rustamp_audio", "modo DJ: no se pudo preparar la entrante; mezcla normal");
                    }
                }
            }
            if playing.load(Ordering::Acquire) {
                let job = {
                    let mut c = ctx.lock();
                    let pos = c.position_ms() as f64;
                    let current = state.current_location.read().clone();
                    match c.dj_plan.clone() {
                        Some(plan)
                            if !c.dj_loading
                                && c.dj_next.is_none()
                                && !c.dj_missed
                                && c.tail.is_none()
                                && c.decoder.is_some()
                                && !c.reverse
                                && !c.mem
                                && current.as_ref() == Some(&plan.out_location)
                                && pos + DJ_PRELOAD_MS >= plan.out_start_ms =>
                        {
                            if pos > plan.out_start_ms || peek_next_location(&state).as_ref() != Some(&plan.in_location) {
                                c.dj_missed = true;
                                None
                            } else {
                                c.dj_loading = true;
                                dj_gen += 1;
                                let conv = DjConvSettings {
                                    output_rate: c.output_rate,
                                    output_channels: c.output_channels,
                                    rate: c.converter.rate() * plan.tempo_ratio,
                                    pitch_lock: c.converter.pitch_lock(),
                                    quality: c.converter.quality(),
                                    transpose: c.converter.transpose(),
                                };
                                Some((dj_gen, plan, conv))
                            }
                        }
                        _ => None,
                    }
                };
                if let Some((gen, plan, conv)) = job {
                    let tx = dj_tx.clone();
                    let _ = thread::Builder::new().name("rustamp-dj-prepare".into()).spawn(move || {
                        let r = prepare_dj_next(plan.in_location.clone(), plan.in_start_ms, conv);
                        let (ctx, meta) = match r {
                            Some((c, m)) => (Some(Box::new(c)), Some(m)),
                            None => (None, None),
                        };
                        let _ = tx.send(DjPrepared { gen, ctx, meta });
                    });
                }
            }
            // La mezcla DJ empezó en el callback: la lista avanza a la entrante.
            let started = ctx.lock().dj_started.take();
            if let Some(meta) = started {
                dj_track_started(&state, &event_tx, meta);
            }

            // Mezcla solapada: al entrar en los últimos `crossfade_ms` de la
            // pista, la siguiente empieza a sonar por debajo.
            if playing.load(Ordering::Acquire) {
                let dur = *state.duration_ms.read();
                // En pistas cortas la mezcla dura como mucho un tercio de la pista.
                let fade_ms = state.config.read().crossfade_ms.min((dur / 3) as u32);
                let start = {
                    let c = ctx.lock();
                    fade_ms > 0
                        && !c.paused
                        && c.tail.is_none()
                        && !c.reverse
                        && !c.mem
                        && c.decoder.is_some()
                        && fade_ms >= 200
                        && c.position_ms() + fade_ms as u64 >= dur
                        && !dj_waiting(&c, &state)
                        && has_next_track(&state)
                };
                if start {
                    ctx.lock().begin_crossfade(fade_ms);
                    advance_track(&state, &ctx, &event_tx, &playing, &open_tx, &open_gen, 1);
                }
                // Gapless (sin mezcla): abrir la siguiente un poco antes del
                // final y encadenarla sin silencio.
                let gapless = {
                    let c = ctx.lock();
                    fade_ms == 0
                        && state.config.read().gapless
                        && !c.paused
                        && c.tail.is_none()
                        && !c.reverse
                        && !c.mem
                        && c.decoder.is_some()
                        && dur > GAPLESS_LEAD_MS * 2
                        && c.position_ms() + GAPLESS_LEAD_MS >= dur
                        && has_next_track(&state)
                };
                if gapless {
                    ctx.lock().begin_gapless();
                    advance_track(&state, &ctx, &event_tx, &playing, &open_tx, &open_gen, 1);
                }
            }

            if playing.load(Ordering::Acquire) {
                let at_end = ctx.lock().at_track_end();
                if at_end {
                    ctx.lock().eof = false;
                    advance_track(&state, &ctx, &event_tx, &playing, &open_tx, &open_gen, 1);
                }
            }

            if playing.load(Ordering::Acquire)
                && last_ui_tick.elapsed() >= Duration::from_millis(80)
            {
                last_ui_tick = Instant::now();
                let pos = ctx.lock().position_ms();
                *state.position_ms.write() = pos;
                let _ = event_tx.try_send(PlaybackEvent::PositionMs(pos));
                let spec = spectrum.lock().compute().to_vec();
                let _ = event_tx.try_send(PlaybackEvent::Spectrum(spec));
            }

            thread::sleep(Duration::from_millis(16));
        }
    }

    #[cfg(not(feature = "output"))]
    {
        let _ = (&spectrum, plugin_host);
        loop {
            match cmd_rx.recv() {
                Ok(PlayerCommand::Shutdown) | Err(_) => {
                    open_gen.fetch_add(1, Ordering::Release);
                    playing.store(false, Ordering::Release);
                    break;
                }
                Ok(cmd) => {
                    handle_command(cmd, &state, &ctx, &event_tx, &playing, &open_tx, &open_gen);
                    while let Ok(result) = open_rx.try_recv() {
                        apply_open_result(result, &state, &ctx, &event_tx, &playing, &open_gen);
                    }
                }
            }
        }
    }
}

fn handle_command(
    cmd: PlayerCommand,
    state: &Arc<PlayerStateMachine>,
    ctx: &Arc<Mutex<PlaybackContext>>,
    event_tx: &Sender<PlaybackEvent>,
    playing: &Arc<AtomicBool>,
    open_tx: &Sender<OpenResult>,
    open_gen: &Arc<AtomicU64>,
) {
    match cmd {
        PlayerCommand::Play => {
            let (need_load, reverse) = {
                let c = ctx.lock();
                // Sesión restaurada todavía abriéndose (CueTrack): no reabrir
                // desde 0; al terminar de abrir sigue en su posición y suena.
                (!c.is_loaded() && c.cue.is_none(), c.reverse_requested)
            };
            if need_load {
                if let Some(idx) = state.playlist.read().current_index() {
                    if let Some(entry) = state.playlist.read().entries().get(idx).cloned() {
                        start_open(state, open_tx, open_gen, entry.location, reverse);
                    }
                }
            }
            ctx.lock().paused = false;
            playing.store(true, Ordering::Release);
            *state.playback_state.write() = PlaybackState::Playing;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Playing));
        }
        PlayerCommand::Pause => {
            ctx.lock().paused = true;
            playing.store(false, Ordering::Release);
            *state.playback_state.write() = PlaybackState::Paused;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Paused));
        }
        PlayerCommand::Stop => {
            {
                let mut ctx = ctx.lock();
                ctx.cancel_crossfade();
                ctx.clear_dj();
                ctx.decoder = None;
                ctx.paused = false;
                ctx.reverse = false;
                ctx.mem = false;
                ctx.keep_position_gen = None;
                ctx.pcm_buffer.clear();
                ctx.read_offset = 0;
                ctx.eof = false;
                ctx.converter.reset();
            }
            playing.store(false, Ordering::Release);
            *state.position_ms.write() = 0;
            *state.playback_state.write() = PlaybackState::Stopped;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Stopped));
        }
        PlayerCommand::SeekMs(ms) => {
            let ms = ms.max(0) as u64;
            ctx.lock().cancel_crossfade();
            let _ = ctx.lock().seek_ms(ms);
            *state.position_ms.write() = ms;
        }
        PlayerCommand::SeekRelativeMs(delta) => {
            let new_pos = (ctx.lock().position_ms() as i64 + delta).max(0) as u64;
            let _ = ctx.lock().seek_ms(new_pos);
            *state.position_ms.write() = new_pos;
        }
        PlayerCommand::CueTrack(location, ms) => {
            let reverse = ctx.lock().reverse_requested;
            let gen = start_open(state, open_tx, open_gen, location, reverse);
            {
                let mut c = ctx.lock();
                c.paused = true;
                c.cue = Some((gen, ms));
            }
            playing.store(false, Ordering::Release);
            *state.position_ms.write() = ms;
            *state.playback_state.write() = PlaybackState::Paused;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Paused));
        }
        PlayerCommand::LoadTrack(location) => {
            ctx.lock().cancel_crossfade();
            ctx.lock().clear_dj();
            let reverse = ctx.lock().reverse_requested;
            start_open(state, open_tx, open_gen, location, reverse);
            ctx.lock().paused = false;
            playing.store(true, Ordering::Release);
            *state.playback_state.write() = PlaybackState::Playing;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Playing));
        }
        PlayerCommand::Next => {
            let fade = manual_fade_ms(state, ctx, playing);
            ctx.lock().cancel_crossfade();
            ctx.lock().clear_dj();
            if let Some(ms) = fade.filter(|_| has_next_track(state) || *state.repeat.read() == RepeatMode::One) {
                ctx.lock().begin_crossfade(ms);
            }
            advance_track(state, ctx, event_tx, playing, open_tx, open_gen, 1);
        }
        PlayerCommand::PlayTrack(location) => {
            let fade = manual_fade_ms(state, ctx, playing);
            ctx.lock().cancel_crossfade();
            ctx.lock().clear_dj();
            if let Some(ms) = fade {
                ctx.lock().begin_crossfade(ms);
            }
            let reverse = ctx.lock().reverse_requested;
            start_open(state, open_tx, open_gen, location, reverse);
            ctx.lock().paused = false;
            playing.store(true, Ordering::Release);
            *state.playback_state.write() = PlaybackState::Playing;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Playing));
        }
        PlayerCommand::SetPlaybackRate(rate) => {
            let mut c = ctx.lock();
            c.converter.set_rate(rate);
            // En plena mezcla DJ la velocidad pedida es la de la entrante
            // (la que suena como principal): la saliente la sigue.
            if let Some(ratio) = c.beat_sync.as_mut().map(|b| {
                b.base_rate = rate;
                b.tempo_ratio
            }) {
                if let Some(tail) = c.tail.as_mut() {
                    tail.converter.set_rate(rate / ratio);
                }
            }
            // La entrante preparada sigue el pulso de la saliente.
            if let (Some(arm), Some(next)) = (c.dj_arm, c.dj_next.as_mut()) {
                next.converter.set_rate(rate * arm.tempo_ratio);
            }
        }
        PlayerCommand::SetDjPlan(plan) => {
            let mut c = ctx.lock();
            if c.dj_plan != plan {
                c.clear_dj();
                c.dj_plan = plan;
            }
        }
        PlayerCommand::SetReverse(on) => {
            let location = {
                let playlist = state.playlist.read();
                playlist.current_index().and_then(|index| {
                    playlist
                        .entries()
                        .get(index)
                        .map(|entry| entry.location.clone())
                })
            };
            let reload = {
                let mut c = ctx.lock();
                c.reverse_requested = on;
                if c.mem && !c.pcm_buffer.is_empty() {
                    // Pista ya en memoria: solo cambia el sentido de lectura.
                    c.reverse = on;
                    c.keep_position_gen = None;
                    return;
                }
                // Solo se reabre si hay una pista sonando/pausada y el modo cambia;
                // con el reproductor parado se aplica en el próximo Play.
                c.is_loaded() && c.reverse != on
            };
            if let (true, Some(location)) = (reload, location) {
                // La pista actual sigue sonando hasta que la nueva esté lista;
                // al instalarla se conserva la posición en ese momento.
                let gen = start_open(state, open_tx, open_gen, location, on);
                ctx.lock().keep_position_gen = Some(gen);
            }
        }
        PlayerCommand::SetPitchLock(enabled) => {
            ctx.lock().converter.set_pitch_lock(enabled);
        }
        PlayerCommand::SetTranspose(st) => {
            ctx.lock().converter.set_transpose(st as f64);
        }
        PlayerCommand::SetStretchQuality(q) => {
            ctx.lock()
                .converter
                .set_quality(crate::convert::StretchQuality::from_index(q));
        }
        PlayerCommand::SetNormalizationGainDb(db) => {
            state.config.write().normalization_gain_db = db.clamp(-30.0, 30.0);
        }
        PlayerCommand::SetCrossfadeMs(ms) => {
            state.config.write().crossfade_ms = ms;
        }
        PlayerCommand::Previous => {
            let fade = manual_fade_ms(state, ctx, playing);
            ctx.lock().cancel_crossfade();
            ctx.lock().clear_dj();
            if let Some(ms) = fade {
                // Con Mix activo, Anterior va directo a la pista anterior
                // con mezcla (no vuelve al inicio de la actual).
                let has_prev = state.playlist.read().clone().prev_index().is_some();
                if has_prev {
                    ctx.lock().begin_crossfade(ms);
                    advance_track(state, ctx, event_tx, playing, open_tx, open_gen, -1);
                } else {
                    let _ = ctx.lock().seek_ms(0);
                }
            } else if ctx.lock().position_ms() > 3000 {
                let _ = ctx.lock().seek_ms(0);
            } else {
                advance_track(state, ctx, event_tx, playing, open_tx, open_gen, -1);
            }
        }
        _ => {}
    }
}

fn start_open(
    state: &Arc<PlayerStateMachine>,
    open_tx: &Sender<OpenResult>,
    open_gen: &Arc<AtomicU64>,
    location: MediaLocation,
    reverse: bool,
) -> u64 {
    let gen = open_gen.fetch_add(1, Ordering::AcqRel) + 1;
    let open_tx = open_tx.clone();
    let state = Arc::clone(state);
    thread::Builder::new()
        .name("rustamp-decode-open".into())
        .spawn(move || {
            let playlist_title = state
                .playlist
                .read()
                .entries()
                .iter()
                .find(|e| e.location == location)
                .map(|e| e.title.clone());
            let title_fallback = playlist_title.unwrap_or_else(|| match &location {
                MediaLocation::Local(p) => {
                    read_title(p).unwrap_or_else(|_| p.display().to_string())
                }
                MediaLocation::Cue(t) => t.display(),
                MediaLocation::Remote(url) => url
                    .rsplit('/')
                    .find(|s| !s.is_empty() && *s != "view")
                    .unwrap_or("Remote Media")
                    .to_string(),
            });
            match AudioDecoder::open(location.clone()) {
                Ok(mut decoder) => {
                    let reversed = reverse.then(|| decode_reversed(&mut decoder));
                    let _ = open_tx.send(OpenResult::Ok {
                        gen,
                        location,
                        decoder,
                        title: title_fallback,
                        reversed,
                    });
                }
                Err(e) => {
                    let _ = open_tx.send(OpenResult::Err {
                        gen,
                        error: e.to_string(),
                    });
                }
            }
        })
        .expect("spawn decode-open thread");
    gen
}

fn apply_open_result(
    result: OpenResult,
    state: &Arc<PlayerStateMachine>,
    ctx: &Arc<Mutex<PlaybackContext>>,
    event_tx: &Sender<PlaybackEvent>,
    playing: &Arc<AtomicBool>,
    open_gen: &Arc<AtomicU64>,
) {
    let current = open_gen.load(Ordering::Acquire);
    match result {
        OpenResult::Ok {
            gen,
            location,
            decoder,
            title,
            reversed,
        } => {
            if gen != current {
                return; // superseded
            }
            let (duration_ms, title) = {
                let mut c = ctx.lock();
                let keep = c.keep_position_gen == Some(gen);
                let prev_ms = c.position_ms();
                c.keep_position_gen = None;
                let cue = c.cue.take().filter(|(g, _)| *g == gen).map(|(_, ms)| ms);
                if !keep {
                    c.clear_dj();
                }
                let result = c.install_decoder(decoder, title, reversed);
                if let Some(ms) = cue {
                    let _ = c.seek_ms(ms);
                    *state.position_ms.write() = c.position_ms();
                } else if keep {
                    // Cambio de sentido: seguir desde donde estaba.
                    c.continue_at_ms(prev_ms);
                    *state.position_ms.write() = prev_ms;
                } else {
                    // Pista nueva (siguiente, doble clic…): empieza a sonar.
                    c.paused = false;
                    *state.position_ms.write() = c.position_ms();
                }
                result
            };
            *state.duration_ms.write() = duration_ms;
            *state.current_location.write() = Some(location.clone());
            let index = state.playlist.read().current_index().unwrap_or(0);
            if let Some(entry) = state.playlist.write().entries_mut().get_mut(index) {
                if entry.location == location {
                    entry.title = title.clone();
                    entry.duration_ms = Some(duration_ms);
                }
            }
            let paused = ctx.lock().paused;
            playing.store(!paused, Ordering::Release);
            let _ = event_tx.send(PlaybackEvent::TrackChanged {
                index,
                location,
                title,
                duration_ms,
            });
        }
        OpenResult::Err { gen, error } => {
            if gen != current {
                return;
            }
            let _ = event_tx.send(PlaybackEvent::Error(error));
        }
    }
}

/// Hay pista siguiente para solapar (sin cambiar el estado de la lista).
/// Duración máxima de la mezcla en un cambio manual (Siguiente, Anterior,
/// doble clic): con mezclas largas (p. ej. 30 s) un salto manual se haría
/// esperar demasiado.
pub const MANUAL_FADE_MAX_MS: u32 = 4000;

/// Si hay que mezclar en un cambio manual: Mix activo y algo sonando.
fn manual_fade_ms(state: &Arc<PlayerStateMachine>, ctx: &Arc<Mutex<PlaybackContext>>, playing: &Arc<AtomicBool>) -> Option<u32> {
    let cf = state.config.read().crossfade_ms;
    if cf == 0 || !playing.load(Ordering::Acquire) {
        return None;
    }
    let c = ctx.lock();
    if c.paused || c.reverse || c.mem || c.decoder.is_none() {
        return None;
    }
    Some(cf.clamp(200, MANUAL_FADE_MAX_MS))
}

/// Gapless: cuánto antes del final se abre la pista siguiente.
const GAPLESS_LEAD_MS: u64 = 1500;

fn has_next_track(state: &Arc<PlayerStateMachine>) -> bool {
    let repeat = *state.repeat.read();
    if repeat == RepeatMode::One {
        return true;
    }
    // Lo mismo que hará `advance_track`: antes, con aleatorio se suponía que
    // siempre había siguiente; al final del orden aleatorio la mezcla empezaba,
    // no había pista nueva y se paraba todo 30 s antes del final.
    state.playlist.read().has_next(repeat == RepeatMode::All)
}

/// Hay una mezcla DJ por venir para la pista actual: la mezcla normal espera.
fn dj_waiting(c: &PlaybackContext, state: &Arc<PlayerStateMachine>) -> bool {
    let Some(plan) = c.dj_plan.as_ref() else { return false };
    if c.dj_missed {
        return false;
    }
    state.current_location.read().as_ref() == Some(&plan.out_location)
        && (c.position_ms() as f64) < plan.out_start_ms + DJ_MAX_LATE_MS + 500.0
}

/// La entrante de una mezcla DJ ya suena: avanzar la lista y avisar.
fn dj_track_started(state: &Arc<PlayerStateMachine>, event_tx: &Sender<PlaybackEvent>, meta: DjNextMeta) {
    let index = {
        let repeat = *state.repeat.read();
        let mut pl = state.playlist.write();
        let mut probe = pl.clone();
        let next = match repeat {
            RepeatMode::One => probe.current_index(),
            RepeatMode::All => probe.next_index(true),
            RepeatMode::Off => probe.next_index(false),
        };
        let idx = next
            .filter(|i| pl.entries().get(*i).map(|e| &e.location) == Some(&meta.location))
            .or_else(|| pl.entries().iter().position(|e| e.location == meta.location));
        if let Some(i) = idx {
            if next == Some(i) {
                let _ = pl.next_index(*state.repeat.read() == RepeatMode::All);
            }
            pl.set_current(i);
            if let Some(entry) = pl.entries_mut().get_mut(i) {
                entry.duration_ms = Some(meta.duration_ms);
            }
        }
        idx.unwrap_or(0)
    };
    *state.duration_ms.write() = meta.duration_ms;
    *state.current_location.write() = Some(meta.location.clone());
    let title = state
        .playlist
        .read()
        .entries()
        .get(index)
        .map(|e| e.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or(meta.title);
    let _ = event_tx.send(PlaybackEvent::DjMixStarted { rate: meta.rate });
    let _ = event_tx.send(PlaybackEvent::TrackChanged {
        index,
        location: meta.location,
        title,
        duration_ms: meta.duration_ms,
    });
}

fn advance_track(
    state: &Arc<PlayerStateMachine>,
    ctx: &Arc<Mutex<PlaybackContext>>,
    event_tx: &Sender<PlaybackEvent>,
    playing: &Arc<AtomicBool>,
    open_tx: &Sender<OpenResult>,
    open_gen: &Arc<AtomicU64>,
    direction: i32,
) {
    let repeat = *state.repeat.read();
    let next_idx = {
        let mut pl = state.playlist.write();
        if direction > 0 {
            match repeat {
                RepeatMode::One => pl.current_index(),
                RepeatMode::All => pl.next_index(true),
                RepeatMode::Off => pl.next_index(false),
            }
        } else {
            pl.prev_index()
        }
    };

    if let Some(idx) = next_idx {
        state.playlist.write().set_current(idx);
        if let Some(entry) = state.playlist.read().entries().get(idx).cloned() {
            let reverse = ctx.lock().reverse_requested;
            start_open(state, open_tx, open_gen, entry.location, reverse);
            playing.store(true, Ordering::Release);
        }
    } else {
        if ctx.lock().restore_tail() {
            // Seguro: si una mezcla empezó sin siguiente, no cortar la pista.
            return;
        }
        playing.store(false, Ordering::Release);
        *state.playback_state.write() = PlaybackState::Stopped;
        let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Stopped));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pista sintética: 1000 frames mono a 1000 Hz (1 s); el valor de cada
    /// frame es su índice en la pista hacia delante.
    fn reversed_ctx() -> PlaybackContext {
        let forward: Vec<f32> = (0..1000).map(|i| i as f32).collect();
        let mut ctx = PlaybackContext::new();
        ctx.install_reversed(ReversedPcm {
            pcm: reverse_interleaved_frames(&forward, 1),
            rate: 1000,
            channels: 1,
        });
        ctx
    }

    /// Pista en memoria hacia delante con un valor constante.
    fn constant_ctx(value: f32, frames: usize) -> PlaybackContext {
        let forward = vec![value; frames];
        let mut ctx = PlaybackContext::new();
        ctx.set_output_format(1000, 1);
        ctx.install_reversed(ReversedPcm {
            pcm: reverse_interleaved_frames(&forward, 1),
            rate: 1000,
            channels: 1,
        });
        ctx.reverse = false;
        ctx.continue_at_ms(0);
        ctx
    }

    #[test]
    fn gapless_plays_tail_to_the_end_then_next_without_silence() {
        // A (1.0) con 100 frames por sonar; B (0.5) ya abierta.
        let mut ctx = constant_ctx(1.0, 1000);
        ctx.continue_at_ms(900);
        ctx.begin_gapless();
        {
            // La saliente sigue leyendo su pista en memoria.
            let t = ctx.tail.as_mut().unwrap();
            t.mem = true;
            t.reverse_total_frames = 1000;
        }
        // Mientras B no está, solo suena A, sin fundido.
        let first = ctx.read_mixed_frames(40);
        assert!(first.iter().all(|v| (*v - 1.0).abs() < 1e-6), "A cambió: {:?}", &first[..4]);
        let b = constant_ctx(0.5, 3000);
        let PlaybackContext { pcm_buffer, reverse_total_frames, .. } = b;
        ctx.pcm_buffer = pcm_buffer;
        ctx.reverse_total_frames = reverse_total_frames;
        ctx.mem = true;
        ctx.reverse = false;
        ctx.position_samples = 0;
        ctx.converter.configure(1000, 1, 1000, 1);
        // Quedan 60 frames de A: el bloque de 100 es A y luego B, sin ceros.
        let block = ctx.read_mixed_frames(100);
        assert_eq!(block.len(), 100);
        assert!(block.iter().all(|v| *v > 0.4), "hueco: {:?}", block);
        assert!((block[0] - 1.0).abs() < 1e-6);
        assert!((block[99] - 0.5).abs() < 1e-6, "B debe entrar entera, sin fundido: {:?}", &block[55..70]);
        assert!(ctx.tail.is_none());
    }

    /// Regresión (0.5.2): aleatorio sin repetir, pista actual al final del
    /// orden aleatorio, Mix + BPM sync + pitch: la mezcla no debe empezar.
    #[test]
    fn no_crossfade_without_next_track_in_shuffle() {
        let state = Arc::new(PlayerStateMachine::new());
        {
            let mut pl = state.playlist.write();
            pl.add_paths(["/a.mp3", "/b.mp3", "/c.mp3"].iter().map(std::path::PathBuf::from));
            pl.set_shuffle(true);
            pl.set_current(0);
        }
        // Ir hasta la última del orden aleatorio.
        loop {
            let mut probe = state.playlist.read().clone();
            match probe.next_index(false) {
                Some(i) => {
                    state.playlist.write().set_current(i);
                }
                None => break,
            }
        }
        assert!(!has_next_track(&state), "al final del orden aleatorio no hay siguiente");
        *state.repeat.write() = RepeatMode::All;
        assert!(has_next_track(&state));
    }

    /// Si aun así la mezcla empezó sin pista siguiente, la saliente sigue.
    #[test]
    fn crossfade_without_next_restores_the_playing_track() {
        let mut ctx = constant_ctx(0.5, 48_000);
        ctx.converter.set_rate(0.83);
        ctx.converter.set_pitch_lock(true);
        let before = ctx.position_samples;
        ctx.begin_crossfade(30_000);
        assert!(ctx.decoder.is_none() && ctx.tail.is_some());
        assert!(ctx.restore_tail());
        assert!(ctx.tail.is_none() && ctx.fade_in.is_none());
        assert_eq!(ctx.position_samples, before);
        assert!((ctx.converter.rate() - 0.83).abs() < 1e-9 && ctx.converter.pitch_lock());
    }

    #[test]
    fn crossfade_overlaps_both_tracks_without_gaps() {
        // Pista A (valor 1.0) a 1.5 s del final; mezcla de 500 ms.
        let mut ctx = constant_ctx(1.0, 3000);
        ctx.continue_at_ms(1000);
        ctx.begin_crossfade(500);
        // Mientras se abre la siguiente, A sigue sonando (sin silencio).
        let opening = ctx.read_mixed_frames(50);
        assert!(opening.iter().all(|v| *v > 0.9), "hueco al abrir: {:?}", &opening[..5]);
        // Llega B (valor 0.5) y entra subiendo.
        let b = constant_ctx(0.5, 3000);
        let PlaybackContext { pcm_buffer, reverse_total_frames, .. } = b;
        ctx.pcm_buffer = pcm_buffer;
        ctx.reverse_total_frames = reverse_total_frames;
        ctx.mem = true;
        ctx.reverse = false;
        ctx.position_samples = 0;
        ctx.converter.configure(1000, 1, 1000, 1);
        let mut min_level = f32::MAX;
        for _ in 0..12 {
            let chunk = ctx.read_mixed_frames(50);
            assert_eq!(chunk.len(), 50);
            for v in chunk {
                min_level = min_level.min(v);
            }
        }
        // Potencia constante: nunca baja a silencio durante la mezcla.
        assert!(min_level > 0.45, "bajón en la mezcla: {min_level}");
        assert!(ctx.tail.is_none(), "la saliente termina al acabar el fundido");
        assert!(ctx.fade_in.is_none());
        let after = ctx.read_mixed_frames(20);
        assert!(after.iter().all(|v| (*v - 0.5).abs() < 1e-6), "{after:?}");
    }

    #[test]
    fn reverse_offset_maps_forward_position() {
        assert_eq!(reverse_offset_for_position(1000, 0), 1000);
        assert_eq!(reverse_offset_for_position(1000, 1000), 0);
        assert_eq!(reverse_offset_for_position(1000, 250), 750);
        // Fuera de rango: se recorta al principio del buffer.
        assert_eq!(reverse_offset_for_position(1000, 5000), 0);
    }

    #[test]
    fn reversed_track_starts_at_the_end_and_position_goes_down() {
        let mut ctx = reversed_ctx();
        assert_eq!(ctx.position_ms(), 1000);
        let read = ctx.read_source_frames(100);
        assert_eq!(read.first(), Some(&999.0));
        assert_eq!(read.last(), Some(&900.0));
        assert_eq!(ctx.position_ms(), 900);
    }

    #[test]
    fn seek_in_reverse_continues_backward_from_that_point() {
        let mut ctx = reversed_ctx();
        ctx.seek_ms(250).unwrap();
        assert_eq!(ctx.position_ms(), 250);
        let read = ctx.read_source_frames(10);
        // Desde 250 ms hacia atrás: frames 249, 248, … 240.
        assert_eq!(read.first(), Some(&249.0));
        assert_eq!(read.last(), Some(&240.0));
        assert_eq!(ctx.position_ms(), 240);
    }

    #[test]
    fn reverse_buffer_is_kept_so_seeking_back_still_works() {
        let mut ctx = reversed_ctx();
        // Leer más de la mitad no debe descartar el buffer invertido.
        ctx.read_source_frames(800);
        assert_eq!(ctx.position_ms(), 200);
        ctx.seek_ms(900).unwrap();
        let read = ctx.read_source_frames(1);
        assert_eq!(read, vec![899.0]);
    }

    #[test]
    fn toggling_direction_in_memory_is_continuous() {
        let mut ctx = reversed_ctx();
        ctx.continue_at_ms(500);
        let back = ctx.read_source_frames(100);
        assert_eq!(back.first(), Some(&499.0));
        assert_eq!(back.last(), Some(&400.0));
        // Quitar la reversa: sigue hacia delante desde el mismo punto.
        ctx.reverse = false;
        let fwd = ctx.read_source_frames(100);
        assert_eq!(fwd.first(), Some(&400.0));
        assert_eq!(fwd.last(), Some(&499.0));
        assert_eq!(ctx.position_ms(), 500);
        // Y otra vez hacia atrás.
        ctx.reverse = true;
        let back2 = ctx.read_source_frames(10);
        assert_eq!(back2.first(), Some(&499.0));
    }

    #[test]
    fn forward_in_memory_reaches_the_end() {
        let mut ctx = reversed_ctx();
        ctx.reverse = false;
        ctx.continue_at_ms(990);
        let fwd = ctx.read_source_frames(100);
        assert_eq!(fwd.len(), 10);
        assert!(ctx.source_exhausted());
    }

    #[test]
    fn reverse_reaches_the_start_and_ends() {
        let mut ctx = reversed_ctx();
        ctx.read_source_frames(1000);
        assert_eq!(ctx.position_ms(), 0);
        assert!(ctx.read_source_frames(10).is_empty());
        assert_eq!(ctx.position_ms(), 0);
    }
}

/// Render sin dispositivo de una mezcla DJ (verificación y pruebas).
pub struct DjRender {
    /// Mono a `rate` Hz, desde el seek de la saliente.
    pub samples: Vec<f32>,
    pub rate: u32,
    /// Muestra en la que empezó la mezcla.
    pub mix_start: Option<usize>,
    /// Estéreo intercalado (lo que iría a la tarjeta).
    pub stereo: Vec<f32>,
    /// Tiempo de CPU de cada bloque de 441 cuadros (µs).
    pub block_us: Vec<u32>,
    /// Velocidad de la principal en cada bloque.
    pub block_rate: Vec<f64>,
}

/// Renderiza la mezcla DJ `plan` exactamente como el callback de audio
/// (mismo conversor, disparo y ajuste fino), sin tarjeta de sonido.
#[allow(clippy::too_many_arguments)]
pub fn render_dj_mix(
    out_path: &std::path::Path,
    in_path: &std::path::Path,
    plan: &DjPlan,
    rate: f64,
    pitch_lock: bool,
    seek_ms: u64,
    seconds: f64,
    solo: DjSolo,
) -> Result<DjRender, String> {
    let dst = 48_000u32;
    let mut ctx = PlaybackContext::new();
    ctx.set_output_format(dst, 2);
    ctx.converter.set_pitch_lock(pitch_lock);
    ctx.converter.set_rate(rate);
    ctx.solo = solo;
    let dec = AudioDecoder::open(MediaLocation::local(out_path)).map_err(|e| e.to_string())?;
    ctx.install_decoder(dec, "out".into(), None);
    ctx.seek_ms(seek_ms)?;
    ctx.dj_plan = Some(plan.clone());
    let conv = DjConvSettings {
        output_rate: dst,
        output_channels: 2,
        rate: rate * plan.tempo_ratio,
        pitch_lock,
        quality: ctx.converter.quality(),
        transpose: 0.0,
    };
    let (next, meta) = prepare_dj_next(MediaLocation::local(in_path), plan.in_start_ms, conv)
        .ok_or("no se pudo preparar la entrante")?;
    let sr = ctx.sample_rate as f64;
    ctx.dj_arm = Some(DjArm {
        out_start_src: plan.out_start_ms * sr / 1000.0,
        fade_track_src: plan.fade_track_ms * sr / 1000.0,
        max_late_src: DJ_MAX_LATE_MS * sr / 1000.0,
        tempo_ratio: plan.tempo_ratio,
        bass_swap: plan.bass_swap,
    });
    ctx.dj_next = Some(Box::new(next));
    ctx.dj_next_meta = Some(meta);
    let total = (seconds * dst as f64) as usize;
    let mut samples = Vec::with_capacity(total);
    let mut mix_start = None;
    let mut stereo = Vec::with_capacity(total * 2);
    let mut block_us = Vec::new();
    let mut block_rate = Vec::new();
    while samples.len() < total {
        let t0 = std::time::Instant::now();
        let block = ctx.read_mixed_frames(441);
        block_us.push(t0.elapsed().as_micros() as u32);
        block_rate.push(ctx.converter.rate());
        if mix_start.is_none() && ctx.dj_mixed {
            mix_start = Some(samples.len());
        }
        samples.extend(block.chunks(2).map(|f| 0.5 * (f[0] + f[1])));
        stereo.extend_from_slice(&block);
    }
    Ok(DjRender { samples, rate: dst, mix_start, stereo, block_us, block_rate })
}

/// Modo DJ de punta a punta con el conversor real: los pulsos de la saliente
/// y la entrante caen juntos (±10 ms) en la salida.
#[cfg(test)]
mod dj_tests {
    use super::*;

    /// WAV 16 bits estéreo con golpes (ruido que decae) en cada pulso.
    pub(crate) fn click_wav(path: &std::path::Path, rate: u32, bpm: f64, offset: f64, seconds: f64) {
        let n = (seconds * rate as f64) as usize;
        let mut x = vec![0f32; n];
        let p = 60.0 / bpm;
        let mut k = 0;
        let mut seed = 12345u32;
        loop {
            let t0 = offset + k as f64 * p;
            if t0 >= seconds {
                break;
            }
            let i0 = (t0 * rate as f64).round() as usize;
            for j in 0..(rate as usize / 10) {
                if i0 + j >= n {
                    break;
                }
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let noise = ((seed >> 16) as f32 / 32768.0) - 1.0;
                let t = j as f32 / rate as f32;
                x[i0 + j] += 0.7 * noise * (-t * 50.0).exp();
            }
            k += 1;
        }
        let mut bytes = Vec::new();
        let data_len = (n * 4) as u32;
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for v in x {
            let s = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
            bytes.extend_from_slice(&s.to_le_bytes());
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
    }

    pub(crate) fn render_dj(
        out_path: &std::path::Path,
        in_path: &std::path::Path,
        plan: &DjPlan,
        rate: f64,
        pitch_lock: bool,
        seek_ms: u64,
        seconds: f64,
    ) -> (Vec<f32>, bool) {
        let r = render_dj_mix(out_path, in_path, plan, rate, pitch_lock, seek_ms, seconds, DjSolo::Both).unwrap();
        (r.samples, r.mix_start.is_some())
    }

    /// Inicio de cada golpe (s): la primera muestra audible tras ≥20 ms de
    /// silencio (independiente del volumen, que cambia con el fundido).
    pub(crate) fn onsets(x: &[f32], rate: f64) -> Vec<f64> {
        let need = (rate * 0.02) as usize;
        let confirm = (rate * 0.01) as usize;
        let mut out = Vec::new();
        let mut quiet = 0usize;
        let mut i = 0;
        while i < x.len() {
            let a = x[i].abs();
            if a >= 3e-4 && quiet >= need {
                // Empieza actividad: es un golpe si sube de verdad pronto.
                if x[i..(i + confirm).min(x.len())].iter().any(|v| v.abs() > 3e-3) {
                    out.push(i as f64 / rate);
                }
            }
            if a < 3e-4 {
                quiet += 1;
            } else {
                quiet = 0;
            }
            i += 1;
        }
        out
    }

    fn check(rate: f64, pitch_lock: bool, in_sr: u32, out_sr: u32) {
        check_bpm(rate, pitch_lock, in_sr, out_sr, 100.0, 96.0);
    }

    fn check_bpm(rate: f64, pitch_lock: bool, in_sr: u32, out_sr: u32, out_bpm: f64, in_bpm: f64) {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.wav");
        let b = dir.path().join("b.wav");
        let sa = dir.path().join("sa.wav");
        let sb = dir.path().join("sb.wav");
        click_wav(&a, out_sr, out_bpm, 0.25, 40.0);
        click_wav(&b, in_sr, in_bpm, 0.4, 40.0);
        click_wav(&sa, out_sr, 1.0, 100.0, 40.0); // silencio
        click_wav(&sb, in_sr, 1.0, 100.0, 40.0);
        let (po, pi) = (60.0 / out_bpm, 60.0 / in_bpm);
        let plan = DjPlan {
            out_location: MediaLocation::local(&a),
            in_location: MediaLocation::local(&b),
            out_start_ms: (0.25 + 40.0 * po) * 1000.0,
            in_start_ms: (0.4 + 8.0 * pi) * 1000.0,
            tempo_ratio: pi / po,
            fade_track_ms: 16.0 * po * 1000.0,
            bass_swap: false,
            out_beats: (0..=18).map(|k| 0.25 + (39 + k) as f64 * po).collect(),
            in_beats: (0..=18).map(|k| 0.4 + (7 + k) as f64 * pi).collect(),
        };
        let seek = 20_000u64;
        let secs = 16.0;
        // Solo la saliente (entrante muda) y solo la entrante.
        let mut p1 = plan.clone();
        p1.in_location = MediaLocation::local(&sb);
        let (o, started) = render_dj(&a, &sb, &p1, rate, pitch_lock, seek, secs);
        assert!(started);
        let (i, _) = render_dj(&sa, &b, &plan, rate, pitch_lock, seek, secs);
        let to = onsets(&o, 48_000.0);
        let ti = onsets(&i, 48_000.0);
        eprintln!("onsets out {} in {}", to.len(), ti.len());
        assert!(ti.len() >= 8, "golpes de la entrante: {}", ti.len());
        let mut worst = 0.0f64;
        let mut errs = Vec::new();
        for t in &ti {
            let near = to.iter().copied().min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs())).unwrap();
            // Solo los golpes de la saliente que aún suenan (durante la mezcla).
            if (near - t).abs() < 0.2 {
                errs.push((t - near) * 1000.0);
                worst = worst.max((t - near).abs());
            }
        }
        eprintln!("rate {rate} pitch {pitch_lock} {out_sr}->{in_sr}: errores ms {:?}", errs.iter().map(|e| (e * 10.0).round() / 10.0).collect::<Vec<_>>());
        assert!(errs.len() >= 6, "pocos golpes comparables: {errs:?}");
        let mean_abs = errs.iter().map(|e| e.abs()).sum::<f64>() / errs.len() as f64;
        if pitch_lock {
            // El time-stretch (WSOLA) mueve cada golpe hasta ±10 ms por su
            // cuenta; de media tiene que quedar centrado.
            assert!(mean_abs < 4.0 && worst < 0.012, "desfase medio {mean_abs:.1} ms, peor {:.1} ms", worst * 1000.0);
        } else {
            assert!(worst < 0.001, "desfase {:.1} ms", worst * 1000.0);
        }
    }

    #[test]
    fn dj_mix_aligns_beats_plain() {
        check_bpm(1.0, false, 48_000, 48_000, 100.0, 100.0);
        check(1.0, false, 48_000, 48_000);
    }

    #[test]
    fn dj_mix_aligns_beats_with_bpm_sync_and_pitch() {
        // BPM sync (0.99×) + pitch fijo, y frecuencias distintas.
        check(0.99, true, 44_100, 48_000);
        check(1.03, true, 48_000, 44_100);
    }
}
