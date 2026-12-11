use rustfft::{num_complex::Complex, FftPlanner};

const FFT_SIZE: usize = 512;

pub struct SpectrumAnalyzer {
    planner: FftPlanner<f32>,
    buffer: Vec<f32>,
    write_pos: usize,
    spectrum: Vec<f32>,
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumAnalyzer {
    pub fn new() -> Self {
        Self {
            planner: FftPlanner::new(),
            buffer: vec![0.0; FFT_SIZE],
            write_pos: 0,
            spectrum: vec![0.0; FFT_SIZE / 2],
        }
    }

    pub fn push_samples(&mut self, samples: &[f32], channels: usize) {
        if channels == 0 {
            return;
        }
        for frame in samples.chunks(channels) {
            self.buffer[self.write_pos] = frame[0];
            self.write_pos = (self.write_pos + 1) % FFT_SIZE;
        }
    }

    pub fn compute(&mut self) -> &[f32] {
        let fft = self.planner.plan_fft_forward(FFT_SIZE);
        let mut scratch = vec![Complex::default(); FFT_SIZE];
        for (i, sample) in self.buffer.iter().enumerate() {
            let window = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / FFT_SIZE as f32).cos());
            scratch[i] = Complex::new(sample * window, 0.0);
        }
        fft.process(&mut scratch);

        let bars = 32;
        for b in 0..bars {
            let start = b * (FFT_SIZE / 2 / bars);
            let end = (b + 1) * (FFT_SIZE / 2 / bars);
            let mut sum = 0.0f32;
            for i in start..end {
                let mag = scratch[i + 1].norm();
                sum += mag;
            }
            let avg = sum / (end - start).max(1) as f32;
            self.spectrum[b] = self.spectrum[b] * 0.7 + avg * 0.3;
        }
        &self.spectrum[..bars]
    }
}
