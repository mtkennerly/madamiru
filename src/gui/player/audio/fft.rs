use rand::RngExt;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
};

/// Number of frequency bins exposed to the visualizer.
pub const BINS: usize = 64;

/// Number of raw time-domain samples exposed to the visualizer.
pub const WAVEFORM_LEN: usize = 256;

/// Number of musical pitch classes (C, C#, D, ..., B) in a chroma vector.
pub const CHROMA_LEN: usize = 12;

/// Number of recent inter-onset intervals used for windowed BPM estimation.
const IOI_WINDOW: usize = 8;

/// Convert a frequency in Hz to its nearest pitch class (0 = C, 1 = C#, ...).
fn freq_to_pitch_class(freq: f32) -> usize {
    // MIDI note number for the frequency (A4 = 440 Hz = MIDI 69).
    let midi = 69.0 + 12.0 * (freq / 440.0).log2();
    // Nearest MIDI note, modulo 12 gives the pitch class.
    let nearest = midi.round() as i32;
    (((nearest % 12) + 12) % 12) as usize
}

/// Upper FFT bin corresponding to ~22 kHz (clamped to `BINS + 1..=fft_size / 2`).
fn max_fft_bin(fft_size: usize, sample_rate: u32) -> usize {
    let half = fft_size / 2;
    let sr = sample_rate.max(1) as f32;
    let bin = ((22_000.0 / sr) * fft_size as f32).round() as usize;
    bin.clamp((BINS + 1).min(half), half)
}

/// Maps output bin `i` in `0..BINS` to a contiguous, non-overlapping FFT bin
/// range `start..end` within `1..half` (skipping DC bin 0).
fn bin_fft_range(i: usize, half: usize) -> (usize, usize) {
    let extra = half.saturating_sub(1 + BINS) as f32;
    let edge = |k: usize| -> usize {
        let t = k as f32 / BINS as f32;
        (1 + k + (t * t * extra).round() as usize).min(half)
    };
    let start = edge(i).min(half.saturating_sub(1));
    let end = edge(i + 1).max(start + 1).min(half);
    (start, end)
}

/// History length for audio features (bass, mids, treble, energy).
pub const HISTORY_LEN: usize = 128;

/// Number of frequency bins stored per frame in the 2D spectrum history.
pub const SPECTRUM_LEN: usize = BINS;

/// Total size of the 2D spectrum history buffer (SPECTRUM_LEN * HISTORY_LEN).
pub const SPECTRUM_HISTORY_SIZE: usize = SPECTRUM_LEN * HISTORY_LEN;

/// Snapshot of audio analysis state passed from the audio thread to the GUI.
#[derive(Clone, Debug)]
pub struct SpectrumSnapshot {
    pub sample_rate: u32,
    pub bins: Vec<f32>,
    pub waveform: Vec<[f32; 2]>,
    pub history: Vec<[f32; 4]>,
    pub chroma: [f32; CHROMA_LEN],
    pub spectrum_history: Vec<f32>,
    pub history_frame: u64,
    pub audio_time: f32,
    pub bass_time: f32,
    pub mid_time: f32,
    pub treble_time: f32,
    pub energy_time: f32,
    pub beat_pulse: f32,
    pub beat_count: f32,
    pub onset: f32,
    pub centroid: f32,
    pub flatness: f32,
    pub rms: f32,
    pub energy_smooth: f32,
    pub flux: f32,
    pub bpm: f32,
    pub beat_phase: f32,
    pub dominant_pitch: i32,
    pub seed: f32,
    pub stereo_balance: f32,
    pub stereo_width: f32,
}

/// Shared spectrum data that the audio thread writes and the GUI reads.
#[derive(Clone, Debug)]
pub struct Spectrum {
    id: u128,
    inner: Arc<Mutex<SpectrumInner>>,
}

/// Non-owning liveness probe for a `Spectrum` instance.
#[derive(Clone, Debug)]
pub struct SpectrumLiveness(Weak<Mutex<SpectrumInner>>);

impl SpectrumLiveness {
    pub fn is_alive(&self) -> bool {
        self.0.strong_count() > 0
    }
}

