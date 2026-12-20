//! Audio DSP helpers, format conversion, resampling, ring buffer, echo-guard,
//! and the `AudioOutputSink` trait.

use anyhow::Result;
use nectada_proto::{AUDIO_FRAME_SAMPLES, AUDIO_SAMPLE_RATE};
use std::collections::VecDeque;

#[cfg(windows)]
pub mod wasapi_capture;
#[cfg(windows)]
pub mod wasapi_render;

/// RAII guard registering the current thread with Windows MMCSS (`"Pro Audio"`) for
/// low-jitter real-time audio scheduling, reverting cleanly on drop.
#[cfg(windows)]
pub struct MmcssGuard {
    handle: Option<windows::Win32::Foundation::HANDLE>,
}

#[cfg(windows)]
impl MmcssGuard {
    pub fn enter_pro_audio() -> Self {
        use windows::core::w;
        use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
        let mut task_index = 0u32;
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) }
            .ok()
            .filter(|h| !h.is_invalid());
        Self { handle }
    }
}

#[cfg(windows)]
impl Drop for MmcssGuard {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = windows::Win32::System::Threading::AvRevertMmThreadCharacteristics(h);
            }
        }
    }
}

/// Source/sink sample encoding formats encountered in Windows WASAPI shared mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmFormat {
    Float32,
    Int16,
    Int24Packed,
    Int32,
}

/// Sink abstraction allowing VB-Cable (`WasapiRenderSink`) to be swapped later for a
/// custom signed SysVAD kernel audio driver with zero protocol changes.
pub trait AudioOutputSink: Send {
    fn name(&self) -> &str;
    /// Write interleaved PCM samples (normalized `-1.0..=1.0`, at 48 kHz).
    fn write_samples(&mut self, samples: &[f32], channels: u16) -> Result<()>;
}

/// Drop-in silent sink used when no playback device is available or in tests.
#[derive(Debug, Default)]
pub struct NullAudioSink {
    pub frames_written: u64,
}

impl AudioOutputSink for NullAudioSink {
    fn name(&self) -> &str {
        "Null Sink"
    }

    fn write_samples(&mut self, samples: &[f32], channels: u16) -> Result<()> {
        let ch = channels.max(1) as usize;
        self.frames_written += (samples.len() / ch) as u64;
        Ok(())
    }
}

/// Bounded ring buffer with drop-oldest semantics to cap audio latency under jitter.
#[derive(Debug, Clone)]
pub struct SampleRingBuffer<T> {
    buf: VecDeque<T>,
    capacity: usize,
    dropped: u64,
}

