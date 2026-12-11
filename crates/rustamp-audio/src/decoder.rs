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
}

impl AudioDecoder {
    pub fn open(location: MediaLocation) -> Result<Self, DecodeError> {
        match location {
            MediaLocation::Local(path) => {
                let file = std::fs::File::open(&path)?;
                let mut hint = Hint::new();
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    hint.with_extension(ext);
                }
                Self::from_media_source(Box::new(file), hint)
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

        let decoder = symphonia::default::get_codecs()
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

        Ok(Self {
            format,
            decoder,
            track_id,
            spec,
            duration_ms,
        })
    }

    pub fn seek_to_ms(&mut self, ms: u64) -> Result<(), DecodeError> {
        let rate = self.spec.rate as u64;
        if rate == 0 {
            return Ok(());
        }
        let ts = ms * rate / 1000;
        self.format
            .seek(
                symphonia::core::formats::SeekMode::Accurate,
                symphonia::core::formats::SeekTo::TimeStamp {
                    ts,
                    track_id: self.track_id,
                },
            )
            .map(|_| ())
            .map_err(DecodeError::Symphonia)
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
