pub mod fft;
pub mod visualizer;

use super::Error;
use rodio::{ChannelCount, SampleRate, Source, source::SeekError};
use std::{
    fs::File,
    num::NonZero,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use symphonia::{
    core::{
        audio::SampleBuffer,
        codecs::{CODEC_TYPE_NULL, CodecRegistry, DecoderOptions},
        formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
        io::MediaSourceStream,
        meta::MetadataOptions,
        probe::Hint,
        units::Time,
    },
    default::{get_probe, register_enabled_codecs},
};
use symphonia_adapter_libopus::OpusDecoder;

const CAPTURE_BATCH_FRAMES: usize = 256;
const MAX_LOCAL_FRAMES: usize = 2048;

pub fn calculate_seed(path: &std::path::Path) -> f32 {
    use std::io::{Read, Seek, SeekFrom};

    const CHUNK: usize = 16 * 1024;
    let Ok(mut f) = std::fs::File::open(path) else {
        return 0.0;
    };
    let Ok(meta) = f.metadata() else {
        return 0.0;
    };
    let len = meta.len();

    // 64-bit FNV-1a (deterministic across Rust versions, zero dependencies)
    let mut hash: u64 = 0xcbf29ce484222325;
    let mix_bytes = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };

    mix_bytes(&mut hash, &len.to_le_bytes());

    let mut buf = [0u8; CHUNK];
    let offsets: [u64; 3] = if len <= (CHUNK as u64) * 3 {
        [0, 0, 0]
    } else {
        [0, (len / 2).saturating_sub((CHUNK / 2) as u64), len - CHUNK as u64]
    };

    let count = if len <= (CHUNK as u64) * 3 { 1 } else { 3 };
    for &off in &offsets[..count] {
        if f.seek(SeekFrom::Start(off)).is_ok()
            && let Ok(n) = f.read(&mut buf)
        {
            mix_bytes(&mut hash, &buf[..n]);
        }
    }

    // Map top 24 bits to [0.0, 1.0) so it fits cleanly in f32 precision
    ((hash >> 40) as f32) / ((1u32 << 24) as f32)
}

pub struct CustomSymphoniaSource {
    path: PathBuf,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    sample_buf: Option<SampleBuffer<f32>>,
    buf_pos: usize,
    channels: ChannelCount,
    sample_rate: SampleRate,
    duration: Option<Duration>,
}

impl CustomSymphoniaSource {
    fn init_pipeline(
        path: &Path,
    ) -> Result<
        (
            Box<dyn FormatReader>,
            Box<dyn symphonia::core::codecs::Decoder>,
            u32,
            ChannelCount,
            SampleRate,
            Option<Duration>,
        ),
        Error,
    > {
        let file = File::open(path).map_err(|e| Error::Audio(e.to_string()))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = get_probe()
            .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| Error::Audio(e.to_string()))?;

        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| Error::Audio("No supported audio track".into()))?;

        let track_id = track.id;
        let codec_params = track.codec_params.clone();

        let mut registry = CodecRegistry::new();
        register_enabled_codecs(&mut registry);
        registry.register_all::<OpusDecoder>();

        let decoder = registry
            .make(&codec_params, &DecoderOptions::default())
            .map_err(|e| Error::Audio(e.to_string()))?;

        let sample_rate = NonZero::new(codec_params.sample_rate.unwrap_or(48_000))
            .ok_or_else(|| Error::Audio("Invalid sample rate".into()))?;
        let channels = NonZero::new(codec_params.channels.map(|c| c.count() as u16).unwrap_or(2))
            .ok_or_else(|| Error::Audio("Invalid channel count".into()))?;

        let duration = codec_params.n_frames.and_then(|frames| {
            codec_params.time_base.map(|tb| {
                let t = tb.calc_time(frames);
                Duration::from_secs(t.seconds) + Duration::from_secs_f64(t.frac)
            })
        });

        Ok((format, decoder, track_id, channels, sample_rate, duration))
    }

    pub fn open(path: &Path) -> Result<Self, Error> {
        let (format, decoder, track_id, channels, sample_rate, duration) = Self::init_pipeline(path)?;

        Ok(Self {
            path: path.to_path_buf(),
            format,
            decoder,
            track_id,
            sample_buf: None,
            buf_pos: 0,
            channels,
            sample_rate,
            duration,
        })
    }
}