impl<T: Copy> SampleRingBuffer<T> {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            buf: VecDeque::with_capacity(cap),
            capacity: cap,
            dropped: 0,
        }
    }

    pub fn push_slice(&mut self, items: &[T]) {
        for &item in items {
            if self.buf.len() == self.capacity {
                self.buf.pop_front();
                self.dropped = self.dropped.saturating_add(1);
            }
            self.buf.push_back(item);
        }
    }

    pub fn pop_into(&mut self, dst: &mut [T]) -> usize {
        let n = dst.len().min(self.buf.len());
        for slot in dst.iter_mut().take(n) {
            *slot = self.buf.pop_front().unwrap();
        }
        n
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// Convert raw WASAPI capture bytes into interleaved stereo `f32` (`-1.0..=1.0`).
/// Supports mono (duplicated to L/R), stereo, and multichannel (takes L/R channels 0 and 1).
pub fn convert_to_stereo_f32(raw: &[u8], channels: u16, format: PcmFormat, out: &mut Vec<f32>) {
    let ch = channels.max(1) as usize;
    let bps = match format {
        PcmFormat::Float32 | PcmFormat::Int32 => 4,
        PcmFormat::Int24Packed => 3,
        PcmFormat::Int16 => 2,
    };
    let frame_bytes = ch * bps;
    let frame_count = raw.len() / frame_bytes;
    out.clear();
    out.reserve(frame_count * 2);

    for f in 0..frame_count {
        let base = f * frame_bytes;
        let l = read_sample_f32(&raw[base..base + bps], format);
        let r = if ch >= 2 {
            read_sample_f32(&raw[base + bps..base + 2 * bps], format)
        } else {
            l
        };
        out.push(l);
        out.push(r);
    }
}

/// Decode incoming wire PCM (16-bit LE or 24-bit packed LE) into normalized `f32` samples.
pub fn decode_pcm_to_f32(raw: &[u8], pcm_24bit: bool, out: &mut Vec<f32>) {
    out.clear();
    if pcm_24bit {
        let count = raw.len() / 3;
        out.reserve(count);
        for i in 0..count {
            out.push(read_sample_f32(&raw[i * 3..i * 3 + 3], PcmFormat::Int24Packed));
        }
    } else {
        let count = raw.len() / 2;
        out.reserve(count);
        for i in 0..count {
            out.push(read_sample_f32(&raw[i * 2..i * 2 + 2], PcmFormat::Int16));
        }
    }
}

#[inline]
fn read_sample_f32(bytes: &[u8], format: PcmFormat) -> f32 {
    match format {
        PcmFormat::Float32 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
            .clamp(-1.0, 1.0),
        PcmFormat::Int16 => i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32_768.0,
        PcmFormat::Int24Packed => {
            let v = ((bytes[0] as i32) | ((bytes[1] as i32) << 8) | ((bytes[2] as i32) << 16))
                << 8;
            (v >> 8) as f32 / 8_388_608.0
        }
        PcmFormat::Int32 => {
            i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32 / 2_147_483_648.0
        }
    }
}

/// Encode interleaved stereo `f32` samples into 16-bit LE PCM bytes.
pub fn encode_stereo_i16_le(samples: &[f32], gain: f32, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 2);
    let boost = gain > 1.0;
    for &s in samples {
        let scaled = if boost {
            soft_limit(s * gain)
        } else {
            (s * gain).clamp(-1.0, 1.0)
        };
        let q = (scaled * 32_767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
}

/// Encode interleaved stereo `f32` samples into 24-bit packed LE PCM bytes.
pub fn encode_stereo_i24_packed_le(samples: &[f32], gain: f32, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(samples.len() * 3);
    let boost = gain > 1.0;
    for &s in samples {
        let scaled = if boost {
            soft_limit(s * gain)
        } else {
            (s * gain).clamp(-1.0, 1.0)
        };
        let q = (scaled * 8_388_607.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
        let b = q.to_le_bytes();
        out.extend_from_slice(&b[0..3]);
    }
}

/// Stateful stereo linear resampler converting `in_rate` Hz → `out_rate` Hz while preserving
/// sub-sample phase and the last input frame across streaming chunks.
#[derive(Debug, Clone)]
pub struct LinearResampler {
    in_rate: u32,
    out_rate: u32,
    phase: f64,
    prev_l: f32,
    prev_r: f32,
    has_prev: bool,
}

impl LinearResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            in_rate: in_rate.max(1),
            out_rate: out_rate.max(1),
            phase: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            has_prev: false,
        }
    }

    pub fn in_rate(&self) -> u32 {
        self.in_rate
    }

    pub fn out_rate(&self) -> u32 {
        self.out_rate
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.prev_l = 0.0;
        self.prev_r = 0.0;
        self.has_prev = false;
    }

    /// Process interleaved stereo `input` frames and append resampled stereo frames to `out`.
    pub fn process_stereo(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let frames = input.len() / 2;
        if frames == 0 {
            return;
        }
        if self.in_rate == self.out_rate {
            out.extend_from_slice(&input[..frames * 2]);
            self.prev_l = input[(frames - 1) * 2];
            self.prev_r = input[(frames - 1) * 2 + 1];
            self.has_prev = true;
            return;
        }

        let step = self.in_rate as f64 / self.out_rate as f64;
        if !self.has_prev {
            self.prev_l = input[0];
            self.prev_r = input[1];
            self.has_prev = true;
        }

        // Virtual timeline: index 0 is `prev`, indices 1..=frames are `input[0..frames]`.
        let max_pos = frames as f64;
        while self.phase < max_pos {
            let idx = self.phase.floor() as usize;
            let frac = (self.phase - idx as f64) as f32;

            let (l0, r0) = if idx == 0 {
                (self.prev_l, self.prev_r)
            } else {
                let i = idx - 1;
                (input[i * 2], input[i * 2 + 1])
            };
            let (l1, r1) = if idx < frames {
                (input[idx * 2], input[idx * 2 + 1])
            } else {
                (input[(frames - 1) * 2], input[(frames - 1) * 2 + 1])
            };

            out.push(l0 + (l1 - l0) * frac);
            out.push(r0 + (r1 - r0) * frac);
            self.phase += step;
        }

        self.phase -= frames as f64;
        self.prev_l = input[(frames - 1) * 2];
        self.prev_r = input[(frames - 1) * 2 + 1];
    }
}

/// Compute absolute peak levels `(left, right)` in `0.0..=1.0` for interleaved stereo audio.
pub fn compute_stereo_peaks(stereo: &[f32]) -> (f32, f32) {
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    for chunk in stereo.chunks_exact(2) {
        peak_l = peak_l.max(chunk[0].abs());
        peak_r = peak_r.max(chunk[1].abs());
    }
    (peak_l.min(1.0), peak_r.min(1.0))
}

