//! NectAda desktop core engine: WASAPI loopback/render, USB/Wi-Fi transports,
//! Media Foundation DXVA H.264/HEVC decoder, shared-memory virtual camera bridge,
//! discovery, and live telemetry.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nectada_proto::{
    flags, CameraLens, ControlMessage, LatencyMode, StreamId, VideoCodec, VideoPreset,
    AUDIO_SAMPLE_RATE, CONTROL_PORT,
};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::{info, warn};

pub mod audio;
pub mod discovery;
pub mod transport;
pub mod video;

use audio::{
    compute_mono_peak, decode_pcm_to_f32, encode_stereo_i16_le, encode_stereo_i24_packed_le,
    AudioOutputSink, EchoGuardAndGate, NullAudioSink,
};
use transport::{
    build_media_packet, build_ping_packet, now_micros, ActiveTransport, AdbUsbTransport,
    ConnectedSession, LanUdpTransport, RttEstimator, Transport, UpstreamPacket,
};

/// Active Windows audio playback or VB-Cable sink endpoint metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_loopback: bool,
    pub is_vbcable: bool,
}

/// Physical transport type connecting PC and Android device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Usb,
    Wifi,
}

/// Android peer discovered via ADB USB or mDNS Wi-Fi.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub link_kind: LinkKind,
    pub serial: Option<String>,
}

/// Real-time telemetry snapshot polled by the Tauri desktop UI.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub connected: bool,
    pub link_kind: Option<LinkKind>,
    pub device_name: Option<String>,
    pub android_api: Option<u32>,
    pub rtt_ms: f32,
    pub jitter_ms: f32,
    pub tx_kbps: f32,
    pub rx_kbps: f32,
    pub dropped_packets: u64,
    pub speaker_active: bool,
    pub mic_active: bool,
    pub camera_active: bool,
    pub speaker_peak_l: f32,
    pub speaker_peak_r: f32,
    pub mic_peak: f32,
    pub phone_buffer_ms: f32,
    pub phone_underruns: u32,
    pub phone_battery_pct: u8,
    pub phone_temp_c: f32,
    pub oled_blackout: bool,
    pub video_fps: f32,
    pub vcam_registered: bool,
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub mic_test_state: String,
}

/// Downscaled RGBA camera preview frame returned to the desktop viewfinder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub frame_id: u64,
    pub rgba_base64: String,
}

#[derive(Debug, Clone)]
struct SpeakerConfig {
    enabled: bool,
    device_id: Option<String>,
    pcm_24bit: bool,
    latency_mode: LatencyMode,
    gain: f32,
    sync_windows_volume: bool,
}

impl Default for SpeakerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            device_id: None,
            pcm_24bit: true,
            latency_mode: LatencyMode::UltraGame,
            gain: 1.5,
            sync_windows_volume: true,
        }
    }
}

#[derive(Debug, Clone)]
struct MicConfig {
    enabled: bool,
    sink_device_id: Option<String>,
    gain: f32,
    echo_guard: bool,
}

impl Default for MicConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            sink_device_id: None,
            gain: 11.9,
            echo_guard: true,
        }
    }
}

#[derive(Debug, Clone)]
struct CameraConfig {
    enabled: bool,
    preset: VideoPreset,
    codec: VideoCodec,
    lens: CameraLens,
    torch: bool,
    lock_ae_af: bool,
}

impl Default for CameraConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: VideoPreset::Balanced,
            codec: VideoCodec::H264,
            lens: CameraLens::Front,
            torch: false,
            lock_ae_af: false,
        }
    }
}

struct SessionRuntime {
    transport: Arc<ActiveTransport>,
    tasks: Vec<JoinHandle<()>>,
    #[cfg(windows)]
    capture: Mutex<Option<audio::wasapi_capture::WasapiLoopbackCapture>>,
    #[cfg(windows)]
    speaker_pcm_tx: mpsc::Sender<Vec<f32>>,
}

struct EngineInner {
    telemetry: RwLock<TelemetrySnapshot>,
    speaker_cfg: RwLock<SpeakerConfig>,
    mic_cfg: RwLock<MicConfig>,
    camera_cfg: RwLock<CameraConfig>,
    preview: Arc<Mutex<Option<PreviewFrame>>>,
    session: tokio::sync::Mutex<Option<SessionRuntime>>,
    #[cfg(windows)]
    capture_shared: Arc<audio::wasapi_capture::CaptureSharedState>,
    #[cfg(windows)]
    vcam_host: Mutex<Option<video::vcam_host::VirtualCameraHost>>,
    speaker_seq: AtomicU32,
    ping_seq: AtomicU32,
    probe_id: AtomicU32,
    dropped_packets: AtomicU64,
    mic_peak_bits: AtomicU32,
    video_frames_window: AtomicU32,
    speaker_running: AtomicBool,
    mic_running: AtomicBool,
    camera_running: AtomicBool,
    mic_test_active: AtomicBool,
    mic_test_recording: AtomicBool,
    mic_test_buffer: Mutex<Vec<f32>>,
}