impl Iterator for CustomSymphoniaSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(buf) = &self.sample_buf
                && self.buf_pos < buf.samples().len()
            {
                let sample = buf.samples()[self.buf_pos];
                self.buf_pos += 1;
                return Some(sample);
            }

            let packet = loop {
                match self.format.next_packet() {
                    Ok(pkt) if pkt.track_id() == self.track_id => break pkt,
                    Ok(_) => continue,
                    Err(_) => return None,
                }
            };

            if let Ok(decoded) = self.decoder.decode(&packet) {
                let spec = *decoded.spec();
                let duration = decoded.capacity() as u64;
                let mut buf = SampleBuffer::<f32>::new(duration, spec);
                buf.copy_interleaved_ref(decoded);
                self.buf_pos = 0;
                self.sample_buf = Some(buf);
            }
        }
    }
}

impl Source for CustomSymphoniaSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let seek_to = |track_id: u32| SeekTo::Time {
            time: Time::new(pos.as_secs(), pos.subsec_nanos() as f64 / 1_000_000_000.0),
            track_id: Some(track_id),
        };

        let mode = if pos.is_zero() {
            SeekMode::Coarse
        } else {
            SeekMode::Accurate
        };

        let seek_ok = self.format.seek(mode, seek_to(self.track_id)).is_ok()
            || self.format.seek(SeekMode::Coarse, seek_to(self.track_id)).is_ok();

        if seek_ok {
            self.decoder.reset();
            self.sample_buf = None;
            self.buf_pos = 0;
            return Ok(());
        }

        if let Ok((format, decoder, track_id, _, _, _)) = Self::init_pipeline(&self.path) {
            self.format = format;
            self.decoder = decoder;
            self.track_id = track_id;
            self.sample_buf = None;
            self.buf_pos = 0;

            if !pos.is_zero() {
                let _ = self.format.seek(SeekMode::Coarse, seek_to(self.track_id));
            }
            return Ok(());
        }

        Err(SeekError::NotSupported {
            underlying_source: "Symphonia",
        })
    }
}

pub struct KeepAlive<S> {
    inner: S,
    finished: Arc<AtomicBool>,
}

impl<S> KeepAlive<S> {
    pub fn new(inner: S) -> (Self, Arc<AtomicBool>) {
        let finished = Arc::new(AtomicBool::new(false));
        (
            Self {
                inner,
                finished: finished.clone(),
            },
            finished,
        )
    }
}

impl<S: Source> Iterator for KeepAlive<S> {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished.load(Ordering::Acquire) {
            return Some(0.0);
        }

        match self.inner.next() {
            Some(sample) => Some(sample),
            None => {
                self.finished.store(true, Ordering::Release);
                Some(0.0)
            }
        }
    }
}

impl<S: Source> Source for KeepAlive<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)?;
        self.finished.store(false, Ordering::Release);
        Ok(())
    }
}

/// Shared stereo sample buffers for FFT visualization.
pub struct FftSampleBuffers {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl FftSampleBuffers {
    pub fn new() -> Self {
        Self {
            left: Vec::with_capacity(4096),
            right: Vec::with_capacity(4096),
        }
    }
}

/// A wrapper source that captures samples for FFT visualization.
/// Accumulates frames locally and flushes them in batches via `try_lock`
/// so the audio thread never blocks or panics on mutex contention.
pub struct FftCaptureSource<S> {
    inner: S,
    sample_buffer: Arc<std::sync::Mutex<FftSampleBuffers>>,
    channels: NonZero<u16>,
    channel_idx: u16,
    frame_left: f32,
    frame_sum: f32,
    local_left: Vec<f32>,
    local_right: Vec<f32>,
}

impl<S: Source> FftCaptureSource<S> {
    pub fn new(inner: S, sample_buffer: Arc<std::sync::Mutex<FftSampleBuffers>>) -> Self {
        let channels = inner.channels();
        Self {
            inner,
            sample_buffer,
            channels,
            channel_idx: 0,
            frame_left: 0.0,
            frame_sum: 0.0,
            local_left: Vec::with_capacity(CAPTURE_BATCH_FRAMES),
            local_right: Vec::with_capacity(CAPTURE_BATCH_FRAMES),
        }
    }

