//! NectAda desktop core engine: WASAPI loopback/render, USB/Wi-Fi transports,
//! Media Foundation DXVA H.264/HEVC decoder, shared-memory virtual camera bridge,
//! discovery, and live telemetry.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nectada_proto::{
    flags, CameraLens, ClipboardKind, ControlMessage, DisplayBitratePreset, DisplayResolutionPreset,
    DockAction, DockMacroButton, LatencyMode, StreamId, VideoCodec, VideoPreset, AUDIO_SAMPLE_RATE,
    CONTROL_PORT,
};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::{info, warn};

pub mod audio;
pub mod discovery;
pub mod display;
pub mod dock;
pub mod input;
pub mod settings;
pub mod transport;
pub mod trust;
pub mod usb_tether;
pub mod video;

pub use display::{DisplayMonitorInfo, MonitorRect, VddStatus};
pub use dock::UpdateCheckResult;
pub use settings::{
    AppSettings, CameraSettings, CustomDockMacro, CustomMacroAction, DisplaySettings, MicSettings,
    SpeakerSettings,
};
pub use trust::TrustedDeviceInfo;
pub use usb_tether::{UsbTetherAdapter, UsbTetherStatus};

use audio::{
    compute_mono_peak, decode_pcm_to_f32, encode_stereo_i16_le, encode_stereo_i24_packed_le,
    AudioOutputSink, EchoGuardAndGate, NullAudioSink,
};
use transport::{
    build_media_packet, build_ping_packet, now_micros, ActiveTransport, ConnectedSession,
    Transport, UsbTetherTransport,
};

/// Monotonic milliseconds since first call, offset by 1000 so `0` unambiguously means "never".
pub(crate) fn monotonic_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    (start.elapsed().as_millis() as u64).saturating_add(1_000)
}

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
    UsbTether,
}

/// Android peer discovered via Local-Only USB Tethering.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub link_kind: LinkKind,
    pub serial: Option<String>,
    pub local_bind_ip: Option<String>,
    pub local_only: Option<bool>,
}

/// Real-time telemetry snapshot polled by the Tauri desktop UI.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub connected: bool,
    pub encrypted: bool,
    pub link_kind: Option<LinkKind>,
    pub device_id: Option<String>,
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
    pub usb_tether_local_only: Option<bool>,
    pub app_version: String,
    pub peer_app_version: Option<String>,
    pub version_mismatch: bool,
    pub display_active: bool,
    pub display_fps: f32,
    pub display_width: u32,
    pub display_height: u32,
    pub display_encoder: Option<String>,
    pub vdd_installed: bool,
}

/// Lightweight real-time audio meter snapshot for high-frequency UI VU polling.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct AudioLevelSnapshot {
    pub connected: bool,
    pub speaker_active: bool,
    pub mic_active: bool,
    pub speaker_peak_l: f32,
    pub speaker_peak_r: f32,
    pub mic_peak: f32,
}

/// Downscaled raw RGBA camera preview frame stored internally and exposed for zero-Base64 IPC.
#[derive(Debug, Clone)]
pub struct RawPreviewFrame {
    pub width: u32,
    pub height: u32,
    pub frame_id: u64,
    pub rgba: Vec<u8>,
}

/// Downscaled RGBA camera preview frame returned to the desktop viewfinder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub frame_id: u64,
    pub rgba_base64: String,
}

type SpeakerConfig = SpeakerSettings;
type MicConfig = MicSettings;
type CameraConfig = CameraSettings;

struct SessionRuntime {
    session_gen: u64,
    transport: Arc<ActiveTransport>,
    tasks: Vec<JoinHandle<()>>,
    #[cfg(windows)]
    capture: Mutex<Option<audio::wasapi_capture::WasapiLoopbackCapture>>,
    #[cfg(windows)]
    speaker_pcm_tx: mpsc::Sender<Vec<f32>>,
}

/// RAII guard lowering a worker thread (e.g. video decode) to `THREAD_PRIORITY_BELOW_NORMAL`
/// so it never preempts game render threads or MMCSS audio threads, restoring normal priority on drop.
#[cfg(windows)]
pub(crate) struct BelowNormalPriorityGuard(bool);

#[cfg(windows)]
impl BelowNormalPriorityGuard {
    pub(crate) fn enter() -> Self {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        let ok = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) }
            .is_ok();
        Self(ok)
    }
}

#[cfg(windows)]
impl Drop for BelowNormalPriorityGuard {
    fn drop(&mut self) {
        if self.0 {
            use windows::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_NORMAL,
            };
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
            }
        }
    }
}

struct ActiveSessionRefs {
    transport: Arc<ActiveTransport>,
    rtt_ms_bits: Arc<AtomicU32>,
    jitter_ms_bits: Arc<AtomicU32>,
    dropped_video_frags: Arc<AtomicU64>,
}

struct EngineInner {
    telemetry: RwLock<TelemetrySnapshot>,
    trust_store: Mutex<trust::TrustStore>,
    speaker_cfg: RwLock<SpeakerConfig>,
    speaker_cfg_gen: AtomicU64,
    mic_cfg: RwLock<MicConfig>,
    mic_cfg_gen: AtomicU64,
    camera_cfg: RwLock<CameraConfig>,
    display_cfg: RwLock<DisplaySettings>,
    active_display_rect: Arc<RwLock<Option<MonitorRect>>>,
    display_stream: Mutex<Option<display::DisplayStreamHandle>>,
    display_keyframe_req: Arc<AtomicBool>,
    display_stats: Arc<display::DisplayStreamStats>,
    vdd_installed: AtomicBool,
    dock_macros: RwLock<Vec<CustomDockMacro>>,
    recent_events: Mutex<VecDeque<String>>,
    run_in_background: AtomicBool,
    auto_connect_usb_tether: AtomicBool,
    usb_tether_bind_ip: RwLock<Option<String>>,
    settings_save_lock: Mutex<()>,
    camera_standby: AtomicBool,
    preview: Arc<Mutex<Option<RawPreviewFrame>>>,
    last_preview_poll_ms: Arc<AtomicU64>,
    vcam_registered: AtomicBool,
    session_gen: AtomicU64,
    session: tokio::sync::Mutex<Option<SessionRuntime>>,
    active_session: Mutex<Option<ActiveSessionRefs>>,
    #[cfg(windows)]
    capture_shared: Arc<audio::wasapi_capture::CaptureSharedState>,
    #[cfg(windows)]
    vcam_host: Mutex<Option<video::vcam_host::VirtualCameraHost>>,
    speaker_seq: AtomicU32,
    ping_seq: AtomicU32,
    display_seq: Arc<AtomicU32>,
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
    remote_settings_revision: AtomicU64,
    dock_state_notify: Arc<tokio::sync::Notify>,
}