/// Thread-safe core NectAda engine consumed by `apps/desktop/src-tauri`.
#[derive(Clone)]
pub struct NectAdaEngine {
    inner: Arc<EngineInner>,
}

impl Default for NectAdaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl NectAdaEngine {
    pub fn new() -> Self {
        let initial = TelemetrySnapshot {
            vcam_registered: false,
            sample_rate: AUDIO_SAMPLE_RATE,
            bit_depth: 24,
            mic_test_state: "idle".to_string(),
            ..TelemetrySnapshot::default()
        };
        let engine = Self {
            inner: Arc::new(EngineInner {
                telemetry: RwLock::new(initial),
                speaker_cfg: RwLock::new(SpeakerConfig::default()),
                mic_cfg: RwLock::new(MicConfig::default()),
                camera_cfg: RwLock::new(CameraConfig::default()),
                preview: Arc::new(Mutex::new(None)),
                session: tokio::sync::Mutex::new(None),
                #[cfg(windows)]
                capture_shared: Arc::new(audio::wasapi_capture::CaptureSharedState::default()),
                #[cfg(windows)]
                vcam_host: Mutex::new(None),
                speaker_seq: AtomicU32::new(0),
                ping_seq: AtomicU32::new(0),
                probe_id: AtomicU32::new(0),
                dropped_packets: AtomicU64::new(0),
                mic_peak_bits: AtomicU32::new(0),
                video_frames_window: AtomicU32::new(0),
                speaker_running: AtomicBool::new(false),
                mic_running: AtomicBool::new(false),
                camera_running: AtomicBool::new(false),
                mic_test_active: AtomicBool::new(false),
                mic_test_recording: AtomicBool::new(false),
                mic_test_buffer: Mutex::new(Vec::new()),
            }),
        };
        engine.ensure_vcam_host();
        engine.inner.telemetry.write().vcam_registered = engine.vcam_status();
        engine
    }

    fn ensure_vcam_host(&self) {
        #[cfg(windows)]
        {
            if !video::shm::is_vcam_registered() {
                let _ = self.inner.vcam_host.lock().take();
                return;
            }
            let mut guard = self.inner.vcam_host.lock();
            if guard.is_none() {
                match video::vcam_host::VirtualCameraHost::start() {
                    Ok(host) => {
                        info!("NectAda virtual camera host started via MFCreateVirtualCamera");
                        *guard = Some(host);
                    }
                    Err(err) => {
                        warn!("failed to start NectAda virtual camera host: {err:#}");
                    }
                }
            }
        }
    }