#[derive(Clone, Debug)]
struct SpectrumInner {
    sample_rate: u32,
    bins: Vec<f32>,
    prev_bins: [f32; BINS],
    waveform: [f32; WAVEFORM_LEN * 2],
    chroma: [f32; CHROMA_LEN],
    history: VecDeque<[f32; 4]>,
    /// Row-major 2D spectrum history: `[frame * SPECTRUM_LEN + bin]`, where
    /// frame 0 is the newest (lockstep with `history[0]`). Length is
    /// `SPECTRUM_HISTORY_SIZE` (64 * 128 = 8192).
    spectrum_history: Vec<f32>,
    /// Monotonic row counter for `history` / `spectrum_history`. Increments by 1
    /// each time a new frame is pushed (i.e. the buffers shift by one row).
    /// Reset to 0 on track change via a fresh `Spectrum::new()`.
    history_frame: u64,
    audio_time: f32,
    bass_time: f32,
    mid_time: f32,
    treble_time: f32,
    energy_time: f32,
    beat_pulse: f32,
    beat_count: f32,
    onset: f32,
    centroid: f32,
    flatness: f32,
    rms: f32,
    energy_smooth: f32,
    flux: f32,
    flux_smooth: f32,
    bpm: f32,
    beat_phase: f32,
    dominant_pitch: i32,
    prev_kick: f32,
    time_since_onset: f32,
    onset_intervals: VecDeque<f32>,
    seed: f32,
    stereo_balance: f32,
    stereo_width: f32,
}

impl Spectrum {
    pub fn new(seed: f32, sample_rate: u32) -> Self {
        let history = VecDeque::from(vec![[0.0f32; 4]; HISTORY_LEN]);
        Self {
            id: rand::rng().random(),
            inner: Arc::new(Mutex::new(SpectrumInner {
                sample_rate,
                bins: vec![0.0f32; BINS],
                prev_bins: [0.0f32; BINS],
                waveform: [0.0f32; WAVEFORM_LEN * 2],
                chroma: [0.0f32; CHROMA_LEN],
                history,
                spectrum_history: vec![0.0f32; SPECTRUM_HISTORY_SIZE],
                history_frame: 0,
                audio_time: 0.0,
                bass_time: 0.0,
                mid_time: 0.0,
                treble_time: 0.0,
                energy_time: 0.0,
                beat_pulse: 0.0,
                beat_count: 0.0,
                onset: 0.0,
                centroid: 0.0,
                flatness: 0.5,
                rms: 0.0,
                energy_smooth: 0.0,
                flux: 0.0,
                flux_smooth: 0.0,
                bpm: 120.0,
                beat_phase: 0.0,
                dominant_pitch: -1,
                prev_kick: 0.0,
                time_since_onset: 0.0,
                onset_intervals: VecDeque::with_capacity(IOI_WINDOW),
                seed,
                stereo_balance: 0.0,
                stereo_width: 0.0,
            })),
        }
    }

    /// Returns a unique random identifier for this spectrum instance.
    pub fn id(&self) -> u128 {
        self.id
    }

    pub fn liveness(&self) -> SpectrumLiveness {
        SpectrumLiveness(Arc::downgrade(&self.inner))
    }

