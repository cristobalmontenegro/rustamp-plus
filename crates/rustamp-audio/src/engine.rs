use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver, Sender};
use parking_lot::Mutex;
use rustamp_core::eq::Equalizer;
use rustamp_core::events::{PlaybackEvent, PlaybackState, PlayerCommand, RepeatMode};
use rustamp_core::media_location::MediaLocation;
use rustamp_core::metadata::read_title;
use rustamp_core::player::PlayerStateMachine;
use rustamp_plugin_host::PluginHost;

use crate::convert::OutputConverter;
use crate::decoder::{buffer_to_interleaved_f32, AudioDecoder};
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
    while let Ok(Some(buf)) = decoder.next_buffer() {
        let spec = *buf.spec();
        if spec.rate != 0 {
            rate = spec.rate;
        }
        ch = spec.channels.count().max(1);
        let interleaved = buffer_to_interleaved_f32(&buf);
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
    /// Frames de la pista invertida (solo en reversa).
    reverse_total_frames: u64,
    /// Apertura (gen) que debe conservar la posición actual al instalarse
    /// (cambio de sentido a mitad de pista).
    keep_position_gen: Option<u64>,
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
            reverse_total_frames: 0,
            keep_position_gen: None,
        }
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
        self.decoder.is_some() || (self.reverse && !self.pcm_buffer.is_empty())
    }

    /// Install an already-opened decoder. Opening remote media must happen
    /// *outside* the playback mutex so the cpal callback never blocks on network.
    fn install_decoder(
        &mut self,
        decoder: AudioDecoder,
        title: String,
        reversed: Option<ReversedPcm>,
    ) -> (u64, String) {
        let duration_ms = decoder.duration_ms;
        let sample_rate = decoder.spec.rate;
        let channels = decoder.spec.channels.count().max(1);
        self.position_samples = 0;
        self.paused = false;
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
        self.sample_rate = reversed.rate.max(1);
        self.channels = ch;
        self.reverse_total_frames = (reversed.pcm.len() / ch) as u64;
        self.pcm_buffer = reversed.pcm;
        self.read_offset = 0;
        self.position_samples = self.reverse_total_frames;
        self.eof = true;
        self.reverse = true;
        self.converter.configure(
            self.sample_rate,
            ch,
            self.output_rate.max(1),
            self.output_channels.max(1),
        );
        self.converter.reset();
    }

    fn seek_ms(&mut self, ms: u64) -> Result<(), String> {
        if self.reverse {
            // `ms` es la posición en la pista (hacia delante); en el buffer
            // invertido corresponde a `total - pos`.
            let frame = self.channels.max(1);
            let total = self.reverse_total_frames;
            let target = (ms * self.sample_rate as u64 / 1000).min(total);
            self.position_samples = target;
            self.read_offset = reverse_offset_for_position(total, target) as usize * frame;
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
        match decoder.next_buffer() {
            Ok(Some(buf)) => {
                let spec = *buf.spec();
                let rate = spec.rate;
                let channels = spec.channels.count().max(1);
                let interleaved = buffer_to_interleaved_f32(&buf);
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
        self.eof
            && self.pcm_buffer.len() <= self.read_offset
            && self.converter.is_drained()
    }

    fn read_source_frames(&mut self, frame_count: usize) -> Vec<f32> {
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
        if self.reverse {
            // El buffer invertido es la pista entera: no se descarta lo leído
            // (hace falta para hacer seek) y la posición retrocede.
            self.position_samples = self.position_samples.saturating_sub(frames_read as u64);
        } else {
            if self.read_offset > self.pcm_buffer.len() / 2 {
                self.pcm_buffer.drain(..self.read_offset);
                self.read_offset = 0;
            }
            self.position_samples += frames_read as u64;
        }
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
        if self.eof && self.pcm_buffer.len() <= self.read_offset {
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

                    let mut samples = ctx.read_output_frames(frame_count);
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
                        if last_fade_ms > 0 {
                            let dur = *state_cb.duration_ms.read();
                            let pos = ctx.position_ms();
                            let fade = last_fade_ms as f64;
                            let head = (pos as f64 / fade).min(1.0);
                            let tail = ((dur.saturating_sub(pos)) as f64 / fade).min(1.0);
                            let gain = head.min(tail).clamp(0.0, 1.0) as f32;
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
                (!c.is_loaded(), c.reverse_requested)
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
                ctx.decoder = None;
                ctx.paused = false;
                ctx.reverse = false;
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
            let _ = ctx.lock().seek_ms(ms);
            *state.position_ms.write() = ms;
        }
        PlayerCommand::SeekRelativeMs(delta) => {
            let new_pos = (ctx.lock().position_ms() as i64 + delta).max(0) as u64;
            let _ = ctx.lock().seek_ms(new_pos);
            *state.position_ms.write() = new_pos;
        }
        PlayerCommand::LoadTrack(location) => {
            let reverse = ctx.lock().reverse_requested;
            start_open(state, open_tx, open_gen, location, reverse);
            ctx.lock().paused = false;
            playing.store(true, Ordering::Release);
            *state.playback_state.write() = PlaybackState::Playing;
            let _ = event_tx.send(PlaybackEvent::StateChanged(PlaybackState::Playing));
        }
        PlayerCommand::Next => {
            advance_track(state, ctx, event_tx, playing, open_tx, open_gen, 1);
        }
        PlayerCommand::SetPlaybackRate(rate) => {
            ctx.lock().converter.set_rate(rate);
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
        PlayerCommand::SetNormalizationGainDb(db) => {
            state.config.write().normalization_gain_db = db.clamp(-30.0, 30.0);
        }
        PlayerCommand::SetCrossfadeMs(ms) => {
            state.config.write().crossfade_ms = ms;
        }
        PlayerCommand::Previous => {
            if ctx.lock().position_ms() > 3000 {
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
                let result = c.install_decoder(decoder, title, reversed);
                if keep {
                    // Cambio de sentido: seguir desde donde estaba.
                    let _ = c.seek_ms(prev_ms);
                    *state.position_ms.write() = prev_ms;
                } else {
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
            playing.store(true, Ordering::Release);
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
    fn reverse_reaches_the_start_and_ends() {
        let mut ctx = reversed_ctx();
        ctx.read_source_frames(1000);
        assert_eq!(ctx.position_ms(), 0);
        assert!(ctx.read_source_frames(10).is_empty());
        assert_eq!(ctx.position_ms(), 0);
    }
}
