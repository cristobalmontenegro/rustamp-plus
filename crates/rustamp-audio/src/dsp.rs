use rustamp_core::eq::{Equalizer, EQ_BAND_COUNT, EQ_BAND_FREQUENCIES};

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        let a = 10_f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Real-time EQ + balance + volume processing.
pub struct DspChain {
    sample_rate: f32,
    eq: Equalizer,
    left_gain: f32,
    right_gain: f32,
    filters_l: Vec<Biquad>,
    filters_r: Vec<Biquad>,
    /// Normalization gain in dB (0.0 = off), applied on top of volume/EQ.
    normalization_gain_db: f32,
}

impl DspChain {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate as f32,
            eq: Equalizer::default(),
            left_gain: 1.0,
            right_gain: 1.0,
            filters_l: Vec::new(),
            filters_r: Vec::new(),
            normalization_gain_db: 0.0,
        }
    }

    /// Normalization gain in dB, applied on top of volume and EQ.
    pub fn set_normalization_gain_db(&mut self, db: f32) {
        self.normalization_gain_db = db.clamp(-30.0, 30.0);
    }

    /// Current normalization gain in dB.
    pub fn normalization_gain_db(&self) -> f32 {
        self.normalization_gain_db
    }

    pub fn set_equalizer(&mut self, eq: Equalizer) {
        self.eq = eq;
        self.rebuild_filters();
    }

    pub fn set_volume_balance(&mut self, volume: u8, balance: u8) {
        let vol = volume as f32 / 255.0;
        let bal = balance as f32 / 255.0;
        let pan = (bal - 0.5) * 2.0;
        self.left_gain = vol * (1.0 - pan.max(0.0));
        self.right_gain = vol * (1.0 + pan.min(0.0));
    }

    fn rebuild_filters(&mut self) {
        self.filters_l.clear();
        self.filters_r.clear();
        if !self.eq.enabled {
            return;
        }
        for i in 0..EQ_BAND_COUNT {
            let gain_db = self.eq.bands_db[i];
            if gain_db.abs() < 0.01 {
                continue;
            }
            let freq = EQ_BAND_FREQUENCIES[i];
            self.filters_l.push(Biquad::peaking(self.sample_rate, freq, 1.0, gain_db));
            self.filters_r.push(Biquad::peaking(self.sample_rate, freq, 1.0, gain_db));
        }
    }

    pub fn process_interleaved(&mut self, samples: &mut [f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let preamp = self.eq.linear_preamp_gain()
            * 10_f32.powf(self.normalization_gain_db / 20.0);
        for frame in samples.chunks_mut(channels) {
            let mut l = frame.first().copied().unwrap_or(0.0) * preamp;
            let mut r = frame.get(1).copied().unwrap_or(l) * preamp;

            for filter in &mut self.filters_l {
                l = filter.process(l);
            }
            for filter in &mut self.filters_r {
                r = filter.process(r);
            }

            frame[0] = (l * self.left_gain).clamp(-1.0, 1.0);
            if channels > 1 {
                frame[1] = (r * self.right_gain).clamp(-1.0, 1.0);
            }
        }
    }

    pub fn apply_crossfade(
        out: &mut [f32],
        fade_in: &[f32],
        fade_out: &[f32],
        progress: f32,
    ) {
        let progress = progress.clamp(0.0, 1.0);
        let out_len = out.len().min(fade_in.len()).min(fade_out.len());
        for i in 0..out_len {
            out[i] = fade_out[i] * (1.0 - progress) + fade_in[i] * progress;
        }
    }
}
