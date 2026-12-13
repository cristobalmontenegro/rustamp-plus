use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use rustamp_core::media_location::MediaLocation;
use symphonia::core::audio::{AudioBufferRef, Signal, SignalSpec};
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use thiserror::Error;

use crate::google_drive::{self, DriveError};
use crate::remote_cache::RemoteTrackCache;

#[derive(Debug, Error)]
pub enum DecodeError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("symphonia: {0}")]
    Symphonia(#[from] SymphoniaError),
    #[error("no default track")]
    NoTrack,
    #[error("unsupported codec")]
    UnsupportedCodec,
    #[error("insecure format: content is not a recognized audio file")]
    InsecureFormat,
    #[error("remote: {0}")]
    Remote(#[from] DriveError),
}

/// Seekable in-memory media source for remote downloads (shared cache bytes).
struct BytesSource {
    data: Arc<Vec<u8>>,
    pos: u64,
}

impl BytesSource {
    fn new(data: Arc<Vec<u8>>) -> Self {
        Self { data, pos: 0 }
    }
}

impl Read for BytesSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.pos as usize;
        if pos >= self.data.len() {
            return Ok(0);
        }
        let n = buf.len().min(self.data.len() - pos);
        buf[..n].copy_from_slice(&self.data[pos..pos + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for BytesSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let len = self.data.len() as i64;
        let cur = self.pos as i64;
        let next = match pos {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(p) => len + p,
            SeekFrom::Current(p) => cur + p,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

impl MediaSource for BytesSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.data.len() as u64)
    }
}

pub struct AudioDecoder {
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    pub spec: SignalSpec,
    pub duration_ms: u64,
    /// Pista CUE: (inicio, fin) en frames absolutos del archivo.
    range: Option<(u64, Option<u64>)>,
    /// Descartar lo decodificado antes de este frame (corte exacto).
    skip_until: u64,
    /// Tras un seek, frames a descartar hasta el punto pedido (symphonia
    /// se posiciona al principio del paquete que lo contiene).
    seek_skip: u64,
    /// Para pasar el `ts` de los paquetes a frames: (numer, denom) del time base.
    time_base: Option<(u64, u64)>,
}

impl AudioDecoder {
    pub fn open(location: MediaLocation) -> Result<Self, DecodeError> {
        match location {
            MediaLocation::Local(path) => {
                let (source, hint) = rustamp_formats::open(&path)
                    .map_err(|e| DecodeError::Io(io::Error::other(e.to_string())))?;
                Self::from_media_source(source, hint)
            }
            MediaLocation::Cue(track) => {
                let (source, hint) = rustamp_formats::open(&track.file)
                    .map_err(|e| DecodeError::Io(io::Error::other(e.to_string())))?;
                let mut dec = Self::from_media_source(source, hint)?;
                let rate = dec.spec.rate.max(1);
                let start = track.start_frame(rate);
                let end = track.end_frame(rate);
                let total_ms = dec.duration_ms;
                dec.duration_ms = match track.end_ms() {
                    Some(e) => e.saturating_sub(track.start_ms()),
                    None => total_ms.saturating_sub(track.start_ms()),
                };
                dec.range = Some((start, end));
                dec.seek_to_ms(0)?;
                Ok(dec)
            }
            MediaLocation::Remote(url) => {
                let file_id = google_drive::file_id_from_location_url(&url).ok_or_else(|| {
                    DriveError::InvalidUrl(
                        "remote location is not a Google Drive file url".into(),
                    )
                })?;
                let bytes = RemoteTrackCache::global().get_or_insert_with(&file_id, || {
                    google_drive::download_drive_file(&file_id)
                })?;
                let mut hint = Hint::new();
                if let Some(kind) = infer::get(bytes.as_slice()) {
                    hint.with_extension(kind.extension());
                }
                Self::from_media_source(Box::new(BytesSource::new(bytes)), hint)
            }
        }
    }

    fn from_media_source(source: Box<dyn MediaSource>, hint: Hint) -> Result<Self, DecodeError> {
        let mss = MediaSourceStream::new(source, Default::default());
        let probed = symphonia::default::get_probe().format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )?;

        let format = probed.format;
        let track = format.default_track().ok_or(DecodeError::NoTrack)?;
        let track_id = track.id;

        if track.codec_params.codec == CODEC_TYPE_NULL {
            return Err(DecodeError::UnsupportedCodec);
        }

        let decoder = rustamp_formats::codecs()
            .make(&track.codec_params, &DecoderOptions::default())?;

        let spec = track
            .codec_params
            .sample_rate
            .map(|rate| {
                let channels = track.codec_params.channels.unwrap_or_default();
                SignalSpec { rate, channels }
            })
            .unwrap_or(SignalSpec {
                rate: 44100,
                channels: symphonia::core::audio::Channels::FRONT_LEFT,
            });

        let duration_ms = track
            .codec_params
            .n_frames
            .and_then(|frames| {
                track
                    .codec_params
                    .sample_rate
                    .map(|rate| frames * 1000 / rate as u64)
            })
            .unwrap_or(0);

        let time_base = track.codec_params.time_base.map(|tb| (tb.numer as u64, tb.denom as u64));
        Ok(Self {
            format,
            decoder,
            track_id,
            spec,
            duration_ms,
            range: None,
            skip_until: 0,
            seek_skip: 0,
            time_base,
        })
    }

    pub fn seek_to_ms(&mut self, ms: u64) -> Result<(), DecodeError> {
        let rate = self.spec.rate as u64;
        if rate == 0 {
            return Ok(());
        }
        let mut ts = ms * rate / 1000;
        if let Some((start, _)) = self.range {
            ts += start;
            self.skip_until = ts;
            if ts == 0 {
                return Ok(());
            }
            // El ts del reader va en su time base.
            if let Some((n, d)) = self.time_base.filter(|(n, d)| *n > 0 && *d > 0) {
                ts = ts * d / (n * rate);
            }
        }
        let seeked = self
            .format
            .seek(
                symphonia::core::formats::SeekMode::Accurate,
                symphonia::core::formats::SeekTo::TimeStamp {
                    ts,
                    track_id: self.track_id,
                },
            )
            .map_err(DecodeError::Symphonia)?;
        if self.range.is_none() {
            // Seek exacto a la muestra: descartar desde el inicio del paquete.
            let diff = seeked.required_ts.saturating_sub(seeked.actual_ts);
            self.seek_skip = match self.time_base.filter(|(n, d)| *n > 0 && *d > 0) {
                Some((n, d)) => diff * n * rate / d,
                None => diff,
            };
        }
        Ok(())
    }

    /// Siguiente bloque ya intercalado en f32, recortado a la pista CUE.
    pub fn next_interleaved(&mut self) -> Result<Option<(SignalSpec, Vec<f32>)>, DecodeError> {
        let Some((_, end)) = self.range else {
            loop {
                let skip = self.seek_skip;
                let Some(b) = self.next_buffer()? else { return Ok(None) };
                let spec = *b.spec();
                let samples = buffer_to_interleaved_f32(&b);
                if skip == 0 {
                    return Ok(Some((spec, samples)));
                }
                let ch = spec.channels.count().max(1);
                let n = (samples.len() / ch) as u64;
                let drop = skip.min(n);
                self.seek_skip -= drop;
                if drop < n {
                    return Ok(Some((spec, samples[drop as usize * ch..].to_vec())));
                }
            }
        };
        let rate = self.spec.rate.max(1) as u64;
        let time_base = self.time_base;
        let skip_until = self.skip_until;
        const MAX_PACKETS: usize = 100_000;
        for _ in 0..MAX_PACKETS {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::IoError(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(e) => return Err(DecodeError::Symphonia(e)),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let ts = match time_base.filter(|(n, d)| *n > 0 && *d > 0) {
                Some((n, d)) => packet.ts() * n * rate / d,
                None => packet.ts(),
            };
            if end.is_some_and(|e| ts >= e) {
                return Ok(None);
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(e) => return Err(DecodeError::Symphonia(e)),
            };
            let spec = *decoded.spec();
            let ch = spec.channels.count().max(1);
            let samples = buffer_to_interleaved_f32(&decoded);
            let n = (samples.len() / ch) as u64;
            let lo = skip_until.saturating_sub(ts).min(n);
            let hi = match end {
                Some(e) if ts + n > e => e - ts,
                _ => n,
            };
            if lo >= hi {
                continue;
            }
            return Ok(Some((spec, samples[lo as usize * ch..hi as usize * ch].to_vec())));
        }
        Err(DecodeError::Io(io::Error::other("decoder packet skip limit exceeded")))
    }

    pub fn next_buffer(&mut self) -> Result<Option<AudioBufferRef<'_>>, DecodeError> {
        // Bound packet skipping so a broken/mismatched stream cannot spin forever.
        const MAX_PACKETS: usize = 4096;
        for _ in 0..MAX_PACKETS {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(DecodeError::Symphonia(e)),
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            let decoded = self.decoder.decode(&packet)?;
            return Ok(Some(decoded));
        }
        Err(DecodeError::Io(io::Error::new(
            io::ErrorKind::Other,
            "decoder packet skip limit exceeded",
        )))
    }
}