    pub fn set_seed(&self, seed: f32) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.seed = seed;
        }
    }

    /// Called from the audio callback thread with raw FFT magnitudes and a tail
    /// of raw stereo PCM samples (in [-1, 1]) for the time-domain waveform view.
    pub fn update(&self, mags: &[f32], left_samples: &[f32], right_samples: &[f32], dt: f32) {
        let mut guard = self.inner.lock().unwrap();
        let n = mags.len().min(BINS);

        // Compute positive full-spectrum flux before overwriting `prev_bins`.
        let mut raw_flux = 0.0f32;
        for (i, &v) in mags.iter().take(n).enumerate() {
            let clamped = v.min(1.0);
            raw_flux += (clamped - guard.prev_bins[i]).max(0.0);
            guard.prev_bins[i] = clamped;
            guard.bins[i] = clamped;
        }
        guard.flux = (raw_flux / BINS as f32 * 18.0).clamp(0.0, 1.0);

        // EMA-smoothed flux (~0.3s time constant) for intensity-scaled clocks.
        let flux_alpha = 1.0 - (-dt / 0.3).exp();
        guard.flux_smooth += (guard.flux - guard.flux_smooth) * flux_alpha;

        // Update the raw waveform buffer with a full WAVEFORM_LEN window,
        // aligned to a rising zero-crossing so the trace does not strobe horizontally.
        guard.waveform = [0.0f32; WAVEFORM_LEN * 2];
        let avail = left_samples.len().min(right_samples.len());
        if avail >= WAVEFORM_LEN {
            let max_start = avail - WAVEFORM_LEN;
            let min_start = max_start.saturating_sub(WAVEFORM_LEN);
            let mut start = max_start;
            for i in (min_start.max(1)..=max_start).rev() {
                if left_samples[i - 1] < 0.0 && left_samples[i] >= 0.0 {
                    start = i;
                    break;
                }
            }
            for i in 0..WAVEFORM_LEN {
                guard.waveform[i * 2] = left_samples[start + i];
                guard.waveform[i * 2 + 1] = right_samples[start + i];
            }
        } else if avail > 0 {
            let offset = WAVEFORM_LEN - avail;
            for i in 0..avail {
                guard.waveform[(offset + i) * 2] = left_samples[i];
                guard.waveform[(offset + i) * 2 + 1] = right_samples[i];
            }
        }

        // Compute instantaneous stereo balance [-1, 1] and mid/side width [0, 1]
        // from the freshest stereo PCM window.
        if avail > 0 {
            let n_stereo = avail.min(WAVEFORM_LEN);
            let tail_start = avail - n_stereo;
            let mut sum_l2 = 0.0f32;
            let mut sum_r2 = 0.0f32;
            let mut sum_m2 = 0.0f32;
            let mut sum_s2 = 0.0f32;
            for i in tail_start..avail {
                let l = left_samples[i];
                let r = right_samples[i];
                let m = 0.5 * (l + r);
                let s = 0.5 * (l - r);
                sum_l2 += l * l;
                sum_r2 += r * r;
                sum_m2 += m * m;
                sum_s2 += s * s;
            }
            let inv_n = 1.0 / n_stereo as f32;
            let l_rms = (sum_l2 * inv_n).sqrt();
            let r_rms = (sum_r2 * inv_n).sqrt();
            let lr_sum = l_rms + r_rms;
            guard.stereo_balance = if lr_sum > 1e-5 {
                ((r_rms - l_rms) / lr_sum).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let ms_sum = sum_m2 + sum_s2;
            guard.stereo_width = if ms_sum > 1e-8 {
                (sum_s2 / ms_sum).sqrt().clamp(0.0, 1.0)
            } else {
                0.0
            };
        } else {
            guard.stereo_balance = 0.0;
            guard.stereo_width = 0.0;
        }

        // Fold the spectrum into a 12-value chroma (C, C#, D, ..., B),
        // band-limited to 100–4000 Hz (assuming 48 kHz SR) so sub-bass rumble
        // doesn't dominate pitch.
        let mut chroma = [0.0f32; CHROMA_LEN];
        let fft_size = 1024usize;
        let max_bin = max_fft_bin(fft_size, guard.sample_rate);
        for (i, &v) in guard.bins.iter().enumerate().take(n) {
            if v <= 1e-4 {
                continue;
            }
            let (start, end) = bin_fft_range(i, max_bin);
            let center_idx = 0.5 * (start as f32 + (end - 1) as f32);
            let freq = center_idx / fft_size as f32 * guard.sample_rate as f32;
            if !(100.0..=4000.0).contains(&freq) {
                continue;
            }
            let pc = freq_to_pitch_class(freq);
            chroma[pc] += v;
        }

        // Find dominant pitch class and peak-normalize chroma to [0, 1].
        let mut peak = 0.0f32;
        let mut best_pc = 0usize;
        for (pc, &val) in chroma.iter().enumerate() {
            if val > peak {
                peak = val;
                best_pc = pc;
            }
        }
        if peak > 1e-4 {
            for c in chroma.iter_mut() {
                *c = (*c / peak).min(1.0);
            }
            guard.dominant_pitch = best_pc as i32;
        } else {
            guard.dominant_pitch = -1;
        }
        guard.chroma = chroma;

        // Compute summary values
        let bass = if guard.bins.is_empty() {
            0.0
        } else {
            let n = 6.min(guard.bins.len());
            guard.bins[..n].iter().sum::<f32>() / n as f32
        };
        let mids = if guard.bins.len() <= 6 {
            0.0
        } else {
            let end = 32.min(guard.bins.len());
            let slice = &guard.bins[6..end];
            slice.iter().sum::<f32>() / slice.len() as f32
        };
        let treble = if guard.bins.len() <= 32 {
            0.0
        } else {
            let slice = &guard.bins[32..];
            slice.iter().sum::<f32>() / slice.len() as f32
        };
        let energy = if guard.bins.is_empty() {
            0.0
        } else {
            guard.bins.iter().sum::<f32>() / guard.bins.len() as f32
        };

        // Kick-focused low bass (bins 0..3 ≈ 47–190 Hz at 48 kHz) for onset/beat detection
        let kick_bass = if guard.bins.is_empty() {
            0.0
        } else {
            let n = 3.min(guard.bins.len());
            guard.bins[..n].iter().sum::<f32>() / n as f32
        };

        // Spectral shape descriptors
        let mut weighted_sum = 0.0;
        let mut total_mag = 0.0;
        let mut log_sum = 0.0;
        let mut lin_sum = 0.0;

        for (i, &v) in guard.bins.iter().enumerate() {
            let freq = (i + 1) as f32;
            weighted_sum += freq * v;
            total_mag += v;
            log_sum += (v + 1e-5).ln();
            lin_sum += v;
        }

        let centroid = if total_mag > 1e-4 {
            (weighted_sum / total_mag) / BINS as f32
        } else {
            0.0
        };

        let flatness = if lin_sum > 1e-4 {
            let geom_mean = (log_sum / BINS as f32).exp();
            let arith_mean = lin_sum / BINS as f32;
            (geom_mean / arith_mean).clamp(0.0, 1.0)
        } else {
            0.5
        };

        let rms = energy.sqrt();

        // EMA-smoothed loudness (~0.6s time constant)
        let smooth_alpha = 1.0 - (-dt / 0.6).exp();
        guard.energy_smooth += (energy - guard.energy_smooth) * smooth_alpha;

        // Onset, debounced beat tracking, octave-folded BPM, and beat_phase
        let kick_flux = (kick_bass - guard.prev_kick).max(0.0);
        guard.prev_kick = kick_bass;
        let onset = if kick_flux > 0.08 { 1.0 } else { 0.0 };
        guard.onset = onset;
        guard.time_since_onset += dt;

        let ioi = guard.time_since_onset;
        if onset > 0.0 && ioi >= 0.25 {
            guard.beat_pulse = 1.0;
            guard.beat_count += 1.0;

            if ioi <= 1.5 {
                if guard.onset_intervals.len() >= IOI_WINDOW {
                    guard.onset_intervals.pop_front();
                }
                guard.onset_intervals.push_back(ioi);

                let mut sorted: Vec<f32> = guard.onset_intervals.iter().copied().collect();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let median_ioi = sorted[sorted.len() / 2];

                // Octave-fold into [60, 180) BPM so slow songs stay slow while
                // fast eighth-note hits fold down cleanly.
                let mut est_bpm = 60.0 / median_ioi;
                while est_bpm < 60.0 {
                    est_bpm *= 2.0;
                }
                while est_bpm >= 180.0 {
                    est_bpm *= 0.5;
                }
                guard.bpm += (est_bpm - guard.bpm) * 0.25;
            }
            guard.time_since_onset = 0.0;

            // Gently nudge beat_phase toward 0.0 along the shortest wrap path
            let phase_err = if guard.beat_phase > 0.5 {
                1.0 - guard.beat_phase
            } else {
                -guard.beat_phase
            };
            guard.beat_phase = (guard.beat_phase + phase_err * 0.35).rem_euclid(1.0);
        } else {
            guard.beat_pulse = (guard.beat_pulse - dt * 4.0).max(0.0);
        }

        if guard.energy_smooth > 0.002 {
            guard.beat_phase = (guard.beat_phase + dt * (guard.bpm / 60.0)).rem_euclid(1.0);
        }

        // Integrated audio clocks
        guard.audio_time += dt * (0.2 + energy * 2.5);
        guard.bass_time += dt * (0.2 + bass * 3.5);
        guard.mid_time += dt * (0.2 + mids * 3.0);
        guard.treble_time += dt * (0.2 + treble * 3.0);

        // Smooth tempo- and intensity-scaled continuous clock (halts cleanly in silence)
        let tempo_scale = (guard.bpm / 120.0).clamp(0.5, 2.0);
        let energy_speed = if guard.energy_smooth > 0.002 {
            tempo_scale * (0.20 + guard.energy_smooth.sqrt() * 1.4 + guard.flux_smooth * 1.2)
        } else {
            0.0
        };
        guard.energy_time += dt * energy_speed;

        guard.centroid = centroid;
        guard.flatness = flatness;
        guard.rms = rms;

        guard.history.push_front([bass, mids, treble, energy]);
        if guard.history.len() > HISTORY_LEN {
            guard.history.pop_back();
        }

        // Shift the 2D spectrum history down by one frame (newest first) so
        // frame 0 stays in lockstep with `history[0]`.
        let sh = SPECTRUM_HISTORY_SIZE;
        guard.spectrum_history.copy_within(0..(sh - SPECTRUM_LEN), SPECTRUM_LEN);
        for i in 0..SPECTRUM_LEN {
            guard.spectrum_history[i] = guard.bins[i];
        }

        guard.history_frame = guard.history_frame.wrapping_add(1);
    }

    /// Called from the GUI thread each frame.
    pub fn snapshot(&self) -> SpectrumSnapshot {
        let guard = self.inner.lock().unwrap();
        SpectrumSnapshot {
            sample_rate: guard.sample_rate,
            bins: guard.bins.clone(),
            waveform: guard.waveform.as_chunks::<2>().0.iter().map(|c| [c[0], c[1]]).collect(),
            history: guard.history.iter().copied().collect(),
            chroma: guard.chroma,
            spectrum_history: guard.spectrum_history.clone(),
            history_frame: guard.history_frame,
            audio_time: guard.audio_time,
            bass_time: guard.bass_time,
            mid_time: guard.mid_time,
            treble_time: guard.treble_time,
            energy_time: guard.energy_time,
            beat_pulse: guard.beat_pulse,
            beat_count: guard.beat_count,
            onset: guard.onset,
            centroid: guard.centroid,
            flatness: guard.flatness,
            rms: guard.rms,
            energy_smooth: guard.energy_smooth,
            flux: guard.flux,
            bpm: guard.bpm,
            beat_phase: guard.beat_phase,
            dominant_pitch: guard.dominant_pitch,
            seed: guard.seed,
            stereo_balance: guard.stereo_balance,
            stereo_width: guard.stereo_width,
        }
    }
}