/// Immediately wake the phone camera from zero-heat consumer-aware standby when a virtual camera
/// consumer or desktop preview viewfinder requests frames.
fn wake_camera_from_standby(inner: &EngineInner) {
    if !inner.camera_running.load(Ordering::Acquire) {
        return;
    }
    if inner
        .camera_standby
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let cam_cfg = inner.camera_cfg.read().clone();
        if cam_cfg.enabled {
            let tr_opt = inner
                .active_session
                .lock()
                .as_ref()
                .map(|s| Arc::clone(&s.transport));
            if let Some(tr) = tr_opt {
                info!("Waking phone camera from consumer-aware standby");
                let _ = tr.send_control(ControlMessage::ConfigureCamera {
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
                let _ = tr.send_control(ControlMessage::RequestKeyframe);
            }
        }
    }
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
        let saved = AppSettings::load();

        #[cfg(windows)]
        let initial_vcam_registered = video::shm::is_vcam_registered();
        #[cfg(not(windows))]
        let initial_vcam_registered = false;

        let initial_vdd_installed = display::is_parsec_vdd_installed();

        let initial = TelemetrySnapshot {
            vcam_registered: false,
            vdd_installed: initial_vdd_installed,
            sample_rate: AUDIO_SAMPLE_RATE,
            bit_depth: if saved.speaker.pcm_24bit { 24 } else { 16 },
            mic_test_state: "idle".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            peer_app_version: None,
            version_mismatch: false,
            ..TelemetrySnapshot::default()
        };
        #[cfg(windows)]
        let capture_shared = {
            let shared = Arc::new(audio::wasapi_capture::CaptureSharedState::default());
            shared
                .sync_windows_volume
                .store(saved.speaker.sync_windows_volume, Ordering::Relaxed);
            shared
        };
        let engine = Self {
            inner: Arc::new(EngineInner {
                telemetry: RwLock::new(initial),
                trust_store: Mutex::new(trust::TrustStore::load()),
                speaker_cfg: RwLock::new(saved.speaker),
                speaker_cfg_gen: AtomicU64::new(0),
                mic_cfg: RwLock::new(saved.mic),
                mic_cfg_gen: AtomicU64::new(0),
                camera_cfg: RwLock::new(saved.camera),
                display_cfg: RwLock::new(saved.display),
                active_display_rect: Arc::new(RwLock::new(None)),
                display_stream: Mutex::new(None),
                display_keyframe_req: Arc::new(AtomicBool::new(false)),
                display_stats: Arc::new(display::DisplayStreamStats::default()),
                vdd_installed: AtomicBool::new(initial_vdd_installed),
                dock_macros: RwLock::new(saved.dock_macros),
                recent_events: Mutex::new(VecDeque::with_capacity(MAX_RECENT_EVENTS)),
                run_in_background: AtomicBool::new(saved.run_in_background),
                auto_connect_usb_tether: AtomicBool::new(saved.auto_connect_usb_tether),
                usb_tether_bind_ip: RwLock::new(None),
                settings_save_lock: Mutex::new(()),
                camera_standby: AtomicBool::new(false),
                preview: Arc::new(Mutex::new(None)),
                last_preview_poll_ms: Arc::new(AtomicU64::new(0)),
                vcam_registered: AtomicBool::new(initial_vcam_registered),
                session_gen: AtomicU64::new(0),
                session: tokio::sync::Mutex::new(None),
                active_session: Mutex::new(None),
                #[cfg(windows)]
                capture_shared,
                #[cfg(windows)]
                vcam_host: Mutex::new(None),
                speaker_seq: AtomicU32::new(1),
                ping_seq: AtomicU32::new(2),
                display_seq: Arc::new(AtomicU32::new(1)),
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
                remote_settings_revision: AtomicU64::new(0),
                dock_state_notify: Arc::new(tokio::sync::Notify::new()),
            }),
        };
        engine.ensure_vcam_host();
        engine.inner.telemetry.write().vcam_registered = engine.vcam_status();
        engine
    }

    pub fn get_settings(&self) -> AppSettings {
        AppSettings {
            speaker: self.inner.speaker_cfg.read().clone(),
            mic: self.inner.mic_cfg.read().clone(),
            camera: self.inner.camera_cfg.read().clone(),
            display: self.inner.display_cfg.read().clone(),
            run_in_background: self.inner.run_in_background.load(Ordering::Acquire),
            auto_connect_usb_tether: self.inner.auto_connect_usb_tether.load(Ordering::Acquire),
            dock_macros: self.inner.dock_macros.read().clone(),
        }
    }

    pub fn get_vdd_status(&self) -> VddStatus {
        let status = display::get_vdd_status();
        self.inner
            .vdd_installed
            .store(status.installed, Ordering::Relaxed);
        self.inner.telemetry.write().vdd_installed = status.installed;
        status
    }

    pub fn list_display_monitors(&self) -> Vec<DisplayMonitorInfo> {
        display::list_display_monitors()
    }

    pub fn install_vdd_driver(&self) -> Result<VddStatus> {
        let status = display::launch_install_vdd_uac()?;
        self.inner
            .vdd_installed
            .store(status.installed, Ordering::Relaxed);
        self.inner.telemetry.write().vdd_installed = status.installed;
        Ok(status)
    }

    pub fn uninstall_vdd_driver(&self) -> Result<VddStatus> {
        let status = display::launch_uninstall_vdd_uac()?;
        self.inner
            .vdd_installed
            .store(status.installed, Ordering::Relaxed);
        self.inner.telemetry.write().vdd_installed = status.installed;
        Ok(status)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn set_display_config(
        &self,
        enabled: bool,
        use_virtual_display: bool,
        monitor_device_name: Option<String>,
        resolution: DisplayResolutionPreset,
        fps: u32,
        bitrate: DisplayBitratePreset,
        codec: VideoCodec,
    ) -> Result<()> {
        let clean_fps = if fps <= 45 { 30 } else { 60 };
        let clean_mon = monitor_device_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        let had_stream = self.inner.display_stream.lock().is_some();
        // Always stop any previous display stream cleanly first (unplugs old virtual display).
        self.stop_display_stream_async().await;
        if had_stream && enabled && use_virtual_display {
            // Brief settle pause so Windows DWM finishes tearing down the prior virtual output
            // before Parsec VDD hot-plugs a new output at the updated resolution.
            tokio::time::sleep(Duration::from_millis(180)).await;
        }

        {
            let mut cfg = self.inner.display_cfg.write();
            cfg.enabled = enabled;
            cfg.use_virtual_display = use_virtual_display;
            cfg.monitor_device_name = clean_mon.clone();
            cfg.resolution = resolution;
            cfg.fps = clean_fps;
            cfg.bitrate = bitrate;
            cfg.codec = codec;
        }
        self.persist_settings();

        let (width, height) = resolution.dimensions();
        let bitrate_bps = bitrate.bitrate_bps();

        let transport_opt = self
            .inner
            .active_session
            .lock()
            .as_ref()
            .map(|s| Arc::clone(&s.transport));

        if let Some(tr) = transport_opt {
            if enabled {
                if let Err(err) = self
                    .start_display_stream_for_transport(
                        Arc::clone(&tr),
                        display::DisplayStreamConfig {
                            use_virtual_display,
                            monitor_device_name: clean_mon,
                            width,
                            height,
                            fps: clean_fps,
                            bitrate_bps,
                            codec,
                        },
                    )
                    .await
                {
                    self.inner.display_cfg.write().enabled = false;
                    self.persist_settings();
                    let _ = tr.send_control(ControlMessage::ConfigureDisplay {
                        enabled: false,
                        width,
                        height,
                        fps: clean_fps,
                        codec,
                        bitrate_bps,
                    });
                    return Err(err);
                }
                let _ = tr.send_control(ControlMessage::ConfigureDisplay {
                    enabled: true,
                    width,
                    height,
                    fps: clean_fps,
                    codec,
                    bitrate_bps,
                });
                // Trigger an IDR refresh once Android receives ConfigureDisplay & reconfigures MediaCodec.
                self.inner
                    .display_keyframe_req
                    .store(true, Ordering::Release);
            } else {
                let _ = tr.send_control(ControlMessage::ConfigureDisplay {
                    enabled: false,
                    width,
                    height,
                    fps: clean_fps,
                    codec,
                    bitrate_bps,
                });
            }
        }

        let mut tel = self.inner.telemetry.write();
        if !enabled || !tel.connected {
            tel.display_active = false;
            tel.display_fps = 0.0;
            tel.display_width = 0;
            tel.display_height = 0;
            tel.display_encoder = None;
        }
        Ok(())
    }

    async fn stop_display_stream_async(&self) {
        let old = self.inner.display_stream.lock().take();
        if let Some(handle) = old {
            let _ = tokio::task::spawn_blocking(move || handle.stop()).await;
        }
        *self.inner.active_display_rect.write() = None;
        self.inner.display_stats.reset();
        self.inner
            .display_keyframe_req
            .store(false, Ordering::Release);
    }

    async fn start_display_stream_for_transport(
        &self,
        transport: Arc<ActiveTransport>,
        cfg: display::DisplayStreamConfig,
    ) -> Result<()> {
        let active_rect = Arc::clone(&self.inner.active_display_rect);
        let kf_req = Arc::clone(&self.inner.display_keyframe_req);
        let disp_seq = Arc::clone(&self.inner.display_seq);
        let stats = Arc::clone(&self.inner.display_stats);
        let handle = tokio::task::spawn_blocking(move || {
            display::DisplayStreamHandle::start(
                cfg,
                transport,
                active_rect,
                kf_req,
                disp_seq,
                stats,
            )
        })
        .await
        .context("display stream startup task panicked")??;

        let replaced = self.inner.display_stream.lock().replace(handle);
        if let Some(old) = replaced {
            let _ = tokio::task::spawn_blocking(move || old.stop()).await;
        }
        Ok(())
    }

    pub fn get_dock_macros(&self) -> Vec<CustomDockMacro> {
        self.inner.dock_macros.read().clone()
    }

    pub fn set_dock_macros(&self, macros: Vec<CustomDockMacro>) -> Result<Vec<CustomDockMacro>> {
        let sanitized = settings::sanitize_dock_macros(macros);
        let wire_buttons: Vec<DockMacroButton> =
            sanitized.iter().map(CustomDockMacro::to_wire_button).collect();
        *self.inner.dock_macros.write() = sanitized.clone();
        self.persist_settings();
        if let Some(active) = self.inner.active_session.lock().as_ref() {
            let _ = active
                .transport
                .send_control(ControlMessage::SyncDockMacros {
                    macros: wire_buttons,
                });
        }
        Ok(sanitized)
    }

    pub fn reset_dock_macros(&self) -> Result<Vec<CustomDockMacro>> {
        self.set_dock_macros(settings::default_dock_macros())
    }

    /// Generate a privacy-sanitized Markdown diagnostics bundle suitable for bug reports.
    pub fn diagnostics_report(&self) -> String {
        let tel = self.telemetry();
        let settings = self.get_settings();
        let tether = self.usb_tether_status();
        let playback_devices = self.list_playback_devices().unwrap_or_default();
        let vbcable_sinks = self.list_vbcable_sinks().unwrap_or_default();
        let default_playback = playback_devices
            .iter()
            .find(|d| d.is_default)
            .map(|d| sanitize_diagnostic_text(&d.name))
            .unwrap_or_else(|| "None detected".to_string());
        #[cfg(windows)]
        let vcam_consumer_active = video::shm::has_active_vcam_consumers();
        #[cfg(not(windows))]
        let vcam_consumer_active = false;
        let events: Vec<String> = self.inner.recent_events.lock().iter().cloned().collect();

        let mut out = String::with_capacity(2048);
        let _ = writeln!(out, "# NectAda Diagnostics Report");
        let _ = writeln!(out);
        let _ = writeln!(out, "## System & App");
        let _ = writeln!(out, "- **NectAda PC Version:** `{}`", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(out, "- **OS:** {}", read_windows_os_version());
        let _ = writeln!(out, "- **CPU Arch:** `{}`", std::env::consts::ARCH);
        let _ = writeln!(out);

        let _ = writeln!(out, "## Link Telemetry");
        let _ = writeln!(out, "- **Connected:** `{}` (Encrypted: `{}`)", tel.connected, tel.encrypted);
        let _ = writeln!(
            out,
            "- **Link Kind:** `{}`",
            tel.link_kind
                .map(|k| format!("{k:?}"))
                .unwrap_or_else(|| "None".to_string())
        );
        let _ = writeln!(
            out,
            "- **Device:** `{}` (Android API: `{}`)",
            tel.device_name.as_deref().unwrap_or("None"),
            tel.android_api
                .map(|v| v.to_string())
                .unwrap_or_else(|| "N/A".to_string())
        );
        let _ = writeln!(
            out,
            "- **Peer App Version:** `{}` (Version Mismatch: `{}`)",
            tel.peer_app_version.as_deref().unwrap_or("Unknown"),
            tel.version_mismatch
        );
        let _ = writeln!(
            out,
            "- **RTT / Jitter:** `{:.2} ms` / `{:.2} ms`",
            tel.rtt_ms, tel.jitter_ms
        );
        let _ = writeln!(
            out,
            "- **Throughput (TX / RX):** `{:.1} kbps` / `{:.1} kbps`",
            tel.tx_kbps, tel.rx_kbps
        );
        let _ = writeln!(
            out,
            "- **Video FPS:** `{:.1}` | **Dropped Packets:** `{}`",
            tel.video_fps, tel.dropped_packets
        );
        let _ = writeln!(out);

        let _ = writeln!(out, "## USB Tethering");
        let _ = writeln!(
            out,
            "- **Tether Guard Installed:** `{}` | **Paused:** `{}`",
            tether.guard_installed, tether.guard_paused
        );
        let _ = writeln!(out, "- **Detected USB Adapters:** `{}`", tether.adapters.len());
        for (i, ad) in tether.adapters.iter().enumerate() {
            let _ = writeln!(
                out,
                "  {}. `{}` — IP: `{}/{}` | Default Gateway: `{}`",
                i + 1,
                sanitize_diagnostic_text(&ad.description),
                anonymize_ipv4(&ad.pc_ip),
                ad.prefix_len,
                ad.has_default_gateway
            );
        }
        let _ = writeln!(out);

        let _ = writeln!(out, "## Audio Endpoints");
        let _ = writeln!(out, "- **Default Playback Device:** `{default_playback}`");
        let _ = writeln!(
            out,
            "- **Speaker Enabled:** `{}` | **Mic Enabled:** `{}`",
            settings.speaker.enabled, settings.mic.enabled
        );
        let _ = writeln!(out, "- **VB-Cable Sinks Detected:** `{}`", vbcable_sinks.len());
        for sink in &vbcable_sinks {
            let _ = writeln!(out, "  - `{}`", sanitize_diagnostic_text(&sink.name));
        }
        let _ = writeln!(out);

        let _ = writeln!(out, "## Virtual Camera");
        let _ = writeln!(out, "- **Virtual Camera Registered & Active:** `{}`", tel.vcam_registered);
        let _ = writeln!(out, "- **SHM Consumer Active:** `{vcam_consumer_active}`");
        let _ = writeln!(out);

        let _ = writeln!(out, "## Recent Events ({})", events.len());
        if events.is_empty() {
            let _ = writeln!(out, "_No recent events recorded._");
        } else {
            let _ = writeln!(out, "```text");
            for ev in events {
                let _ = writeln!(out, "{ev}");
            }
            let _ = writeln!(out, "```");
        }
        out
    }

    /// Monotonic revision incremented whenever settings are mutated remotely (e.g. via phone OLED Dock).
    pub fn remote_settings_revision(&self) -> u64 {
        self.inner.remote_settings_revision.load(Ordering::Acquire)
    }

    pub fn set_run_in_background(&self, enabled: bool) {
        self.inner
            .run_in_background
            .store(enabled, Ordering::Release);
        self.persist_settings();
    }

    pub fn set_auto_connect_usb_tether(&self, enabled: bool) {
        self.inner
            .auto_connect_usb_tether
            .store(enabled, Ordering::Release);
        self.persist_settings();
    }

    pub fn usb_tether_status(&self) -> UsbTetherStatus {
        let status = usb_tether::get_usb_tether_status();
        self.sync_tether_local_only_from_adapters(&status.adapters);
        status
    }

    pub fn install_tether_guard(&self) -> Result<UsbTetherStatus> {
        let status = usb_tether::launch_install_tether_guard_uac()?;
        self.sync_tether_local_only_from_adapters(&status.adapters);
        Ok(status)
    }

    pub fn uninstall_tether_guard(&self) -> Result<UsbTetherStatus> {
        let status = usb_tether::launch_uninstall_tether_guard_uac()?;
        self.sync_tether_local_only_from_adapters(&status.adapters);
        Ok(status)
    }

    pub fn set_tether_guard_paused(&self, paused: bool) -> Result<UsbTetherStatus> {
        let status = usb_tether::set_tether_guard_paused(paused)?;
        self.sync_tether_local_only_from_adapters(&status.adapters);
        Ok(status)
    }

    fn sync_tether_local_only_from_adapters(&self, adapters: &[UsbTetherAdapter]) {
        let bind_ip = self.inner.usb_tether_bind_ip.read().clone();
        let mut tel = self.inner.telemetry.write();
        if tel.link_kind == Some(LinkKind::UsbTether) {
            tel.usb_tether_local_only =
                resolve_local_only_for_adapters(adapters, bind_ip.as_deref());
        }
    }

    fn persist_settings(&self) {
        let _guard = self.inner.settings_save_lock.lock();
        let snapshot = self.get_settings();
        if let Err(err) = snapshot.save() {
            warn!("failed to persist NectAda settings: {err:#}");
        }
    }

    fn ensure_vcam_host(&self) {
        #[cfg(windows)]
        {
            if !self.inner.vcam_registered.load(Ordering::Relaxed) {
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
                        record_event(
                            &self.inner,
                            "WARN",
                            &format!("Virtual camera host start failed: {err:#}"),
                        );
                    }
                }
            }
        }
    }

    /// Re-check HKLM Virtual Camera DLL registration, ensure the host is running if registered,
    /// and update the cached status used by `telemetry()`.
    pub fn refresh_vcam_status(&self) -> bool {
        #[cfg(windows)]
        let registered = video::shm::is_vcam_registered();
        #[cfg(not(windows))]
        let registered = false;
        self.inner
            .vcam_registered
            .store(registered, Ordering::Relaxed);
        self.ensure_vcam_host();
        let status = self.vcam_status();
        self.inner.telemetry.write().vcam_registered = status;
        status
    }

    fn vcam_status(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.vcam_registered.load(Ordering::Relaxed)
                && self.inner.vcam_host.lock().is_some()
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
        self.refresh_vcam_status();
        discovery::discover_all().await
    }

    pub fn list_trusted_devices(&self) -> Vec<TrustedDeviceInfo> {
        self.inner.trust_store.lock().list_devices()
    }

    pub fn has_trusted_devices(&self) -> bool {
        self.inner.trust_store.lock().has_any_psk()
    }

    pub fn unpair_device(&self, device_id: &str) -> Result<()> {
        self.inner.trust_store.lock().remove_device(device_id)
    }

    pub fn clear_trusted_devices(&self) -> Result<()> {
        self.inner.trust_store.lock().clear_all()
    }

    pub async fn connect_usb_tether(
        &self,
        host: String,
        port: u16,
        local_bind_ip: Option<String>,
        pairing_pin: Option<String>,
    ) -> Result<()> {
        self.disconnect().await?;
        let port = if port == 0 { CONTROL_PORT } else { port };
        let adapters = usb_tether::detect_usb_tether_adapters();

        let parsed_local_bind = match local_bind_ip
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) => Some(
                s.parse::<std::net::Ipv4Addr>()
                    .with_context(|| format!("invalid USB Tether local_bind_ip '{s}'"))?,
            ),
            None => {
                // Auto-match active USB tether NIC when the user enters or selects the phone IP directly.
                let trimmed_host = host.trim();
                adapters
                    .iter()
                    .find(|a| {
                        a.phone_ip.as_deref() == Some(trimmed_host)
                            || match (
                                a.pc_ip.parse::<std::net::Ipv4Addr>(),
                                trimmed_host.parse::<std::net::Ipv4Addr>(),
                            ) {
                                (Ok(pc), Ok(target)) => {
                                    usb_tether::is_same_ipv4_subnet(pc, a.prefix_len, target)
                                }
                                _ => false,
                            }
                    })
                    .and_then(|a| a.pc_ip.parse::<std::net::Ipv4Addr>().ok())
            }
        };

        let session = match UsbTetherTransport::connect(
            &host,
            port,
            parsed_local_bind,
            &self.inner.trust_store,
            pairing_pin,
        )
        .await
        {
            Ok(s) => s,
            Err(err) => {
                record_event(
                    &self.inner,
                    "ERROR",
                    &format!("USB tether connect failed: {err:#}"),
                );
                return Err(err);
            }
        };

        let bind_ip_str = parsed_local_bind.map(|ip| ip.to_string());
        let local_only = resolve_local_only_for_adapters(&adapters, bind_ip_str.as_deref());
        *self.inner.usb_tether_bind_ip.write() = bind_ip_str;
        self.install_session(LinkKind::UsbTether, session).await?;
        self.inner.telemetry.write().usb_tether_local_only = local_only;
        Ok(())
    }

    pub async fn disconnect(&self) -> Result<()> {
        self.disconnect_inner(None).await
    }

    async fn disconnect_inner(&self, expected_gen: Option<u64>) -> Result<()> {
        let mut session_guard = self.inner.session.lock().await;
        if let Some(expected) = expected_gen {
            let cur_gen = self.inner.session_gen.load(Ordering::Acquire);
            if cur_gen != expected {
                return Ok(());
            }
            if let Some(rt) = session_guard.as_ref() {
                if rt.session_gen != expected {
                    return Ok(());
                }
            }
        }
        self.inner.session_gen.fetch_add(1, Ordering::AcqRel);
        *self.inner.active_session.lock() = None;
        self.inner.camera_standby.store(false, Ordering::Release);
        let old = session_guard.take();
        drop(session_guard);

        let had_session = old.is_some();
        self.stop_display_stream_async().await;
        if let Some(rt) = old {
            #[cfg(windows)]
            if let Some(cap) = rt.capture.lock().take() {
                cap.stop();
            }
            for task in rt.tasks {
                task.abort();
            }
        }
        if had_session && expected_gen.is_none() {
            record_event(&self.inner, "INFO", "Disconnected active session");
        }
        *self.inner.preview.lock() = None;
        *self.inner.usb_tether_bind_ip.write() = None;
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
            if let Ok(mut sink) = video::shm::SharedMemoryVideoSink::open() {
                sink.clear_frames();
            }
        }

        let mut tel = self.inner.telemetry.write();
        tel.connected = false;
        tel.encrypted = false;
        tel.link_kind = None;
        tel.device_id = None;
        tel.device_name = None;
        tel.android_api = None;
        tel.speaker_active = false;
        tel.mic_active = false;
        tel.camera_active = false;
        tel.rtt_ms = 0.0;
        tel.jitter_ms = 0.0;
        tel.tx_kbps = 0.0;
        tel.rx_kbps = 0.0;
        tel.video_fps = 0.0;
        tel.vcam_registered = self.vcam_status();
        tel.mic_test_state = "idle".to_string();
        tel.usb_tether_local_only = None;
        tel.peer_app_version = None;
        tel.version_mismatch = false;
        tel.display_active = false;
        tel.display_fps = 0.0;
        tel.display_width = 0;
        tel.display_height = 0;
        tel.display_encoder = None;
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
        self.inner.speaker_cfg_gen.fetch_add(1, Ordering::Release);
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
        self.persist_settings();
        self.inner.dock_state_notify.notify_one();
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
        self.inner.mic_cfg_gen.fetch_add(1, Ordering::Release);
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
        self.persist_settings();
        self.inner.dock_state_notify.notify_one();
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
            self.refresh_vcam_status();
        } else {
            #[cfg(windows)]
            self.inner
                .vcam_registered
                .store(video::shm::is_vcam_registered(), Ordering::Relaxed);
            *self.inner.preview.lock() = None;
            #[cfg(windows)]
            if let Ok(mut sink) = video::shm::SharedMemoryVideoSink::open() {
                sink.clear_frames();
            }
        }
        self.inner.camera_standby.store(false, Ordering::Release);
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
        self.persist_settings();
        self.inner.dock_state_notify.notify_one();
        Ok(())
    }

    pub async fn set_oled_blackout(&self, enabled: bool) -> Result<()> {
        if let Some(rt) = self.inner.session.lock().await.as_ref() {
            rt.transport
                .send_control(ControlMessage::SetOledBlackout { enabled })?;
        }
        self.inner.telemetry.write().oled_blackout = enabled;
        self.inner.dock_state_notify.notify_one();
        Ok(())
    }

    /// Execute a Dock Mode action sent from the paired Android phone.
    pub async fn handle_dock_action(&self, action: DockAction) {
        match action {
            DockAction::ToggleMic => {
                let cfg = self.inner.mic_cfg.read().clone();
                if let Err(err) = self
                    .set_mic_config(!cfg.enabled, cfg.sink_device_id, cfg.gain, cfg.echo_guard)
                    .await
                {
                    warn!("Dock ToggleMic failed: {err:#}");
                    return;
                }
                self.inner
                    .remote_settings_revision
                    .fetch_add(1, Ordering::AcqRel);
            }
            DockAction::ToggleSpeaker => {
                let cfg = self.inner.speaker_cfg.read().clone();
                if let Err(err) = self
                    .set_speaker_config(
                        !cfg.enabled,
                        cfg.device_id,
                        cfg.pcm_24bit,
                        cfg.latency_mode,
                        cfg.gain,
                        cfg.sync_windows_volume,
                    )
                    .await
                {
                    warn!("Dock ToggleSpeaker failed: {err:#}");
                    return;
                }
                self.inner
                    .remote_settings_revision
                    .fetch_add(1, Ordering::AcqRel);
            }
            DockAction::ToggleCamera => {
                let cfg = self.inner.camera_cfg.read().clone();
                if let Err(err) = self
                    .set_camera_config(
                        !cfg.enabled,
                        cfg.preset,
                        cfg.codec,
                        cfg.lens,
                        cfg.torch,
                        cfg.lock_ae_af,
                    )
                    .await
                {
                    warn!("Dock ToggleCamera failed: {err:#}");
                    return;
                }
                self.inner
                    .remote_settings_revision
                    .fetch_add(1, Ordering::AcqRel);
            }
            DockAction::ToggleTorch => {
                let cfg = self.inner.camera_cfg.read().clone();
                if let Err(err) = self
                    .set_camera_config(
                        cfg.enabled,
                        cfg.preset,
                        cfg.codec,
                        cfg.lens,
                        !cfg.torch,
                        cfg.lock_ae_af,
                    )
                    .await
                {
                    warn!("Dock ToggleTorch failed: {err:#}");
                    return;
                }
                self.inner
                    .remote_settings_revision
                    .fetch_add(1, Ordering::AcqRel);
            }
            DockAction::CycleLens => {
                let cfg = self.inner.camera_cfg.read().clone();
                let next_lens = match cfg.lens {
                    CameraLens::Front => CameraLens::BackMain,
                    CameraLens::BackMain => CameraLens::BackUltrawide,
                    CameraLens::BackUltrawide => CameraLens::Front,
                };
                if let Err(err) = self
                    .set_camera_config(
                        cfg.enabled,
                        cfg.preset,
                        cfg.codec,
                        next_lens,
                        cfg.torch,
                        cfg.lock_ae_af,
                    )
                    .await
                {
                    warn!("Dock CycleLens failed: {err:#}");
                    return;
                }
                self.inner
                    .remote_settings_revision
                    .fetch_add(1, Ordering::AcqRel);
            }
            other => {
                let is_media = matches!(
                    other,
                    DockAction::MediaPrev | DockAction::MediaPlayPause | DockAction::MediaNext
                );
                let _ = tokio::task::spawn_blocking(move || {
                    dock::execute_os_dock_action(other);
                })
                .await;
                if is_media {
                    let notify = Arc::clone(&self.inner.dock_state_notify);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(160)).await;
                        notify.notify_one();
                    });
                }
            }
        }
    }

    /// Execute a user-configured custom OLED Dock macro identified by `id`.
    pub async fn handle_custom_macro(&self, id: &str) {
        let action = {
            let macros = self.inner.dock_macros.read();
            macros.iter().find(|m| m.id == id).map(|m| m.action.clone())
        };
        let Some(action) = action else {
            warn!("Ignoring RunCustomMacro for unknown id '{id}'");
            return;
        };

        match action {
            CustomMacroAction::Hotkey { modifiers, key } => {
                let res = tokio::task::spawn_blocking(move || {
                    dock::execute_hotkey_combo(&modifiers, &key)
                })
                .await;
                if let Ok(Err(err)) = res {
                    warn!("Custom hotkey macro '{id}' rejected/failed: {err:#}");
                }
            }
            CustomMacroAction::Preset { preset } => {
                let norm = preset.trim().to_ascii_lowercase();
                let is_media = matches!(
                    norm.as_str(),
                    "media_play_pause" | "media_next" | "media_prev"
                );
                let _ = tokio::task::spawn_blocking(move || {
                    dock::execute_preset_macro(&norm);
                })
                .await;
                if is_media {
                    let notify = Arc::clone(&self.inner.dock_state_notify);
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(160)).await;
                        notify.notify_one();
                    });
                }
            }
            CustomMacroAction::NectadaToggle { target } => {
                match target.trim().to_ascii_lowercase().as_str() {
                    "speaker" | "toggle_speaker" => {
                        self.handle_dock_action(DockAction::ToggleSpeaker).await;
                    }
                    "mic" | "toggle_mic" => {
                        self.handle_dock_action(DockAction::ToggleMic).await;
                    }
                    "camera" | "toggle_camera" => {
                        self.handle_dock_action(DockAction::ToggleCamera).await;
                    }
                    "torch" | "toggle_torch" => {
                        self.handle_dock_action(DockAction::ToggleTorch).await;
                    }
                    "lens" | "cycle_lens" => {
                        self.handle_dock_action(DockAction::CycleLens).await;
                    }
                    "blackout" | "oled_blackout" | "toggle_blackout" => {
                        let cur = self.inner.telemetry.read().oled_blackout;
                        if let Err(err) = self.set_oled_blackout(!cur).await {
                            warn!("Custom toggle blackout failed: {err:#}");
                        }
                    }
                    other => {
                        warn!("Custom macro '{id}' has unknown NectadaToggle target '{other}'");
                    }
                }
            }
            CustomMacroAction::AppLaunch { path } => {
                let res =
                    tokio::task::spawn_blocking(move || dock::execute_app_launch(&path)).await;
                if let Ok(Err(err)) = res {
                    warn!("Custom app launch macro '{id}' failed: {err:#}");
                }
            }
        }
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
        let extra_dropped = if let Some(active) = self.inner.active_session.lock().as_ref() {
            let rtt = f32::from_bits(active.rtt_ms_bits.load(Ordering::Relaxed));
            let jitter = f32::from_bits(active.jitter_ms_bits.load(Ordering::Relaxed));
            if rtt > 0.0 || snap.rtt_ms == 0.0 {
                snap.rtt_ms = rtt;
                snap.jitter_ms = jitter;
            }
            active.dropped_video_frags.load(Ordering::Relaxed)
        } else {
            0
        };
        snap.dropped_packets = self
            .inner
            .dropped_packets
            .load(Ordering::Relaxed)
            .saturating_add(extra_dropped);
        snap.vcam_registered = self.vcam_status();
        snap.vdd_installed = self.inner.vdd_installed.load(Ordering::Relaxed);
        if snap.connected {
            snap.display_active = self.inner.display_stats.active.load(Ordering::Acquire);
            snap.display_fps = self.inner.display_stats.fps();
            snap.display_width = self.inner.display_stats.width.load(Ordering::Relaxed);
            snap.display_height = self.inner.display_stats.height.load(Ordering::Relaxed);
            snap.display_encoder = self.inner.display_stats.encoder_name.read().clone();
        } else {
            snap.display_active = false;
            snap.display_fps = 0.0;
            snap.display_width = 0;
            snap.display_height = 0;
            snap.display_encoder = None;
        }
        snap
    }

    pub fn audio_levels(&self) -> AudioLevelSnapshot {
        let (connected, speaker_active, mic_active) = {
            let tel = self.inner.telemetry.read();
            (tel.connected, tel.speaker_active, tel.mic_active)
        };
        #[cfg(windows)]
        let (speaker_peak_l, speaker_peak_r) = self.inner.capture_shared.peaks();
        #[cfg(not(windows))]
        let (speaker_peak_l, speaker_peak_r) = (0.0, 0.0);
        let mic_peak = f32::from_bits(self.inner.mic_peak_bits.load(Ordering::Relaxed));
        AudioLevelSnapshot {
            connected,
            speaker_active,
            mic_active,
            speaker_peak_l,
            speaker_peak_r,
            mic_peak,
        }
    }

    pub fn latest_preview_rgba(&self) -> Option<RawPreviewFrame> {
        if settings::is_fullscreen_game_active() {
            return None;
        }
        self.inner
            .last_preview_poll_ms
            .store(monotonic_ms(), Ordering::Relaxed);
        wake_camera_from_standby(&self.inner);
        self.inner.preview.lock().clone()
    }

    pub fn latest_preview_frame(&self) -> Option<PreviewFrame> {
        if settings::is_fullscreen_game_active() {
            return None;
        }
        self.inner
            .last_preview_poll_ms
            .store(monotonic_ms(), Ordering::Relaxed);
        wake_camera_from_standby(&self.inner);
        let raw = self.inner.preview.lock().clone()?;
        Some(PreviewFrame {
            width: raw.width,
            height: raw.height,
            frame_id: raw.frame_id,
            rgba_base64: video::base64_encode(&raw.rgba),
        })
    }

    async fn install_session(
        &self,
        link_kind: LinkKind,
        session: ConnectedSession,
    ) -> Result<()> {
        let my_gen = self.inner.session_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let transport = session.transport.clone();
        let last_rx_ms = session.last_rx_ms;
        let mut disconnect_rx = session.disconnect_rx;
        let spk_cfg = self.inner.speaker_cfg.read().clone();
        let mic_cfg = self.inner.mic_cfg.read().clone();
        let cam_cfg = self.inner.camera_cfg.read().clone();

        self.inner
            .speaker_running
            .store(spk_cfg.enabled, Ordering::Release);
        self.inner
            .mic_running
            .store(mic_cfg.enabled, Ordering::Release);
        self.inner
            .camera_running
            .store(cam_cfg.enabled, Ordering::Release);
        self.inner.camera_standby.store(false, Ordering::Release);
        *self.inner.active_session.lock() = Some(ActiveSessionRefs {
            transport: Arc::clone(&transport),
            rtt_ms_bits: Arc::clone(&session.rtt_ms_bits),
            jitter_ms_bits: Arc::clone(&session.jitter_ms_bits),
            dropped_video_frags: Arc::clone(&session.dropped_video_frags),
        });
        // Reset per-session media sequence counters (ping_seq starts at 2 so seq=0 on :49201
        // and seq=1 on :49202 stay unique to dual-pipe USB auth pings).
        self.inner.speaker_seq.store(1, Ordering::Release);
        self.inner.ping_seq.store(2, Ordering::Release);
        self.inner.display_seq.store(1, Ordering::Release);
        if cam_cfg.enabled {
            self.ensure_vcam_host();
        }

        let peer_app_version = session
            .peer_app_version
            .as_deref()
            .map(dock::normalize_version_str)
            .filter(|v| !v.is_empty());
        let local_version = env!("CARGO_PKG_VERSION");
        let version_mismatch =
            compute_version_mismatch(true, local_version, peer_app_version.as_deref());

        {
            let mut tel = self.inner.telemetry.write();
            tel.connected = true;
            tel.encrypted = true;
            tel.link_kind = Some(link_kind);
            tel.device_id = Some(session.device_id.clone());
            tel.device_name = Some(session.device_name.clone());
            tel.android_api = Some(session.android_api);
            tel.speaker_active = spk_cfg.enabled;
            tel.mic_active = mic_cfg.enabled;
            tel.camera_active = cam_cfg.enabled;
            tel.sample_rate = AUDIO_SAMPLE_RATE;
            tel.bit_depth = if spk_cfg.pcm_24bit { 24 } else { 16 };
            tel.app_version = local_version.to_string();
            tel.peer_app_version = peer_app_version.clone();
            tel.version_mismatch = version_mismatch;
        }
        record_event(
            &self.inner,
            "INFO",
            &format!(
                "Connected to '{}' (API {}, peer v{}) via {link_kind:?}",
                session.device_name,
                session.android_api,
                peer_app_version.as_deref().unwrap_or("unknown")
            ),
        );
        if version_mismatch {
            record_event(
                &self.inner,
                "WARN",
                &format!(
                    "App version mismatch: PC v{local_version} vs Android v{}",
                    peer_app_version.as_deref().unwrap_or("unknown")
                ),
            );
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
        let wire_macros: Vec<DockMacroButton> = self
            .inner
            .dock_macros
            .read()
            .iter()
            .map(CustomDockMacro::to_wire_button)
            .collect();
        let _ = transport.send_control(ControlMessage::SyncDockMacros {
            macros: wire_macros,
        });

        let disp_cfg = self.inner.display_cfg.read().clone();
        if disp_cfg.enabled {
            let (dw, dh) = disp_cfg.resolution.dimensions();
            let dbps = disp_cfg.bitrate.bitrate_bps();
            let eng_disp = self.clone();
            let tr_disp = Arc::clone(&transport);
            tokio::spawn(async move {
                match eng_disp
                    .start_display_stream_for_transport(
                        Arc::clone(&tr_disp),
                        display::DisplayStreamConfig {
                            use_virtual_display: disp_cfg.use_virtual_display,
                            monitor_device_name: disp_cfg.monitor_device_name,
                            width: dw,
                            height: dh,
                            fps: disp_cfg.fps,
                            bitrate_bps: dbps,
                            codec: disp_cfg.codec,
                        },
                    )
                    .await
                {
                    Ok(()) => {
                        let _ = tr_disp.send_control(ControlMessage::ConfigureDisplay {
                            enabled: true,
                            width: dw,
                            height: dh,
                            fps: disp_cfg.fps,
                            codec: disp_cfg.codec,
                            bitrate_bps: dbps,
                        });
                    }
                    Err(err) => {
                        warn!("Auto-start Extended Display on connect failed: {err:#}");
                        record_event(
                            &eng_disp.inner,
                            "WARN",
                            &format!("Extended Display auto-start failed: {err:#}"),
                        );
                    }
                }
            });
        }

        let mut tasks = session.tasks;

        // 0. Immediate disconnect watcher: whenever :49200 (control) or :49201 (media) TCP
        // exits on EOF/reset/write error, immediately tear down the session so PC never stays
        // stuck in a zombie CONNECTED state.
        let eng_disc = self.clone();
        tasks.push(tokio::spawn(async move {
            loop {
                if let Some(reason) = disconnect_rx.borrow().clone() {
                    warn!("Session transport dropped ({reason}); auto-disconnecting");
                    record_event(
                        &eng_disc.inner,
                        "WARN",
                        &format!("Auto-disconnect: transport dropped ({reason})"),
                    );
                    let eng = eng_disc.clone();
                    tokio::spawn(async move {
                        let _ = eng.disconnect_inner(Some(my_gen)).await;
                    });
                    break;
                }
                if disconnect_rx.changed().await.is_err() {
                    break;
                }
            }
        }));

        // 1. Control receive task (PhoneTelemetry updates + OLED Dock actions + KB+PAD InputText)
        let inner_ctrl = Arc::clone(&self.inner);
        let engine_ctrl = self.clone();
        let mut ctrl_rx = session.control_rx;
        let (input_text_tx, mut input_text_rx) = mpsc::channel::<String>(64);
        tasks.push(tokio::spawn(async move {
            while let Some(msg) = ctrl_rx.recv().await {
                match msg {
                    ControlMessage::PhoneTelemetry {
                        buffer_fill_ms,
                        underruns,
                        battery_pct,
                        temp_c,
                        oled_blackout,
                        ..
                    } => {
                        let prev_dock = {
                            let mut tel = inner_ctrl.telemetry.write();
                            let prev = tel.oled_blackout;
                            tel.phone_buffer_ms = buffer_fill_ms;
                            tel.phone_underruns = underruns;
                            tel.phone_battery_pct = battery_pct;
                            tel.phone_temp_c = temp_c;
                            tel.oled_blackout = oled_blackout;
                            prev
                        };
                        if prev_dock != oled_blackout {
                            inner_ctrl.dock_state_notify.notify_one();
                        }
                    }
                    ControlMessage::DockAction { action } => {
                        let eng = engine_ctrl.clone();
                        tokio::spawn(async move {
                            eng.handle_dock_action(action).await;
                        });
                    }
                    ControlMessage::RunStratagem {
                        sequence,
                        use_arrows,
                    } => {
                        let _ = tokio::task::spawn_blocking(move || {
                            dock::execute_stratagem_sequence(&sequence, use_arrows);
                        });
                    }
                    ControlMessage::RunCustomMacro { id } => {
                        let eng = engine_ctrl.clone();
                        tokio::spawn(async move {
                            eng.handle_custom_macro(&id).await;
                        });
                    }
                    ControlMessage::InputText { text } => {
                        let _ = input_text_tx.try_send(text);
                    }
                    ControlMessage::RequestDisplayKeyframe => {
                        inner_ctrl
                            .display_keyframe_req
                            .store(true, Ordering::Release);
                    }
                    ControlMessage::SetDisplayActive { enabled } => {
                        let eng = engine_ctrl.clone();
                        tokio::spawn(async move {
                            let cfg = eng.inner.display_cfg.read().clone();
                            if let Err(err) = eng
                                .set_display_config(
                                    enabled,
                                    cfg.use_virtual_display,
                                    cfg.monitor_device_name,
                                    cfg.resolution,
                                    cfg.fps,
                                    cfg.bitrate,
                                    cfg.codec,
                                )
                                .await
                            {
                                warn!("Remote SetDisplayActive({enabled}) failed: {err:#}");
                            } else {
                                eng.inner
                                    .remote_settings_revision
                                    .fetch_add(1, Ordering::AcqRel);
                            }
                        });
                    }
                    _ => {}
                }
            }
            // Control channel closed unexpectedly: guarantee session teardown.
            let eng = engine_ctrl.clone();
            tokio::spawn(async move {
                let _ = eng.disconnect_inner(Some(my_gen)).await;
            });
        }));

        // 1a. Dedicated Keyboard + Touchpad (`KB+PAD`) + Extended Display Touch remote input task.
        // Owns `RemoteInputState` so dropping or aborting this task on disconnect automatically
        // invokes `Drop::release_all()` and clears any synthetically held keys/mouse buttons.
        let mut hid_rx = session.hid_rx;
        let input_monitor_rect = Arc::clone(&self.inner.active_display_rect);
        tasks.push(tokio::spawn(async move {
            let mut state = input::RemoteInputState::with_monitor_rect(input_monitor_rect);
            loop {
                tokio::select! {
                    maybe_hid = hid_rx.recv() => {
                        match maybe_hid {
                            Some(ev) => state.handle_event(ev),
                            None => break,
                        }
                    }
                    maybe_text = input_text_rx.recv() => {
                        match maybe_text {
                            Some(text) => state.handle_text(&text),
                            None => break,
                        }
                    }
                }
            }
        }));

        // 1b. OLED Dock state sync task (NectAda toggles + SMTC Now Playing + live clipboard).
        // Streams clipboard & SMTC metadata ONLY while Dock Mode is active on the phone, and diffs
        // against the previous message so steady-state idle bandwidth is 0 bytes.
        let inner_dock = Arc::clone(&self.inner);
        let tr_dock = Arc::clone(&transport);
        tasks.push(tokio::spawn(async move {
            let mut last_sent: Option<ControlMessage> = None;
            let mut clipboard_watcher = Some(dock::ClipboardWatcher::default());
            let mut media_watcher = Some(dock::MediaWatcher::default());
            let mut last_media = dock::MediaSnapshot::default();
            let mut last_media_poll = Instant::now() - Duration::from_secs(10);
            let mut was_dock_active = false;

            // Send initial toggle state immediately on connect.
            inner_dock.dock_state_notify.notify_one();

            loop {
                let dock_active = inner_dock.telemetry.read().oled_blackout;
                let wait_dur = if dock_active {
                    Duration::from_millis(350)
                } else {
                    Duration::from_secs(5)
                };

                let notified = tokio::time::timeout(
                    wait_dur,
                    inner_dock.dock_state_notify.notified(),
                )
                .await
                .is_ok();

                let dock_active_now = inner_dock.telemetry.read().oled_blackout;
                if dock_active_now && !was_dock_active {
                    if let Some(cw) = clipboard_watcher.as_mut() {
                        cw.reset();
                    }
                    if let Some(mw) = media_watcher.as_mut() {
                        mw.reset();
                    }
                    last_media_poll = Instant::now() - Duration::from_secs(10);
                } else if !dock_active_now && was_dock_active {
                    if let Some(cw) = clipboard_watcher.as_mut() {
                        cw.reset();
                    }
                    if let Some(mw) = media_watcher.as_mut() {
                        mw.reset();
                    }
                    last_media = dock::MediaSnapshot::default();
                }
                was_dock_active = dock_active_now;

                let (clip_kind, clip_preview, clip_image_b64) = if dock_active_now {
                    let clip = if clipboard_watcher
                        .as_ref()
                        .is_none_or(dock::ClipboardWatcher::needs_refresh)
                    {
                        let mut cw = clipboard_watcher.take().unwrap_or_default();
                        match tokio::task::spawn_blocking(move || {
                            let snap = cw.poll();
                            (cw, snap)
                        })
                        .await
                        {
                            Ok((cw_back, snap)) => {
                                clipboard_watcher = Some(cw_back);
                                snap
                            }
                            Err(_) => dock::ClipboardSnapshot::default(),
                        }
                    } else {
                        clipboard_watcher
                            .as_ref()
                            .map(dock::ClipboardWatcher::cached)
                            .unwrap_or_default()
                    };
                    (clip.kind, clip.preview, clip.image_b64)
                } else {
                    (ClipboardKind::Empty, None, None)
                };

                if dock_active_now
                    && (notified || last_media_poll.elapsed() >= Duration::from_millis(700))
                {
                    let mut mw = media_watcher.take().unwrap_or_default();
                    if let Ok((mw_back, snap)) = tokio::task::spawn_blocking(move || {
                        let snap = mw.poll();
                        (mw, snap)
                    })
                    .await
                    {
                        media_watcher = Some(mw_back);
                        last_media = snap;
                    }
                    last_media_poll = Instant::now();
                }

                let spk = inner_dock.speaker_cfg.read().clone();
                let mic = inner_dock.mic_cfg.read().clone();
                let cam = inner_dock.camera_cfg.read().clone();

                let msg = ControlMessage::DockState {
                    speaker_enabled: spk.enabled,
                    mic_enabled: mic.enabled,
                    camera_enabled: cam.enabled,
                    torch_enabled: cam.torch,
                    lens: cam.lens,
                    media_source: if dock_active_now {
                        last_media.source.clone()
                    } else {
                        None
                    },
                    media_title: if dock_active_now {
                        last_media.title.clone()
                    } else {
                        None
                    },
                    media_artist: if dock_active_now {
                        last_media.artist.clone()
                    } else {
                        None
                    },
                    media_playing: dock_active_now && last_media.playing,
                    media_thumbnail_b64: if dock_active_now {
                        last_media.thumbnail_b64.clone()
                    } else {
                        None
                    },
                    clipboard_kind: clip_kind,
                    clipboard_preview: clip_preview,
                    clipboard_image_b64: clip_image_b64,
                };

                if last_sent.as_ref() != Some(&msg) {
                    if tr_dock.send_control(msg.clone()).is_err() {
                        break;
                    }
                    last_sent = Some(msg);
                }
            }
        }));

        // 2. Heartbeat + media Ping + inbound liveness watchdog (6s) + bitrate/FPS telemetry aggregator (1 Hz)
        let inner_hb = Arc::clone(&self.inner);
        let engine_hb = self.clone();
        let tr_hb = Arc::clone(&transport);
        let tx_bytes = session.tx_bytes;
        let rx_bytes = session.rx_bytes;
        let hb_rtt_bits = session.rtt_ms_bits;
        let hb_jitter_bits = session.jitter_ms_bits;
        let hb_last_rx_ms = Arc::clone(&last_rx_ms);
        tasks.push(tokio::spawn(async move {
            const LIVENESS_TIMEOUT_MS: u64 = 6_000;
            const SLEEP_WAKE_WALL_JUMP_SECS: u64 = 6;
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            let mut last_tx = 0u64;
            let mut last_rx = 0u64;
            let mut idle_cam_secs = 0u32;
            let mut missing_adapter_ticks = 0u8;
            let mut last_wall = std::time::SystemTime::now();
            loop {
                interval.tick().await;
                let now_wall = std::time::SystemTime::now();
                let wall_jump = now_wall.duration_since(last_wall).unwrap_or_default();
                last_wall = now_wall;
                if wall_jump >= Duration::from_secs(SLEEP_WAKE_WALL_JUMP_SECS) {
                    warn!(
                        "Detected system sleep/wake wall-clock jump ({}s); resetting stale session for clean auto-reconnect",
                        wall_jump.as_secs()
                    );
                    record_event(
                        &inner_hb,
                        "INFO",
                        &format!(
                            "Windows wake from sleep detected ({}s jump); resetting session for auto-reconnect",
                            wall_jump.as_secs()
                        ),
                    );
                    let eng = engine_hb.clone();
                    tokio::spawn(async move {
                        let _ = eng.disconnect_inner(Some(my_gen)).await;
                    });
                    break;
                }
                if tr_hb.is_closed() {
                    warn!("Transport channel closed during heartbeat; auto-disconnecting");
                    record_event(
                        &inner_hb,
                        "WARN",
                        "Auto-disconnect: transport channel closed during heartbeat",
                    );
                    let eng = engine_hb.clone();
                    tokio::spawn(async move {
                        let _ = eng.disconnect_inner(Some(my_gen)).await;
                    });
                    break;
                }

                let silence_ms =
                    monotonic_ms().saturating_sub(hb_last_rx_ms.load(Ordering::Relaxed));
                if silence_ms >= LIVENESS_TIMEOUT_MS {
                    warn!(
                        "No inbound telemetry/Pong from phone for {}ms (>= {}ms); disconnecting stale session",
                        silence_ms, LIVENESS_TIMEOUT_MS
                    );
                    record_event(
                        &inner_hb,
                        "WARN",
                        &format!("Watchdog timeout: no inbound data for {silence_ms}ms"),
                    );
                    let eng = engine_hb.clone();
                    tokio::spawn(async move {
                        let _ = eng.disconnect_inner(Some(my_gen)).await;
                    });
                    break;
                }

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
                let live_tether_local_only = if inner_hb.telemetry.read().link_kind
                    == Some(LinkKind::UsbTether)
                {
                    let adapters = usb_tether::detect_usb_tether_adapters();
                    let bind_ip = inner_hb.usb_tether_bind_ip.read().clone();
                    let adapter_present = match bind_ip.as_deref() {
                        Some(ip) => adapters.iter().any(|a| a.pc_ip == ip),
                        None => !adapters.is_empty(),
                    };
                    if !adapter_present {
                        missing_adapter_ticks = missing_adapter_ticks.saturating_add(1);
                        if missing_adapter_ticks >= 2 {
                            warn!("Bound USB Tether adapter disappeared; auto-disconnecting stale session");
                            record_event(
                                &inner_hb,
                                "WARN",
                                "Auto-disconnect: bound USB Tether adapter disappeared",
                            );
                            let eng = engine_hb.clone();
                            tokio::spawn(async move {
                                let _ = eng.disconnect_inner(Some(my_gen)).await;
                            });
                            break;
                        }
                    } else {
                        missing_adapter_ticks = 0;
                    }
                    resolve_local_only_for_adapters(&adapters, bind_ip.as_deref())
                } else {
                    None
                };
                let connected = {
                    let mut tel = inner_hb.telemetry.write();
                    tel.tx_kbps = (d_tx as f32 * 8.0) / 1000.0;
                    tel.rx_kbps = (d_rx as f32 * 8.0) / 1000.0;
                    tel.video_fps = frames as f32;
                    let rtt = f32::from_bits(hb_rtt_bits.load(Ordering::Relaxed));
                    let jitter = f32::from_bits(hb_jitter_bits.load(Ordering::Relaxed));
                    if rtt > 0.0 {
                        tel.rtt_ms = rtt;
                        tel.jitter_ms = jitter;
                    }
                    if tel.link_kind == Some(LinkKind::UsbTether) {
                        tel.usb_tether_local_only = live_tether_local_only;
                    }
                    tel.connected
                };

                // Consumer-aware camera standby: pause phone camera encoder when neither
                // Windows FrameServer (vcam) nor desktop preview viewfinder has polled for >= 3s.
                let cam_cfg = inner_hb.camera_cfg.read().clone();
                if connected && cam_cfg.enabled {
                    let last_poll = inner_hb.last_preview_poll_ms.load(Ordering::Relaxed);
                    let preview_active =
                        last_poll != 0 && monotonic_ms().saturating_sub(last_poll) <= 2_500;
                    #[cfg(windows)]
                    let vcam_active = video::shm::has_active_vcam_consumers();
                    #[cfg(not(windows))]
                    let vcam_active = false;
                    let needed = vcam_active || preview_active;
                    if needed {
                        idle_cam_secs = 0;
                        if inner_hb.camera_standby.load(Ordering::Acquire) {
                            wake_camera_from_standby(&inner_hb);
                        }
                    } else {
                        idle_cam_secs = idle_cam_secs.saturating_add(1);
                        if idle_cam_secs >= 3
                            && inner_hb
                                .camera_standby
                                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                                .is_ok()
                        {
                            info!(
                                "No virtual camera or preview consumers for {}s; entering zero-heat camera standby",
                                idle_cam_secs
                            );
                            let _ = tr_hb.send_control(ControlMessage::ConfigureCamera {
                                enabled: false,
                                width: 1920,
                                height: 1080,
                                fps: 30,
                                preset: cam_cfg.preset,
                                codec: cam_cfg.codec,
                                lens: cam_cfg.lens,
                                torch: false,
                                lock_ae_af: cam_cfg.lock_ae_af,
                            });
                            *inner_hb.preview.lock() = None;
                            #[cfg(windows)]
                            if let Ok(mut sink) = video::shm::SharedMemoryVideoSink::open() {
                                sink.clear_frames();
                            }
                        }
                    }
                } else {
                    idle_cam_secs = 0;
                }
            }
        }));

        // 3. Dedicated Mic Render task (MMCSS Pro Audio, VB-Cable / WASAPI render sink + EchoGuard)
        // Receives directly from transport RX without an intermediate demux hop.
        let mut mic_rx = session.mic_rx;
        let mut vid_rx = session.video_rx;
        let inner_mic = Arc::clone(&self.inner);
        tasks.push(tokio::task::spawn_blocking(move || {
            #[cfg(windows)]
            let _mmcss = audio::MmcssGuard::enter_pro_audio();

            let mut active_sink_key: Option<(Option<String>, Option<String>)> = None;
            let mut sink: Box<dyn AudioOutputSink> = Box::new(NullAudioSink::default());
            let mut sink_write_errors = 0u32;
            let mut gate = EchoGuardAndGate::default();
            let mut decoded = Vec::with_capacity(512);
            let mut cached_mic_gen = u64::MAX;
            let mut cached_spk_gen = u64::MAX;
            let mut cfg = MicConfig::default();
            let mut spk_loopback_id: Option<String> = None;

            while let Some((is_24, is_stereo, payload)) = mic_rx.blocking_recv() {
                let testing_rec = inner_mic.mic_test_recording.load(Ordering::Acquire);
                let cur_mic_gen = inner_mic.mic_cfg_gen.load(Ordering::Acquire);
                let mut config_changed = false;
                if cur_mic_gen != cached_mic_gen {
                    cfg = inner_mic.mic_cfg.read().clone();
                    cached_mic_gen = cur_mic_gen;
                    config_changed = true;
                }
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

                let cur_spk_gen = inner_mic.speaker_cfg_gen.load(Ordering::Acquire);
                if cur_spk_gen != cached_spk_gen {
                    spk_loopback_id = {
                        let spk = inner_mic.speaker_cfg.read();
                        if spk.enabled {
                            spk.device_id.clone()
                        } else {
                            None
                        }
                    };
                    cached_spk_gen = cur_spk_gen;
                    config_changed = true;
                }
                if config_changed || active_sink_key.is_none() {
                    let desired_key = Some((cfg.sink_device_id.clone(), spk_loopback_id.clone()));
                    if desired_key != active_sink_key {
                        active_sink_key = desired_key;
                        sink = open_mic_sink(
                            cfg.sink_device_id.as_deref(),
                            spk_loopback_id.as_deref(),
                        );
                    }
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
                if sink.write_samples(&decoded, ch).is_err() {
                    sink_write_errors = sink_write_errors.saturating_add(1);
                    if sink_write_errors >= 3 {
                        warn!("Mic WASAPI render sink write failed 3x; reopening sink cleanly");
                        active_sink_key = None;
                        sink_write_errors = 0;
                    }
                } else {
                    sink_write_errors = 0;
                }
            }
        }));

        // 4. Dedicated Video Decode + SHM task (Media Foundation DXVA -> C:\ProgramData\NectAda\video_frame.shm)
        // Runs at THREAD_PRIORITY_BELOW_NORMAL so video decode never preempts game render or MMCSS audio.
        let inner_vid = Arc::clone(&self.inner);
        let tr_vid = Arc::clone(&transport);
        tasks.push(tokio::task::spawn_blocking(move || {
            #[cfg(windows)]
            {
                let _prio_guard = BelowNormalPriorityGuard::enter();
                let sink = match video::shm::SharedMemoryVideoSink::open() {
                    Ok(s) => s,
                    Err(err) => {
                        warn!("failed to open SHM video sink: {err:#}");
                        return;
                    }
                };
                let mut pipeline = video::mf_decoder::VideoPipeline::new(
                    sink,
                    Arc::clone(&inner_vid.preview),
                    Arc::clone(&inner_vid.last_preview_poll_ms),
                );
                while let Some((hdr, frag, payload)) = vid_rx.blocking_recv() {
                    if !inner_vid.camera_running.load(Ordering::Relaxed)
                        || inner_vid.camera_standby.load(Ordering::Relaxed)
                    {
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

        // 5. WASAPI Loopback capture -> Speaker PCM packets (cached config via speaker_cfg_gen: 0 allocs/sec)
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
                let mut cached_gen = u64::MAX;
                let mut cfg = SpeakerConfig::default();
                while let Some(frame) = pcm_rx.recv().await {
                    if inner_spk.mic_test_active.load(Ordering::Relaxed) {
                        continue;
                    }
                    let cur_gen = inner_spk.speaker_cfg_gen.load(Ordering::Acquire);
                    if cur_gen != cached_gen {
                        cfg = inner_spk.speaker_cfg.read().clone();
                        cached_gen = cur_gen;
                    }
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

        info!("NectAda encrypted session connected ({link_kind:?}, gen={my_gen})");
        let mut session_guard = self.inner.session.lock().await;
        if self.inner.session_gen.load(Ordering::Acquire) != my_gen {
            #[cfg(windows)]
            if let Some(cap) = capture_opt {
                cap.stop();
            }
            for task in tasks {
                task.abort();
            }
            anyhow::bail!("session disconnected during startup");
        }
        *session_guard = Some(SessionRuntime {
            session_gen: my_gen,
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

const MAX_RECENT_EVENTS: usize = 30;

/// Compare normalized local vs peer app versions (stripping leading `v`/`V` and whitespace).
pub fn compute_version_mismatch(
    connected: bool,
    local_version: &str,
    peer_version: Option<&str>,
) -> bool {
    if !connected {
        return false;
    }
    let local_norm = dock::normalize_version_str(local_version);
    peer_version
        .map(dock::normalize_version_str)
        .filter(|p| !p.is_empty())
        .is_some_and(|p| p != local_norm)
}

/// Anonymize an IPv4 address by masking the last 2 octets (`192.168.42.10` -> `192.168.x.x`).
pub fn anonymize_ipv4(ip: &str) -> String {
    match ip.trim().parse::<std::net::Ipv4Addr>() {
        Ok(addr) => {
            let o = addr.octets();
            format!("{}.{}.x.x", o[0], o[1])
        }
        Err(_) => "<redacted>".to_string(),
    }
}

/// Redact Windows user profile paths (`%USERPROFILE%` and `<drive>:\Users\<name>`) and flatten newlines.
pub fn sanitize_diagnostic_text(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect();

    if let Ok(profile) = std::env::var("USERPROFILE") {
        let trimmed = profile.trim();
        if !trimmed.is_empty() {
            s = replace_ascii_case_insensitive(&s, trimmed, r"C:\Users\<redacted>");
        }
    }

    redact_windows_users_segments(&s)
}

fn replace_ascii_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let hay_lower = haystack.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    if hay_lower.len() != haystack.len() {
        // Non-ASCII length change fallback: exact case replace only.
        return haystack.replace(needle, replacement);
    }
    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0;
    while let Some(rel) = hay_lower[cursor..].find(&needle_lower) {
        let start = cursor + rel;
        out.push_str(&haystack[cursor..start]);
        out.push_str(replacement);
        cursor = start + needle.len();
    }
    out.push_str(&haystack[cursor..]);
    out
}

fn redact_windows_users_segments(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    if lower.len() != input.len() {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while cursor < input.len() {
        let rest_lower = &lower[cursor..];
        let next_bs = rest_lower.find(r":\users\");
        let next_fs = rest_lower.find(":/users/");
        let found = match (next_bs, next_fs) {
            (Some(a), Some(b)) => Some((a.min(b), a <= b)),
            (Some(a), None) => Some((a, true)),
            (None, Some(b)) => Some((b, false)),
            (None, None) => None,
        };
        let Some((rel, _is_bs)) = found else {
            out.push_str(&input[cursor..]);
            break;
        };
        let marker_pos = cursor + rel;
        let name_start = marker_pos + 8; // len(":\\users\\") == 8
        out.push_str(&input[cursor..name_start]);

        let mut name_end = name_start;
        while name_end < bytes.len() {
            let b = bytes[name_end];
            if matches!(
                b,
                b'\\' | b'/' | b' ' | b'\t' | b'"' | b'\'' | b')' | b']' | b',' | b';'
            ) {
                break;
            }
            name_end += 1;
        }
        if name_end > name_start {
            out.push_str("<redacted>");
            cursor = name_end;
        } else {
            cursor = name_start;
        }
    }
    out
}

fn record_event(inner: &EngineInner, level: &str, msg: &str) {
    let uptime_s = monotonic_ms().saturating_sub(1_000) as f64 / 1000.0;
    let clean = sanitize_diagnostic_text(msg);
    let line = format!("[+{uptime_s:7.1}s] [{level}] {clean}");
    let mut ring = inner.recent_events.lock();
    while ring.len() >= MAX_RECENT_EVENTS {
        ring.pop_front();
    }
    ring.push_back(line);
}

fn read_windows_os_version() -> String {
    #[cfg(windows)]
    {
        use windows::core::{w, PCWSTR};
        use windows::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
            REG_DWORD, REG_SZ, REG_VALUE_TYPE,
        };

        unsafe fn query_reg_sz(hkey: HKEY, name: PCWSTR) -> Option<String> {
            let mut val_type = REG_VALUE_TYPE(0);
            let mut byte_len: u32 = 0;
            if RegQueryValueExW(hkey, name, None, Some(&mut val_type), None, Some(&mut byte_len))
                .is_err()
                || val_type != REG_SZ
                || byte_len < 2
            {
                return None;
            }
            let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
            if RegQueryValueExW(
                hkey,
                name,
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr().cast::<u8>()),
                Some(&mut byte_len),
            )
            .is_err()
            {
                return None;
            }
            let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..nul]).trim().to_string();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        }

        unsafe fn query_reg_dword(hkey: HKEY, name: PCWSTR) -> Option<u32> {
            let mut val_type = REG_VALUE_TYPE(0);
            let mut val: u32 = 0;
            let mut byte_len = std::mem::size_of::<u32>() as u32;
            if RegQueryValueExW(
                hkey,
                name,
                None,
                Some(&mut val_type),
                Some((&mut val as *mut u32).cast::<u8>()),
                Some(&mut byte_len),
            )
            .is_err()
                || val_type != REG_DWORD
            {
                return None;
            }
            Some(val)
        }

        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
                0,
                KEY_READ,
                &mut hkey,
            )
            .is_ok()
            {
                let display = query_reg_sz(hkey, w!("DisplayVersion"))
                    .or_else(|| query_reg_sz(hkey, w!("ReleaseId")));
                let build_str = query_reg_sz(hkey, w!("CurrentBuildNumber"));
                let ubr = query_reg_dword(hkey, w!("UBR"));
                let product = query_reg_sz(hkey, w!("ProductName"));
                let _ = RegCloseKey(hkey);

                let build_num = build_str.as_deref().and_then(|s| s.parse::<u32>().ok());
                let os_label = if build_num.is_some_and(|b| b >= 22000) {
                    "Windows 11".to_string()
                } else {
                    product.unwrap_or_else(|| "Windows".to_string())
                };
                let full_build = match (build_str, ubr) {
                    (Some(b), Some(u)) => format!("{b}.{u}"),
                    (Some(b), None) => b,
                    _ => "unknown".to_string(),
                };
                return match display {
                    Some(dv) => format!("{os_label} {dv} (Build {full_build})"),
                    None => format!("{os_label} (Build {full_build})"),
                };
            }
        }
        "Windows (version unavailable)".to_string()
    }
    #[cfg(not(windows))]
    {
        std::env::consts::OS.to_string()
    }
}

fn resolve_local_only_for_adapters(
    adapters: &[UsbTetherAdapter],
    bind_ip: Option<&str>,
) -> Option<bool> {
    if let Some(ip) = bind_ip {
        if let Some(ad) = adapters.iter().find(|a| a.pc_ip == ip) {
            return Some(!ad.has_default_gateway);
        }
    }
    adapters.first().map(|a| !a.has_default_gateway)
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
    fn telemetry_defaults_match_48khz_24bit() {
        let engine = NectAdaEngine::new();
        let tel = engine.telemetry();
        assert!(!tel.connected);
        assert_eq!(tel.sample_rate, 48_000);
        assert_eq!(tel.bit_depth, 24);
        assert!(engine.latest_preview_frame().is_none());
        assert!(engine.latest_preview_rgba().is_none());
    }

    #[test]
    fn audio_levels_and_lazy_preview_base64_work() {
        let engine = NectAdaEngine::new();
        let lvl = engine.audio_levels();
        assert!(!lvl.connected);
        assert!(!lvl.speaker_active);
        assert!(!lvl.mic_active);
        assert_eq!(lvl.speaker_peak_l, 0.0);
        assert_eq!(lvl.speaker_peak_r, 0.0);
        assert_eq!(lvl.mic_peak, 0.0);

        // Before any preview poll, last_preview_poll_ms is 0 ("never polled").
        assert_eq!(engine.inner.last_preview_poll_ms.load(Ordering::Relaxed), 0);

        *engine.inner.preview.lock() = Some(RawPreviewFrame {
            width: 1,
            height: 1,
            frame_id: 42,
            rgba: vec![10, 20, 30, 255],
        });

        let raw = engine.latest_preview_rgba().expect("raw frame present");
        assert_eq!((raw.width, raw.height, raw.frame_id), (1, 1, 42));
        assert_eq!(raw.rgba, vec![10, 20, 30, 255]);
        let polled_at = engine.inner.last_preview_poll_ms.load(Ordering::Relaxed);
        assert!(polled_at >= 1_000);

        let b64 = engine.latest_preview_frame().expect("legacy preview frame");
        assert_eq!(b64.frame_id, 42);
        assert_eq!(b64.rgba_base64, video::base64_encode(&[10, 20, 30, 255]));

        let vcam = engine.refresh_vcam_status();
        assert_eq!(vcam, engine.telemetry().vcam_registered);
    }

    #[test]
    fn usb_tether_link_kind_and_settings_contract() {
        assert_eq!(
            serde_json::to_string(&LinkKind::UsbTether).unwrap(),
            "\"usb_tether\""
        );
        assert_eq!(
            serde_json::from_str::<LinkKind>("\"usb_tether\"").unwrap(),
            LinkKind::UsbTether
        );
        let engine = NectAdaEngine::new();
        let status = engine.usb_tether_status();
        assert_eq!(status.guard_installed, usb_tether::get_usb_tether_status().guard_installed);
        let _ = engine.has_trusted_devices();
        assert_eq!(engine.telemetry().usb_tether_local_only, None);
    }

    #[tokio::test]
    async fn disconnect_generation_guard_protects_newer_session() {
        let engine = NectAdaEngine::new();
        let (ctrl_tx, _ctrl_rx) = mpsc::channel(4);
        let (media_tx, _media_rx) = mpsc::channel(4);
        let (disc_tx, disc_rx) = tokio::sync::watch::channel::<Option<String>>(None);
        let (_ctrl_in_tx, ctrl_in_rx) = mpsc::channel(4);
        let (_mic_tx, mic_rx) = mpsc::channel(4);
        let (_vid_tx, vid_rx) = mpsc::channel(4);
        let (_hid_tx, hid_rx) = mpsc::channel(4);

        let session = ConnectedSession {
            transport: Arc::new(ActiveTransport {
                is_usb: true,
                control_tx: ctrl_tx,
                media_tx,
                display_tx: None,
                ping_sent_at: Arc::new(Mutex::new(None)),
            }),
            control_rx: ctrl_in_rx,
            mic_rx,
            video_rx: vid_rx,
            hid_rx,
            device_id: "dev-1".to_string(),
            device_name: "Test Phone".to_string(),
            android_api: 36,
            peer_app_version: Some("v9.9.9".to_string()),
            tx_bytes: Arc::new(AtomicU64::new(0)),
            rx_bytes: Arc::new(AtomicU64::new(0)),
            rtt_ms_bits: Arc::new(AtomicU32::new(1.5f32.to_bits())),
            jitter_ms_bits: Arc::new(AtomicU32::new(0)),
            dropped_video_frags: Arc::new(AtomicU64::new(0)),
            last_rx_ms: Arc::new(AtomicU64::new(monotonic_ms())),
            disconnect_rx: disc_rx,
            tasks: Vec::new(),
        };

        engine
            .install_session(LinkKind::UsbTether, session)
            .await
            .expect("install_session succeeds");
        assert!(engine.telemetry().connected);
        assert_eq!(engine.telemetry().peer_app_version.as_deref(), Some("9.9.9"));
        assert!(engine.telemetry().version_mismatch);

        // A stale generation disconnect must NOT touch the active session.
        engine.disconnect_inner(Some(0)).await.unwrap();
        assert!(engine.telemetry().connected);

        // Signaling transport drop must automatically tear down the session.
        let _ = disc_tx.send(Some("simulated EOF".to_string()));
        for _ in 0..40 {
            if !engine.telemetry().connected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(
            !engine.telemetry().connected,
            "engine should auto-disconnect when transport signals EOF"
        );
        assert_eq!(engine.telemetry().rtt_ms, 0.0);
        assert_eq!(engine.telemetry().peer_app_version, None);
        assert!(!engine.telemetry().version_mismatch);
    }

    #[test]
    fn version_mismatch_normalization_handles_prefixes_and_disconnect() {
        assert!(!compute_version_mismatch(false, "0.2.0", Some("0.1.0")));
        assert!(!compute_version_mismatch(true, "0.2.0", None));
        assert!(!compute_version_mismatch(true, "0.2.0", Some("   ")));
        assert!(!compute_version_mismatch(true, "0.2.0", Some("v0.2.0")));
        assert!(!compute_version_mismatch(true, "V0.2.0", Some(" 0.2.0 ")));
        assert!(compute_version_mismatch(true, "0.2.0", Some("v0.2.1")));
        assert!(compute_version_mismatch(true, "0.2.0", Some("0.1.9")));
    }

    #[test]
    fn diagnostics_report_formats_sections_and_anonymizes_paths_and_ips() {
        assert_eq!(anonymize_ipv4("192.168.42.129"), "192.168.x.x");
        assert_eq!(anonymize_ipv4("10.0.15.22"), "10.0.x.x");
        assert_eq!(anonymize_ipv4("not-an-ip"), "<redacted>");

        let sanitized = sanitize_diagnostic_text(
            r"Failed reading C:\Users\latif\AppData\Roaming\NectAda\settings.json and d:/Users/alice/test.txt",
        );
        assert!(!sanitized.contains("latif"), "username leaked: {sanitized}");
        assert!(!sanitized.contains("alice"), "username leaked: {sanitized}");
        assert!(sanitized.contains(r"C:\Users\<redacted>\AppData"));
        assert!(sanitized.contains("d:/Users/<redacted>/test.txt"));

        let engine = NectAdaEngine::new();
        record_event(
            &engine.inner,
            "WARN",
            r"Sample path C:\Users\secretuser\Documents\foo.exe failed",
        );
        let report = engine.diagnostics_report();
        assert!(report.contains("# NectAda Diagnostics Report"));
        assert!(report.contains("## System & App"));
        assert!(report.contains("## Link Telemetry"));
        assert!(report.contains("## USB Tethering"));
        assert!(report.contains("## Audio Endpoints"));
        assert!(report.contains("## Virtual Camera"));
        assert!(report.contains("## Recent Events"));
        assert!(report.contains(env!("CARGO_PKG_VERSION")));
        assert!(!report.contains("secretuser"), "report leaked username");
        assert!(report.contains(r"C:\Users\<redacted>\Documents\foo.exe"));
    }

    #[tokio::test]
    async fn display_config_persists_sanitized_fps_and_vdd_status_updates_telemetry() {
        let engine = NectAdaEngine::new();
        let status = engine.get_vdd_status();
        assert_eq!(engine.telemetry().vdd_installed, status.installed);

        let prev = engine.get_settings().display;
        engine
            .set_display_config(
                false,
                true,
                Some("  ".to_string()),
                DisplayResolutionPreset::Phone20x9,
                25,
                DisplayBitratePreset::High,
                VideoCodec::Hevc,
            )
            .await
            .unwrap();
        let updated = engine.get_settings().display;
        assert!(!updated.enabled);
        assert!(updated.use_virtual_display);
        assert_eq!(updated.monitor_device_name, None);
        assert_eq!(updated.resolution, DisplayResolutionPreset::Phone20x9);
        assert_eq!(updated.fps, 30);
        assert_eq!(updated.bitrate, DisplayBitratePreset::High);
        assert_eq!(updated.codec, VideoCodec::Hevc);

        // Restore previous persisted display settings cleanly.
        engine
            .set_display_config(
                prev.enabled,
                prev.use_virtual_display,
                prev.monitor_device_name,
                prev.resolution,
                prev.fps,
                prev.bitrate,
                prev.codec,
            )
            .await
            .unwrap();
    }
}