    fn vcam_status(&self) -> bool {
        #[cfg(windows)]
        {
            video::shm::is_vcam_registered() && self.inner.vcam_host.lock().is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn list_playback_devices(&self) -> Result<Vec<AudioDeviceInfo>> {
        #[cfg(windows)]
        {
            audio::wasapi_capture::list_render_devices()
        }
        #[cfg(not(windows))]
        {
            Ok(Vec::new())
        }
    }

    pub fn list_vbcable_sinks(&self) -> Result<Vec<AudioDeviceInfo>> {
        #[cfg(windows)]
        {
            audio::wasapi_capture::list_vbcable_sinks()
        }
        #[cfg(not(windows))]
        {
            Ok(Vec::new())
        }
    }

    pub async fn discover_devices(&self) -> Result<Vec<DiscoveredDevice>> {
        self.ensure_vcam_host();
        self.inner.telemetry.write().vcam_registered = self.vcam_status();
        discovery::discover_all().await
    }

    pub async fn connect_usb(&self, serial: Option<String>) -> Result<()> {
        self.disconnect().await?;
        let session = AdbUsbTransport::connect(serial).await?;
        self.install_session(LinkKind::Usb, session).await
    }

    pub async fn connect_wifi(&self, host: String, port: u16) -> Result<()> {
        self.disconnect().await?;
        let port = if port == 0 { CONTROL_PORT } else { port };
        let session = LanUdpTransport::connect(&host, port).await?;
        self.install_session(LinkKind::Wifi, session).await
    }

    pub async fn disconnect(&self) -> Result<()> {
        let old = self.inner.session.lock().await.take();
        if let Some(rt) = old {
            #[cfg(windows)]
            if let Some(cap) = rt.capture.lock().take() {
                cap.stop();
            }
            for task in rt.tasks {
                task.abort();
            }
        }
        self.inner.speaker_running.store(false, Ordering::Release);
        self.inner.mic_running.store(false, Ordering::Release);
        self.inner.camera_running.store(false, Ordering::Release);
        self.inner.mic_test_active.store(false, Ordering::Release);
        self.inner.mic_test_recording.store(false, Ordering::Release);
        self.inner.mic_test_buffer.lock().clear();
        self.inner.mic_peak_bits.store(0, Ordering::Relaxed);
        #[cfg(windows)]
        {
            self.inner.capture_shared.peak_l_bits.store(0, Ordering::Relaxed);
            self.inner.capture_shared.peak_r_bits.store(0, Ordering::Relaxed);
        }

        let mut tel = self.inner.telemetry.write();
        tel.connected = false;
        tel.link_kind = None;
        tel.device_name = None;
        tel.android_api = None;
        tel.speaker_active = false;
        tel.mic_active = false;
        tel.camera_active = false;
        tel.tx_kbps = 0.0;
        tel.rx_kbps = 0.0;
        tel.video_fps = 0.0;
        tel.vcam_registered = self.vcam_status();
        tel.mic_test_state = "idle".to_string();
        Ok(())
    }

    pub async fn set_speaker_config(
        &self,
        enabled: bool,
        device_id: Option<String>,
        pcm_24bit: bool,
        latency_mode: LatencyMode,
        gain: f32,
        sync_windows_volume: bool,
    ) -> Result<()> {
        let prev_dev = {
            let mut cfg = self.inner.speaker_cfg.write();
            let prev = cfg.device_id.clone();
            cfg.enabled = enabled;
            cfg.device_id = device_id.clone();
            cfg.pcm_24bit = pcm_24bit;
            cfg.latency_mode = latency_mode;
            cfg.gain = gain.clamp(0.0, 2.0);
            cfg.sync_windows_volume = sync_windows_volume;
            prev
        };
        #[cfg(windows)]
        self.inner
            .capture_shared
            .sync_windows_volume
            .store(sync_windows_volume, Ordering::Relaxed);
        self.inner.speaker_running.store(enabled, Ordering::Release);
        {
            let mut tel = self.inner.telemetry.write();
            tel.speaker_active = enabled && tel.connected;
            tel.bit_depth = if pcm_24bit { 24 } else { 16 };
        }

        // Send updated audio config & restart loopback capture if device changed while connected.
        // Keep Android at unity gain (1.0) so gain + soft limiting is applied ONCE cleanly in f32 on PC.
        let mic_cfg = self.inner.mic_cfg.read().clone();
        if let Some(rt) = self.inner.session.lock().await.as_ref() {
            let _ = rt.transport.send_control(ControlMessage::ConfigureAudio {
                speaker_enabled: enabled,
                mic_enabled: mic_cfg.enabled,
                pcm_24bit,
                latency_mode,
                speaker_gain: 1.0,
                mic_gain: 1.0,
            });
            #[cfg(windows)]
            if prev_dev != device_id || !enabled {
                let old_cap = rt.capture.lock().take();
                if let Some(cap) = old_cap {
                    cap.stop();
                }
                if !enabled {
                    self.inner.capture_shared.peak_l_bits.store(0, Ordering::Relaxed);
                    self.inner.capture_shared.peak_r_bits.store(0, Ordering::Relaxed);
                }
            }
            #[cfg(windows)]
            if enabled && rt.capture.lock().is_none() {
                match audio::wasapi_capture::WasapiLoopbackCapture::start(
                    device_id,
                    rt.speaker_pcm_tx.clone(),
                    Arc::clone(&self.inner.capture_shared),
                ) {
                    Ok(new_cap) => *rt.capture.lock() = Some(new_cap),
                    Err(err) => warn!("failed to start loopback capture on device: {err:#}"),
                }
            }
        }
        #[cfg(not(windows))]
        let _ = prev_dev;
        Ok(())
    }

    pub async fn set_mic_config(
        &self,
        enabled: bool,
        sink_device_id: Option<String>,
        gain: f32,
        echo_guard: bool,
    ) -> Result<()> {
        let spk = self.inner.speaker_cfg.read().clone();
        #[cfg(windows)]
        if enabled {
            // Hard safety guard: never allow Mic to route into the Speaker loopback endpoint
            // or fall back to Windows default speakers when VB-Cable is not installed.
            audio::wasapi_render::validate_mic_sink(
                sink_device_id.as_deref(),
                spk.device_id.as_deref(),
            )?;
        }

        {
            let mut cfg = self.inner.mic_cfg.write();
            cfg.enabled = enabled;
            cfg.sink_device_id = sink_device_id;
            cfg.gain = gain.clamp(0.0, 16.0);
            cfg.echo_guard = echo_guard;
        }
        self.inner.mic_running.store(enabled, Ordering::Release);
        {
            let mut tel = self.inner.telemetry.write();
            tel.mic_active = enabled && tel.connected;
        }

        if let Some(rt) = self.inner.session.lock().await.as_ref() {
            let _ = rt.transport.send_control(ControlMessage::ConfigureAudio {
                speaker_enabled: spk.enabled,
                mic_enabled: enabled,
                pcm_24bit: spk.pcm_24bit,
                latency_mode: spk.latency_mode,
                speaker_gain: 1.0,
                mic_gain: 1.0,
            });
        }
        Ok(())
    }

    pub async fn set_camera_config(
        &self,
        enabled: bool,
        preset: VideoPreset,
        codec: VideoCodec,
        lens: CameraLens,
        torch: bool,
        lock_ae_af: bool,
    ) -> Result<()> {
        {
            let mut cfg = self.inner.camera_cfg.write();
            cfg.enabled = enabled;
            cfg.preset = preset;
            cfg.codec = codec;
            cfg.lens = lens;
            cfg.torch = torch;
            cfg.lock_ae_af = lock_ae_af;
        }
        if enabled {
            self.ensure_vcam_host();
        }
        self.inner.camera_running.store(enabled, Ordering::Release);
        {
            let mut tel = self.inner.telemetry.write();
            tel.camera_active = enabled && tel.connected;
            tel.vcam_registered = self.vcam_status();
        }

        if let Some(rt) = self.inner.session.lock().await.as_ref() {
            let _ = rt.transport.send_control(ControlMessage::ConfigureCamera {
                enabled,
                width: 1920,
                height: 1080,
                fps: 30,
                preset,
                codec,
                lens,
                torch,
                lock_ae_af,
            });
        }
        Ok(())
    }

    pub async fn set_oled_blackout(&self, enabled: bool) -> Result<()> {
        if let Some(rt) = self.inner.session.lock().await.as_ref() {
            rt.transport
                .send_control(ControlMessage::SetOledBlackout { enabled })?;
        }
        self.inner.telemetry.write().oled_blackout = enabled;
        Ok(())
    }

    pub async fn send_latency_impulse(&self) -> Result<u32> {
        let probe_id = self.inner.probe_id.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        #[cfg(windows)]
        self.inner.capture_shared.trigger_impulse();

        let guard = self.inner.session.lock().await;
        let rt = guard
            .as_ref()
            .context("cannot send latency impulse while disconnected")?;

        // Also send a direct speaker-stream click burst so impulse fires immediately even in silence.
        let spk_cfg = self.inner.speaker_cfg.read().clone();
        let impulse = audio::generate_impulse_click();
        let mut payload = Vec::new();
        let mut hdr_flags = flags::STEREO | flags::END_OR_KEYFRAME;
        if spk_cfg.pcm_24bit {
            hdr_flags |= flags::PCM_24BIT;
            encode_stereo_i24_packed_le(&impulse, 1.0, &mut payload);
        } else {
            encode_stereo_i16_le(&impulse, 1.0, &mut payload);
        }
        let seq = self.inner.speaker_seq.fetch_add(1, Ordering::AcqRel);
        let pkt = build_media_packet(StreamId::SpeakerPcm, hdr_flags, seq, now_micros(), &payload);
        let _ = rt.transport.send_media_raw(pkt);
        let _ = rt
            .transport
            .send_control(ControlMessage::LatencyImpulse { probe_id });
        Ok(probe_id)
    }

    /// Record 3.0 seconds from the phone's microphone (with speaker muted) and immediately play it
    /// back through the phone's speaker (with mic muted) so the user hears exact mic quality with
    /// zero acoustic feedback loop.
    pub async fn run_mic_test(&self) -> Result<()> {
        let transport = {
            let guard = self.inner.session.lock().await;
            let rt = guard
                .as_ref()
                .context("Connect to your Android phone first to test the microphone.")?;
            Arc::clone(&rt.transport)
        };

        if self
            .inner
            .mic_test_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            anyhow::bail!("Mic test is already running.");
        }

        // Helper closure to always restore audio routing and clear test flags cleanly.
        let restore = |inner: &EngineInner, tr: &ActiveTransport| {
            inner.mic_test_recording.store(false, Ordering::Release);
            inner.mic_test_buffer.lock().clear();
            let spk = inner.speaker_cfg.read().clone();
            let mic = inner.mic_cfg.read().clone();
            let _ = tr.send_control(ControlMessage::ConfigureAudio {
                speaker_enabled: spk.enabled,
                mic_enabled: mic.enabled,
                pcm_24bit: spk.pcm_24bit,
                latency_mode: spk.latency_mode,
                speaker_gain: 1.0,
                mic_gain: 1.0,
            });
            inner.telemetry.write().mic_test_state = "idle".to_string();
            inner.mic_test_active.store(false, Ordering::Release);
        };

        // Phase 1: Mute speaker, enable phone mic, record 3.0s of 48 kHz stereo samples.
        let (spk_cfg, _mic_cfg) = (
            self.inner.speaker_cfg.read().clone(),
            self.inner.mic_cfg.read().clone(),
        );
        {
            let mut buf = self.inner.mic_test_buffer.lock();
            buf.clear();
            buf.reserve(AUDIO_SAMPLE_RATE as usize * 3 * 2);
        }
        self.inner.telemetry.write().mic_test_state = "recording".to_string();
        self.inner.mic_test_recording.store(true, Ordering::Release);

        let _ = transport.send_control(ControlMessage::ConfigureAudio {
            speaker_enabled: false,
            mic_enabled: true,
            pcm_24bit: spk_cfg.pcm_24bit,
            latency_mode: spk_cfg.latency_mode,
            speaker_gain: 1.0,
            mic_gain: 1.0,
        });

        let target_samples = AUDIO_SAMPLE_RATE as usize * 3 * 2; // 3.0s stereo
        let rec_deadline = Instant::now() + Duration::from_millis(3400);
        while Instant::now() < rec_deadline {
            if !self.inner.telemetry.read().connected {
                restore(&self.inner, &transport);
                anyhow::bail!("Phone disconnected during mic test.");
            }
            if self.inner.mic_test_buffer.lock().len() >= target_samples {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        self.inner.mic_test_recording.store(false, Ordering::Release);
        let recorded = std::mem::take(&mut *self.inner.mic_test_buffer.lock());

        if recorded.len() < nectada_proto::AUDIO_FRAME_SAMPLES * 2 {
            restore(&self.inner, &transport);
            anyhow::bail!(
                "No microphone audio received from your phone. Grant Microphone permission in the Android NectAda app and try again."
            );
        }

        // Phase 2: Mute phone mic, enable phone speaker, replay recorded clip cleanly at exact 4.0 ms pace.
        self.inner.telemetry.write().mic_test_state = "playing".to_string();
        let _ = transport.send_control(ControlMessage::ConfigureAudio {
            speaker_enabled: true,
            mic_enabled: false,
            pcm_24bit: spk_cfg.pcm_24bit,
            latency_mode: spk_cfg.latency_mode,
            speaker_gain: 1.0,
            mic_gain: 1.0,
        });
        tokio::time::sleep(Duration::from_millis(80)).await;

        // Pace 4.0 ms audio frames on a blocking thread with wall-clock deadline + high-res timer
        // (tokio::time::interval on Windows ticks at 15.6 ms, which starves 4 ms audio buffers!).
        let inner_play = Arc::clone(&self.inner);
        let tr_play = Arc::clone(&transport);
        let pcm_24bit = spk_cfg.pcm_24bit;
        let playback_gain = spk_cfg.gain.max(1.0);
        let _ = tokio::task::spawn_blocking(move || {
            let chunk_samples = nectada_proto::AUDIO_FRAME_SAMPLES * 2;
            let mut encoded = Vec::with_capacity(1200);
            let start = Instant::now();
            #[cfg(windows)]
            let hi_res_timer = unsafe {
                use windows::Win32::System::Threading::{
                    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                };
                CreateWaitableTimerExW(
                    None,
                    None,
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
                .ok()
                .map(|h| {
                    let due = -20_000i64; // 2.0 ms periodic wakeup
                    let _ = SetWaitableTimer(h, &due, 2, None, None, false);
                    h
                })
            };

            // Pre-buffer 2 frames (8 ms) upfront so Oboe primes cleanly with zero initial stutter.
            for (idx, chunk) in recorded.chunks(chunk_samples).enumerate() {
                if !inner_play.telemetry.read().connected {
                    break;
                }
                if idx >= 2 {
                    let target_t = start + Duration::from_micros(((idx - 2) as u64) * 4_000);
                    while Instant::now() < target_t {
                        #[cfg(windows)]
                        if let Some(h) = hi_res_timer {
                            unsafe {
                                let _ = windows::Win32::System::Threading::WaitForSingleObject(h, 4);
                            }
                            continue;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }

                let mut frame = Vec::with_capacity(chunk_samples);
                frame.extend_from_slice(chunk);
                if frame.len() < chunk_samples {
                    frame.resize(chunk_samples, 0.0);
                }
                #[cfg(windows)]
                {
                    let (pl, pr) = audio::compute_stereo_peaks(&frame);
                    inner_play
                        .capture_shared
                        .peak_l_bits
                        .store(pl.to_bits(), Ordering::Relaxed);
                    inner_play
                        .capture_shared
                        .peak_r_bits
                        .store(pr.to_bits(), Ordering::Relaxed);
                }

                let mut hdr_flags = flags::STEREO;
                if pcm_24bit {
                    hdr_flags |= flags::PCM_24BIT;
                    encode_stereo_i24_packed_le(&frame, playback_gain, &mut encoded);
                } else {
                    encode_stereo_i16_le(&frame, playback_gain, &mut encoded);
                }
                let seq = inner_play.speaker_seq.fetch_add(1, Ordering::AcqRel);
                let pkt = build_media_packet(
                    StreamId::SpeakerPcm,
                    hdr_flags,
                    seq,
                    now_micros(),
                    &encoded,
                );
                let _ = tr_play.send_media_raw(pkt);
            }

            #[cfg(windows)]
            if let Some(h) = hi_res_timer {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
            }
        })
        .await;

        tokio::time::sleep(Duration::from_millis(80)).await;
        restore(&self.inner, &transport);
        Ok(())
    }

    pub fn telemetry(&self) -> TelemetrySnapshot {
        let mut snap = self.inner.telemetry.read().clone();
        #[cfg(windows)]
        {
            let (pl, pr) = self.inner.capture_shared.peaks();
            snap.speaker_peak_l = pl;
            snap.speaker_peak_r = pr;
        }
        snap.mic_peak = f32::from_bits(self.inner.mic_peak_bits.load(Ordering::Relaxed));
        snap.dropped_packets = self.inner.dropped_packets.load(Ordering::Relaxed);
        snap.vcam_registered = self.vcam_status();
        snap
    }

    pub fn latest_preview_frame(&self) -> Option<PreviewFrame> {
        self.inner.preview.lock().clone()
    }

    pub fn get_local_pairing_uri(&self) -> String {
        let ip = discovery::detect_local_ipv4();
        format!("nectada://{ip}:{CONTROL_PORT}")
    }

    async fn install_session(&self, link_kind: LinkKind, session: ConnectedSession) -> Result<()> {
        let transport = session.transport.clone();
        let spk_cfg = self.inner.speaker_cfg.read().clone();
        let mic_cfg = self.inner.mic_cfg.read().clone();
        let cam_cfg = self.inner.camera_cfg.read().clone();

        {
            let mut tel = self.inner.telemetry.write();
            tel.connected = true;
            tel.link_kind = Some(link_kind);
            tel.device_name = Some(session.device_name.clone());
            tel.android_api = Some(session.android_api);
            tel.speaker_active = spk_cfg.enabled;
            tel.mic_active = mic_cfg.enabled;
            tel.camera_active = cam_cfg.enabled;
            tel.sample_rate = AUDIO_SAMPLE_RATE;
            tel.bit_depth = if spk_cfg.pcm_24bit { 24 } else { 16 };
        }

        // Send initial config immediately after Hello/Welcome (Android stays at unity gain 1.0).
        let _ = transport.send_control(ControlMessage::ConfigureAudio {
            speaker_enabled: spk_cfg.enabled,
            mic_enabled: mic_cfg.enabled,
            pcm_24bit: spk_cfg.pcm_24bit,
            latency_mode: spk_cfg.latency_mode,
            speaker_gain: 1.0,
            mic_gain: 1.0,
        });
        if cam_cfg.enabled {
            let _ = transport.send_control(ControlMessage::ConfigureCamera {
                enabled: true,
                width: 1920,
                height: 1080,
                fps: 30,
                preset: cam_cfg.preset,
                codec: cam_cfg.codec,
                lens: cam_cfg.lens,
                torch: cam_cfg.torch,
                lock_ae_af: cam_cfg.lock_ae_af,
            });
        }

        let mut tasks = session.tasks;

        // 1. Control receive task (PhoneTelemetry updates)
        let inner_ctrl = Arc::clone(&self.inner);
        let mut ctrl_rx = session.control_rx;
        tasks.push(tokio::spawn(async move {
            while let Some(msg) = ctrl_rx.recv().await {
                if let ControlMessage::PhoneTelemetry {
                    buffer_fill_ms,
                    underruns,
                    battery_pct,
                    temp_c,
                    oled_blackout,
                    ..
                } = msg
                {
                    let mut tel = inner_ctrl.telemetry.write();
                    tel.phone_buffer_ms = buffer_fill_ms;
                    tel.phone_underruns = underruns;
                    tel.phone_battery_pct = battery_pct;
                    tel.phone_temp_c = temp_c;
                    tel.oled_blackout = oled_blackout;
                }
            }
        }));

        // 2. Heartbeat + media Ping + bitrate/FPS telemetry aggregator (1 Hz)
        let inner_hb = Arc::clone(&self.inner);
        let tr_hb = Arc::clone(&transport);
        let tx_bytes = session.tx_bytes;
        let rx_bytes = session.rx_bytes;
        tasks.push(tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            let mut last_tx = 0u64;
            let mut last_rx = 0u64;
            loop {
                interval.tick().await;
                let _ = tr_hb.send_control(ControlMessage::Heartbeat {
                    timestamp_us: now_micros(),
                });
                let seq = inner_hb.ping_seq.fetch_add(1, Ordering::AcqRel);
                *tr_hb.ping_sent_at.lock() = Some((seq, Instant::now()));
                let _ = tr_hb.send_media_raw(build_ping_packet(seq));

                let cur_tx = tx_bytes.load(Ordering::Relaxed);
                let cur_rx = rx_bytes.load(Ordering::Relaxed);
                let d_tx = cur_tx.saturating_sub(last_tx);
                let d_rx = cur_rx.saturating_sub(last_rx);
                last_tx = cur_tx;
                last_rx = cur_rx;

                let frames = inner_hb.video_frames_window.swap(0, Ordering::AcqRel);
                let mut tel = inner_hb.telemetry.write();
                tel.tx_kbps = (d_tx as f32 * 8.0) / 1000.0;
                tel.rx_kbps = (d_rx as f32 * 8.0) / 1000.0;
                tel.video_fps = frames as f32;
            }
        }));

        // 3. Upstream media demux task: Mic PCM -> WASAPI Render Sink, Video -> MF DXVA Decoder, Pong -> RTT
        let inner_up = Arc::clone(&self.inner);
        let tr_up = Arc::clone(&transport);
        let mut upstream_rx = session.upstream_rx;
        let (mic_tx, mut mic_rx) = mpsc::channel::<(bool, bool, Vec<u8>)>(64);
        let (vid_tx, mut vid_rx) = mpsc::channel::<(nectada_proto::MediaHeader, nectada_proto::VideoFragHeader, Vec<u8>)>(128);

        tasks.push(tokio::spawn(async move {
            let mut rtt = RttEstimator::default();
            while let Some(pkt) = upstream_rx.recv().await {
                match pkt {
                    UpstreamPacket::Pong { header } => {
                        let sent_opt = tr_up.ping_sent_at.lock().take();
                        if let Some((seq, t0)) = sent_opt {
                            if seq == header.seq {
                                rtt.record_sample(t0.elapsed().as_secs_f32() * 1000.0);
                                let mut tel = inner_up.telemetry.write();
                                tel.rtt_ms = rtt.rtt_ms();
                                tel.jitter_ms = rtt.jitter_ms();
                            }
                        }
                    }
                    UpstreamPacket::MicPcm { header, payload } => {
                        let is_24 = (header.flags & flags::PCM_24BIT) != 0;
                        let is_stereo = (header.flags & flags::STEREO) != 0;
                        let _ = mic_tx.try_send((is_24, is_stereo, payload));
                    }
                    UpstreamPacket::VideoFrag { header, frag, payload } => {
                        if vid_tx.try_send((header, frag, payload)).is_err() {
                            inner_up.dropped_packets.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
        }));

        // 4. Dedicated Mic Render task (VB-Cable / WASAPI render sink + EchoGuard)
        let inner_mic = Arc::clone(&self.inner);
        tasks.push(tokio::task::spawn_blocking(move || {
            let mut active_sink_key: Option<(Option<String>, Option<String>)> = None;
            let mut sink: Box<dyn AudioOutputSink> = Box::new(NullAudioSink::default());
            let mut gate = EchoGuardAndGate::default();
            let mut decoded = Vec::with_capacity(512);
            while let Some((is_24, is_stereo, payload)) = mic_rx.blocking_recv() {
                let testing_rec = inner_mic.mic_test_recording.load(Ordering::Acquire);
                let cfg = inner_mic.mic_cfg.read().clone();
                if !cfg.enabled && !testing_rec {
                    continue;
                }
                decode_pcm_to_f32(&payload, is_24, &mut decoded);
                if testing_rec {
                    // During 3s mic test, apply mic preamp gain + soft limiter (speaker is muted).
                    let g = cfg.gain.clamp(0.0, 16.0);
                    for s in &mut decoded {
                        *s = audio::soft_limit(*s * g);
                    }
                    let peak = compute_mono_peak(&decoded);
                    inner_mic
                        .mic_peak_bits
                        .store(peak.to_bits(), Ordering::Relaxed);
                    let mut buf = inner_mic.mic_test_buffer.lock();
                    const MAX_TEST_SAMPLES: usize = AUDIO_SAMPLE_RATE as usize * 4 * 2;
                    if buf.len() < MAX_TEST_SAMPLES {
                        if is_stereo {
                            buf.extend_from_slice(&decoded);
                        } else {
                            for &s in &decoded {
                                buf.push(s);
                                buf.push(s);
                            }
                        }
                    }
                    continue;
                }
                let spk_loopback_id = {
                    let spk = inner_mic.speaker_cfg.read();
                    if spk.enabled {
                        spk.device_id.clone()
                    } else {
                        None
                    }
                };
                let desired_key = Some((cfg.sink_device_id.clone(), spk_loopback_id.clone()));
                if desired_key != active_sink_key {
                    active_sink_key = desired_key;
                    sink = open_mic_sink(
                        cfg.sink_device_id.as_deref(),
                        spk_loopback_id.as_deref(),
                    );
                }
                #[cfg(windows)]
                {
                    let (pl, pr) = inner_mic.capture_shared.peaks();
                    gate.update_speaker_level(pl.max(pr));
                }
                gate.process(&mut decoded, cfg.gain, cfg.echo_guard);
                let peak = compute_mono_peak(&decoded);
                inner_mic
                    .mic_peak_bits
                    .store(peak.to_bits(), Ordering::Relaxed);
                let ch = if is_stereo { 2 } else { 1 };
                let _ = sink.write_samples(&decoded, ch);
            }
        }));

        // 5. Dedicated Video Decode + SHM task (Media Foundation DXVA -> C:\ProgramData\NectAda\video_frame.shm)
        let inner_vid = Arc::clone(&self.inner);
        let tr_vid = Arc::clone(&transport);
        tasks.push(tokio::task::spawn_blocking(move || {
            #[cfg(windows)]
            {
                let sink = match video::shm::SharedMemoryVideoSink::open() {
                    Ok(s) => s,
                    Err(err) => {
                        warn!("failed to open SHM video sink: {err:#}");
                        return;
                    }
                };
                let mut pipeline =
                    video::mf_decoder::VideoPipeline::new(sink, Arc::clone(&inner_vid.preview));
                while let Some((hdr, frag, payload)) = vid_rx.blocking_recv() {
                    if !inner_vid.camera_running.load(Ordering::Relaxed) {
                        continue;
                    }
                    let (decoded, dropped) = pipeline.push_fragment(&hdr, &frag, &payload);
                    if decoded > 0 {
                        inner_vid
                            .video_frames_window
                            .fetch_add(decoded as u32, Ordering::Relaxed);
                    }
                    if dropped {
                        inner_vid.dropped_packets.fetch_add(1, Ordering::Relaxed);
                        let _ = tr_vid.send_control(ControlMessage::RequestKeyframe);
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (inner_vid, tr_vid, &mut vid_rx);
            }
        }));

        // 6. WASAPI Loopback capture -> Speaker PCM packets
        #[cfg(windows)]
        let (capture_opt, speaker_pcm_tx) = {
            let (pcm_tx, mut pcm_rx) = mpsc::channel::<Vec<f32>>(64);
            let cap_opt = if spk_cfg.enabled {
                match audio::wasapi_capture::WasapiLoopbackCapture::start(
                    spk_cfg.device_id.clone(),
                    pcm_tx.clone(),
                    Arc::clone(&self.inner.capture_shared),
                ) {
                    Ok(c) => Some(c),
                    Err(err) => {
                        warn!("WASAPI loopback capture unavailable: {err:#}");
                        None
                    }
                }
            } else {
                None
            };
            let inner_spk = Arc::clone(&self.inner);
            let tr_spk = Arc::clone(&transport);
            tasks.push(tokio::spawn(async move {
                let mut encoded = Vec::with_capacity(1200);
                while let Some(frame) = pcm_rx.recv().await {
                    if inner_spk.mic_test_active.load(Ordering::Relaxed) {
                        continue;
                    }
                    let cfg = inner_spk.speaker_cfg.read().clone();
                    if !cfg.enabled {
                        continue;
                    }
                    let mut hdr_flags = flags::STEREO;
                    if cfg.pcm_24bit {
                        hdr_flags |= flags::PCM_24BIT;
                        encode_stereo_i24_packed_le(&frame, cfg.gain, &mut encoded);
                    } else {
                        encode_stereo_i16_le(&frame, cfg.gain, &mut encoded);
                    }
                    let seq = inner_spk.speaker_seq.fetch_add(1, Ordering::AcqRel);
                    let pkt = build_media_packet(
                        StreamId::SpeakerPcm,
                        hdr_flags,
                        seq,
                        now_micros(),
                        &encoded,
                    );
                    if tr_spk.send_media_raw(pkt).is_err() {
                        inner_spk.dropped_packets.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }));
            (cap_opt, pcm_tx)
        };

        info!("NectAda session connected ({link_kind:?})");
        *self.inner.session.lock().await = Some(SessionRuntime {
            transport,
            tasks,
            #[cfg(windows)]
            capture: Mutex::new(capture_opt),
            #[cfg(windows)]
            speaker_pcm_tx,
        });
        Ok(())
    }
}

fn open_mic_sink(
    device_id: Option<&str>,
    loopback_device_id: Option<&str>,
) -> Box<dyn AudioOutputSink> {
    #[cfg(windows)]
    {
        match audio::wasapi_render::WasapiRenderSink::open(device_id, loopback_device_id) {
            Ok(s) => Box::new(s),
            Err(err) => {
                warn!("WASAPI render sink unavailable ({err:#}); using NullAudioSink");
                Box::new(NullAudioSink::default())
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (device_id, loopback_device_id);
        Box::new(NullAudioSink::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_uri_has_expected_scheme_and_port() {
        let engine = NectAdaEngine::new();
        let uri = engine.get_local_pairing_uri();
        assert!(uri.starts_with("nectada://"));
        assert!(uri.ends_with(&format!(":{CONTROL_PORT}")));
    }

    #[test]
    fn telemetry_defaults_match_48khz_24bit() {
        let engine = NectAdaEngine::new();
        let tel = engine.telemetry();
        assert!(!tel.connected);
        assert_eq!(tel.sample_rate, 48_000);
        assert_eq!(tel.bit_depth, 24);
        assert!(engine.latest_preview_frame().is_none());
    }
}