impl Default for Spectrum {
    fn default() -> Self {
        Self::new(0.0, 48_000)
    }
}

/// Holds a pre-allocated FFT plan and working buffers so the audio callback
/// can perform the transform with minimal allocation.
pub struct FftEngine {
    plan: Arc<dyn Fft<f32>>,
    fft_size: usize,
    sample_rate: u32,
    // Pre-allocated complex buffer for the forward transform.
    work: Vec<Complex32>,
    // Window (Hann) applied before FFT to reduce spectral leakage.
    window: Vec<f32>,
}

impl FftEngine {
    pub fn new(fft_size: usize, sample_rate: u32) -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let plan = planner.plan_fft_forward(fft_size);

        // Hann window
        let window: Vec<f32> = (0..fft_size)
            .map(|i| 0.5 * (1.0 - (std::f32::consts::PI * 2.0 * i as f32 / fft_size as f32).cos()))
            .collect();

        Self {
            plan,
            fft_size,
            sample_rate,
            work: vec![Complex32::new(0.0, 0.0); fft_size],
            window,
        }
    }

    /// Returns the FFT size (number of samples required per window).
    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    /// Compute the magnitude spectrum from a buffer of mono samples in [-1, 1].
    /// If fewer than `fft_size` samples are provided, the remainder is zero-padded.
    /// Returns BINS magnitudes in [0, 1].
    pub fn compute(&mut self, samples: &[f32]) -> Vec<f32> {
        let n = self.fft_size;

        // Apply window and fill complex input (real part = sample, imag = 0).
        // Zero-pad if the buffer is shorter than the FFT size.
        for i in 0..n {
            let s = samples.get(i).copied().unwrap_or(0.0);
            self.work[i] = Complex32::new(s * self.window[i], 0.0);
        }

        // Run FFT in-place on `work`.
        self.plan.process(&mut self.work);

        // Compute RMS magnitudes across each bin's contiguous FFT range (skipping DC).
        let max_bin = max_fft_bin(n, self.sample_rate);
        let mut mags = vec![0.0f32; BINS];
        let max_mag = n as f32 * 0.5; // normalization

        for (i, mag) in mags.iter_mut().enumerate() {
            let (start, end) = bin_fft_range(i, max_bin);
            let count = (end - start).max(1) as f32;
            let mut sum_sq = 0.0f32;
            for item in self.work.iter().take(end).skip(start) {
                let re = item.re;
                let im = item.im;
                sum_sq += re * re + im * im;
            }
            *mag = ((sum_sq / count).sqrt() / max_mag).min(1.0);
        }

        mags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_has_unique_ids_and_tracks_liveness() {
        let a = Spectrum::new(0.25, 48_000);
        let b = Spectrum::new(0.25, 48_000);
        assert_ne!(a.id(), b.id());
        assert_eq!(a.id(), a.clone().id());

        let liveness = a.liveness();
        assert!(liveness.is_alive());
        drop(a);
        assert!(!liveness.is_alive());
    }
}
