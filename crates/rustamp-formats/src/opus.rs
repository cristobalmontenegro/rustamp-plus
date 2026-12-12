//! Opus para Symphonia 0.5 con un decodificador en Rust puro.
//! Estructura basada en `symphonia-adapter-libopus` (MIT/Apache-2.0).

use symphonia::core::audio::{AsAudioBufferRef, AudioBuffer, AudioBufferRef, Layout, Signal, SignalSpec};
use symphonia::core::codecs::{self, CodecDescriptor, CodecParameters, DecoderOptions, FinalizeResult, CODEC_TYPE_OPUS};
use symphonia::core::errors::{decode_error, unsupported_error, Result};
use symphonia::core::formats::Packet;
use symphonia::core::support_codec;

const RATE: u32 = 48_000;
/// 120 ms a 48 kHz: el paquete más largo posible.
const MAX_PER_CHANNEL: usize = 48_000 * 120 / 1000;

pub struct OpusDecoder {
    params: CodecParameters,
    decoder: opus_decoder::OpusDecoder,
    buf: AudioBuffer<f32>,
    pcm: Vec<f32>,
    channels: usize,
    per_channel: usize,
    pre_skip: usize,
}

fn buffer(frames: usize, channels: usize) -> AudioBuffer<f32> {
    let layout = if channels == 1 { Layout::Mono } else { Layout::Stereo };
    AudioBuffer::new(frames as u64, SignalSpec::new(RATE, layout.into_channels()))
}

impl codecs::Decoder for OpusDecoder {
    fn try_new(params: &CodecParameters, _opts: &DecoderOptions) -> Result<Self> {
        let channels = params
            .channel_layout
            .map(|c| c.into_channels())
            .or(params.channels)
            .map(|c| c.count())
            .unwrap_or(2);
        if !(1..=2).contains(&channels) {
            return unsupported_error("opus: más de 2 canales no soportado");
        }
        // OpusHead: el pre-skip está en los bytes 10–11.
        let pre_skip = params
            .extra_data
            .as_deref()
            .filter(|d| d.len() >= 12 && &d[..8] == b"OpusHead")
            .map(|d| u16::from_le_bytes([d[10], d[11]]) as usize)
            .unwrap_or(0);
        let decoder = match opus_decoder::OpusDecoder::new(RATE, channels) {
            Ok(d) => d,
            Err(_) => return unsupported_error("opus: no se pudo crear el decodificador"),
        };
        Ok(Self {
            params: params.clone(),
            decoder,
            buf: buffer(960, channels),
            pcm: vec![0.0; MAX_PER_CHANNEL * channels],
            channels,
            per_channel: 960,
            pre_skip,
        })
    }

    fn supported_codecs() -> &'static [CodecDescriptor] {
        &[support_codec!(CODEC_TYPE_OPUS, "opus", "Opus (Rust)")]
    }

    fn reset(&mut self) {
        self.decoder.reset();
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> Result<AudioBufferRef<'_>> {
        let n = match self.decoder.decode_float(&packet.data, &mut self.pcm, false) {
            Ok(n) => n,
            Err(_) => return decode_error("opus: paquete no válido"),
        };
        if n != self.per_channel {
            self.buf = buffer(n.max(1), self.channels);
            self.per_channel = n;
        }
        self.buf.clear();
        self.buf.render_reserved(Some(n));
        if self.channels == 1 {
            self.buf.chan_mut(0)[..n].copy_from_slice(&self.pcm[..n]);
        } else {
            let (l, r) = self.buf.chan_pair_mut(0, 1);
            for i in 0..n {
                l[i] = self.pcm[2 * i];
                r[i] = self.pcm[2 * i + 1];
            }
        }
        let skip = std::mem::take(&mut self.pre_skip).min(n);
        self.buf.trim(packet.trim_start() as usize + skip, packet.trim_end() as usize);
        Ok(self.buf.as_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> AudioBufferRef<'_> {
        self.buf.as_audio_buffer_ref()
    }
}