pub fn buffer_to_interleaved_f32(buffer: &AudioBufferRef<'_>) -> Vec<f32> {
    let spec = *buffer.spec();
    let channels = spec.channels.count();
    let frames = buffer.frames();
    let mut out = vec![0.0f32; frames * channels];

    match buffer {
        AudioBufferRef::F32(buf) => {
            for c in 0..channels {
                let src = buf.chan(c);
                for (i, sample) in src.iter().enumerate() {
                    out[i * channels + c] = *sample;
                }
            }
        }
        AudioBufferRef::S16(buf) => {
            for c in 0..channels {
                let src = buf.chan(c);
                for (i, sample) in src.iter().enumerate() {
                    out[i * channels + c] = *sample as f32 / i16::MAX as f32;
                }
            }
        }
        AudioBufferRef::S32(buf) => {
            for c in 0..channels {
                let src = buf.chan(c);
                for (i, sample) in src.iter().enumerate() {
                    out[i * channels + c] = *sample as f32 / i32::MAX as f32;
                }
            }
        }
        AudioBufferRef::U8(buf) => {
            for c in 0..channels {
                let src = buf.chan(c);
                for (i, sample) in src.iter().enumerate() {
                    out[i * channels + c] = (*sample as f32 - 128.0) / 128.0;
                }
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod cue_tests {
    use super::*;
    use rustamp_core::cue::CueTrack;

    fn ramp_wav(dir: &std::path::Path, frames: u32) -> std::path::PathBuf {
        let path = dir.join("disc.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 44_100, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..frames {
            w.write_sample((i % 30_000) as i16).unwrap();
        }
        w.finalize().unwrap();
        path
    }

    fn track(file: &std::path::Path, number: u32, start: u64, end: Option<u64>) -> MediaLocation {
        MediaLocation::Cue(Box::new(CueTrack {
            file: file.to_path_buf(),
            sheet: file.with_extension("cue"),
            number,
            start,
            end,
            title: None,
            performer: None,
            album: None,
            album_performer: None,
            date: None,
            genre: None,
        }))
    }

    fn frames_of(mut d: AudioDecoder) -> Vec<i32> {
        let mut out = Vec::new();
        while let Ok(Some((_, s))) = d.next_interleaved() {
            out.extend(s.iter().map(|x| (x * i16::MAX as f32).round() as i32));
        }
        out
    }

    #[test]
    fn cue_tracks_cut_exactly_and_join_without_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let wav = ramp_wav(dir.path(), 3 * 44_100);
        // Pista 2: de 00:01:10 a 00:02:00.
        let start = 75 + 10;
        let d = AudioDecoder::open(track(&wav, 2, start, Some(150))).unwrap();
        assert_eq!(d.duration_ms, 2000 - 1133);
        let t2 = frames_of(d);
        assert_eq!(t2.len(), 2 * 44_100 - 49_980);
        assert_eq!(t2[0], 49_980 % 30_000);
        assert_eq!(*t2.last().unwrap(), (2 * 44_100 - 1) % 30_000);
        // Pista 1 + 2 + 3 = el archivo entero, muestra a muestra.
        let t1 = frames_of(AudioDecoder::open(track(&wav, 1, 0, Some(start))).unwrap());
        let t3 = frames_of(AudioDecoder::open(track(&wav, 3, 150, None)).unwrap());
        let all: Vec<i32> = t1.into_iter().chain(t2).chain(t3).collect();
        assert_eq!(all.len(), 3 * 44_100);
        assert!(all.iter().enumerate().all(|(i, v)| *v == (i as i32 % 30_000)));
        // Seek dentro de la pista: relativo a su inicio.
        let mut d = AudioDecoder::open(track(&wav, 2, start, Some(150))).unwrap();
        d.seek_to_ms(500).unwrap();
        let (_, s) = d.next_interleaved().unwrap().unwrap();
        assert_eq!((s[0] * i16::MAX as f32).round() as i32, (49_980 + 22_050) % 30_000);
    }
}