/// Compute absolute peak level in `0.0..=1.0` for mono/interleaved audio.
pub fn compute_mono_peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0f32, |acc, &s| acc.max(s.abs()))
        .min(1.0)
}

/// Generate a crisp 2 ms latency probe click impulse (interleaved stereo @ 48 kHz = 96 frames).
pub fn generate_impulse_click() -> Vec<f32> {
    let frames = (AUDIO_SAMPLE_RATE as usize * 2) / 1000; // 96 frames
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / AUDIO_SAMPLE_RATE as f32;
        // 2 kHz single-burst raised-cosine windowed impulse, loud and unmistakable.
        let env = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / frames as f32).cos());
        let val = env * (2.0 * std::f32::consts::PI * 2000.0 * t).sin() * 0.9;
        out.push(val);
        out.push(val);
    }
    out
}

/// Packetizer accumulating stereo `f32` frames and emitting exact 192-frame (4.0 ms) slices.
pub struct AudioPacketizer {
    buf: Vec<f32>,
    target_samples: usize,
}

impl Default for AudioPacketizer {
    fn default() -> Self {
        Self::new(AUDIO_FRAME_SAMPLES)
    }
}

impl AudioPacketizer {
    pub fn new(frames_per_packet: usize) -> Self {
        Self {
            buf: Vec::with_capacity(frames_per_packet * 4),
            target_samples: frames_per_packet * 2,
        }
    }

    pub fn push_stereo(&mut self, stereo: &[f32], mut emit: impl FnMut(&[f32])) {
        self.buf.extend_from_slice(stereo);
        let mut offset = 0;
        while self.buf.len() - offset >= self.target_samples {
            emit(&self.buf[offset..offset + self.target_samples]);
            offset += self.target_samples;
        }
        if offset > 0 {
            self.buf.drain(..offset);
        }
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

/// Combined soft noise gate + echo-guard ducker for the phone microphone uplink.
#[derive(Debug, Clone)]
pub struct EchoGuardAndGate {
    gate_threshold: f32,
    gate_gain: f32,
    duck_gain: f32,
    speaker_env: f32,
}

impl Default for EchoGuardAndGate {
    fn default() -> Self {
        Self {
            gate_threshold: 0.0018, // ~ -55 dBFS floor gate (preserves quiet UNPROCESSED speech)
            gate_gain: 1.0,
            duck_gain: 1.0,
            speaker_env: 0.0,
        }
    }
}

/// Transparent soft limiter above 0.85 so high digital preamp gain (+10..20 dB) stays loud
/// and clean without harsh hard-clipping on plosives or claps.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.85;
    let ax = x.abs();
    if ax <= KNEE {
        x
    } else {
        let excess = (ax - KNEE) / (1.0 - KNEE);
        let limited = KNEE + (1.0 - KNEE) * excess.tanh();
        x.signum() * limited.min(1.0)
    }
}

impl EchoGuardAndGate {
    /// Update smoothed speaker level from loopback playback peak (`0.0..=1.0`).
    pub fn update_speaker_level(&mut self, peak: f32) {
        let p = peak.clamp(0.0, 1.0);
        if p > self.speaker_env {
            self.speaker_env = self.speaker_env * 0.4 + p * 0.6;
        } else {
            self.speaker_env = self.speaker_env * 0.92 + p * 0.08;
        }
    }

    /// Process microphone samples in place applying `gain`, optional soft gate, echo ducking,
    /// and a transparent soft limiter.
    pub fn process(&mut self, samples: &mut [f32], gain: f32, echo_guard: bool) {
        let peak = compute_mono_peak(samples);
        let target_gate = if peak < self.gate_threshold {
            0.25
        } else {
            1.0
        };
        self.gate_gain = self.gate_gain * 0.8 + target_gate * 0.2;

        // When speaker output is loud, gently attenuate mic to suppress acoustic bleed.
        let target_duck = if echo_guard && self.speaker_env > 0.12 {
            (1.0 - (self.speaker_env - 0.12) * 1.1).clamp(0.25, 1.0)
        } else {
            1.0
        };
        self.duck_gain = self.duck_gain * 0.7 + target_duck * 0.3;

        let total_gain = gain * self.gate_gain * self.duck_gain;
        for s in samples.iter_mut() {
            *s = soft_limit(*s * total_gain);
        }
    }