    fn push_frame(&mut self, left: f32, right: f32) {
        if self.local_left.len() >= MAX_LOCAL_FRAMES {
            // Drop oldest whole frames if the GUI thread is stalled.
            let drop_n = self.local_left.len() - (MAX_LOCAL_FRAMES / 2);
            self.local_left.drain(..drop_n);
            self.local_right.drain(..drop_n);
        }
        self.local_left.push(left);
        self.local_right.push(right);

        if self.local_left.len() >= CAPTURE_BATCH_FRAMES {
            self.try_flush();
        }
    }

    fn try_flush(&mut self) {
        let Ok(mut buf) = self.sample_buffer.try_lock() else {
            return;
        };

        buf.left.extend_from_slice(&self.local_left);
        buf.right.extend_from_slice(&self.local_right);
        self.local_left.clear();
        self.local_right.clear();

        if buf.left.len() > 4096 {
            let drain_count = buf.left.len() - 2048;
            buf.left.drain(..drain_count);
            buf.right.drain(..drain_count);
        }
    }
}

impl<S: Source> Iterator for FftCaptureSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        let ch = self.channels.get();

        match ch {
            1 => self.push_frame(sample, sample),
            2 => {
                if self.channel_idx == 0 {
                    self.frame_left = sample;
                    self.channel_idx = 1;
                } else {
                    self.push_frame(self.frame_left, sample);
                    self.channel_idx = 0;
                }
            }
            _ => {
                self.frame_sum += sample;
                self.channel_idx += 1;
                if self.channel_idx >= ch {
                    let mono = self.frame_sum / ch as f32;
                    self.push_frame(mono, mono);
                    self.frame_sum = 0.0;
                    self.channel_idx = 0;
                }
            }
        }

        Some(sample)
    }
}

impl<S: Source> Source for FftCaptureSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> NonZero<u16> {
        self.channels
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        self.inner.try_seek(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_aiff_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        // FORM header: 4 ("AIFF") + COMM (26) + SSND (20) = 50 bytes.
        bytes.extend_from_slice(b"FORM");
        bytes.extend_from_slice(&50u32.to_be_bytes());
        bytes.extend_from_slice(b"AIFF");
        // COMM chunk: 1 channel, 2 frames, 16-bit, 44100 Hz (80-bit IEEE extended).
        bytes.extend_from_slice(b"COMM");
        bytes.extend_from_slice(&18u32.to_be_bytes());
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&16u16.to_be_bytes());
        bytes.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        // SSND chunk: offset (4) + block_size (4) + 2 mono s16be frames (4) = 12 bytes.
        bytes.extend_from_slice(b"SSND");
        bytes.extend_from_slice(&12u32.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&1000i16.to_be_bytes());
        bytes.extend_from_slice(&(-1000i16).to_be_bytes());
        bytes
    }

    fn minimal_caf_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        // File header: "caff", version 1, flags 0.
        bytes.extend_from_slice(b"caff");
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&0u16.to_be_bytes());
        // desc chunk (32 bytes): 44100 Hz lpcm, 16-bit BE, 1 channel, 2 bytes/packet.
        bytes.extend_from_slice(b"desc");
        bytes.extend_from_slice(&32i64.to_be_bytes());
        bytes.extend_from_slice(&44_100.0f64.to_be_bytes());
        bytes.extend_from_slice(b"lpcm");
        bytes.extend_from_slice(&0u32.to_be_bytes()); // format flags (BE signed int)
        bytes.extend_from_slice(&2u32.to_be_bytes()); // bytes per packet
        bytes.extend_from_slice(&1u32.to_be_bytes()); // frames per packet
        bytes.extend_from_slice(&1u32.to_be_bytes()); // channels per frame
        bytes.extend_from_slice(&16u32.to_be_bytes()); // bits per channel
        // data chunk: edit_count (4) + 2 mono s16be frames (4) = 8 bytes.
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&8i64.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&1000i16.to_be_bytes());
        bytes.extend_from_slice(&(-1000i16).to_be_bytes());
        bytes
    }

    #[test]
    fn decodes_aiff_and_caf_sources() {
        let dir = tempfile::tempdir().unwrap();

        for (name, data) in [
            ("sample.aiff", minimal_aiff_bytes()),
            ("sample.caf", minimal_caf_bytes()),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, data).unwrap();

            let mut source = CustomSymphoniaSource::open(&path).unwrap();
            assert!(source.total_duration().is_some(), "expected duration for {name}");
            assert!(source.next().is_some(), "expected decoded sample for {name}");
        }
    }
}