    pub fn current_duck_gain(&self) -> f32 {
        self.duck_gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_to_i16_conversion_and_roundtrip() {
        let input = [-1.0f32, -0.5, 0.0, 0.5, 1.0, 1.5];
        let mut encoded = Vec::new();
        encode_stereo_i16_le(&input, 1.0, &mut encoded);
        assert_eq!(encoded.len(), input.len() * 2);

        let mut decoded = Vec::new();
        decode_pcm_to_f32(&encoded, false, &mut decoded);
        assert_eq!(decoded.len(), input.len());
        assert!((decoded[0] + 1.0).abs() < 0.001);
        assert!((decoded[1] + 0.5).abs() < 0.001);
        assert!(decoded[2].abs() < 0.001);
        assert!((decoded[3] - 0.5).abs() < 0.001);
        assert!((decoded[4] - 1.0).abs() < 0.001);
        // Clamped from 1.5
        assert!((decoded[5] - 1.0).abs() < 0.001);
    }

    #[test]
    fn f32_to_i24_packed_conversion_and_roundtrip() {
        let input = [-1.0f32, -0.25, 0.0, 0.25, 0.75, 1.0];
        let mut encoded = Vec::new();
        encode_stereo_i24_packed_le(&input, 1.0, &mut encoded);
        assert_eq!(encoded.len(), input.len() * 3);

        let mut decoded = Vec::new();
        decode_pcm_to_f32(&encoded, true, &mut decoded);
        assert_eq!(decoded.len(), input.len());
        for (a, b) in input.iter().zip(decoded.iter()) {
            assert!((a - b).abs() < 0.0001, "expected {a}, got {b}");
        }
    }

    #[test]
    fn linear_resampler_44100_to_48000_length_and_sine_continuity() {
        let mut rs = LinearResampler::new(44_100, 48_000);
        let in_frames = 4410; // 100 ms
        let mut input = Vec::with_capacity(in_frames * 2);
        for i in 0..in_frames {
            let t = i as f32 / 44_100.0;
            let s = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.5;
            input.push(s);
            input.push(-s);
        }

        let mut out = Vec::new();
        // Feed in 10 smaller chunks to verify phase continuity
        for chunk in input.chunks(441 * 2) {
            rs.process_stereo(chunk, &mut out);
        }

        let out_frames = out.len() / 2;
        assert!(
            (out_frames as i32 - 4800).abs() <= 2,
            "expected ~4800 frames, got {out_frames}"
        );
        // Verify L and R stayed anti-phase and bounded
        for frame in out.chunks_exact(2) {
            assert!((frame[0] + frame[1]).abs() < 1e-4);
            assert!(frame[0].abs() <= 0.51);
        }
    }

    #[test]
    fn peak_meters_and_packetizer() {
        let stereo = [0.1f32, -0.8, 0.45, 0.2, -0.3, 0.1];
        let (pl, pr) = compute_stereo_peaks(&stereo);
        assert!((pl - 0.45).abs() < 1e-6);
        assert!((pr - 0.8).abs() < 1e-6);
        assert!((compute_mono_peak(&stereo) - 0.8).abs() < 1e-6);

        let mut pkt = AudioPacketizer::new(192);
        let mut packets = 0usize;
        let big = vec![0.25f32; 192 * 2 * 2 + 50 * 2];
        pkt.push_stereo(&big, |chunk| {
            assert_eq!(chunk.len(), 192 * 2);
            packets += 1;
        });
        assert_eq!(packets, 2);
    }

    #[test]
    fn echo_guard_attenuates_when_speaker_loud() {
        let mut eg = EchoGuardAndGate::default();
        for _ in 0..20 {
            eg.update_speaker_level(0.9);
        }
        let mut mic = vec![0.5f32; 64];
        for _ in 0..10 {
            eg.process(&mut mic, 1.0, true);
        }
        assert!(
            eg.current_duck_gain() < 0.4,
            "expected ducking below 0.4, got {}",
            eg.current_duck_gain()
        );
        assert!(mic.iter().all(|&s| s.abs() < 0.25));

        // Without echo guard, duck gain recovers to 1.0
        let mut eg2 = EchoGuardAndGate::default();
        for _ in 0..20 {
            eg2.update_speaker_level(0.9);
        }
        let mut mic2 = vec![0.5f32; 64];
        eg2.process(&mut mic2, 1.0, false);
        assert!((eg2.current_duck_gain() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn ring_buffer_drops_oldest_on_overflow() {
        let mut rb = SampleRingBuffer::new(4);
        rb.push_slice(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(rb.len(), 4);
        assert_eq!(rb.dropped(), 2);
        let mut out = [0; 4];
        assert_eq!(rb.pop_into(&mut out), 4);
        assert_eq!(out, [3, 4, 5, 6]);
    }
}
