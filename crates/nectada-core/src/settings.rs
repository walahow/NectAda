//! Persistent desktop engine settings (`%APPDATA%\NectAda\settings.json`) and
//! lightweight Windows fullscreen-game detection via `SHQueryUserNotificationState`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result};
use nectada_proto::{CameraLens, LatencyMode, VideoCodec, VideoPreset};
use serde::{Deserialize, Serialize};
use tracing::warn;

/// Persisted PC -> Phone speaker routing and DSP settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeakerSettings {
    pub enabled: bool,
    pub device_id: Option<String>,
    pub pcm_24bit: bool,
    pub latency_mode: LatencyMode,
    pub gain: f32,
    pub sync_windows_volume: bool,
}

impl Default for SpeakerSettings {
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

/// Persisted Phone -> PC microphone routing and preamp settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MicSettings {
    pub enabled: bool,
    pub sink_device_id: Option<String>,
    pub gain: f32,
    pub echo_guard: bool,
}

impl Default for MicSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            sink_device_id: None,
            gain: 11.9,
            echo_guard: true,
        }
    }
}

/// Persisted Phone -> PC camera encoder and lens settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraSettings {
    pub enabled: bool,
    pub preset: VideoPreset,
    pub codec: VideoCodec,
    pub lens: CameraLens,
    pub torch: bool,
    pub lock_ae_af: bool,
}

impl Default for CameraSettings {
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

/// Complete desktop settings owned and persisted by `nectada-core` so headless
/// `--background` tray boots apply user preferences without spawning WebView2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub speaker: SpeakerSettings,
    pub mic: MicSettings,
    pub camera: CameraSettings,
    pub run_in_background: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            speaker: SpeakerSettings::default(),
            mic: MicSettings::default(),
            camera: CameraSettings::default(),
            run_in_background: true,
        }
    }
}

impl AppSettings {
    /// Default settings file path (`%APPDATA%\NectAda\settings.json` on Windows,
    /// falling back to `.nectada_settings.json` in temp/current dir if `APPDATA` is missing).
    pub fn default_path() -> PathBuf {
        #[cfg(windows)]
        {
            if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
                return PathBuf::from(appdata).join("NectAda").join("settings.json");
            }
            fallback_settings_path()
        }
        #[cfg(not(windows))]
        {
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(xdg).join("nectada").join("settings.json");
            }
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(home)
                    .join(".config")
                    .join("nectada")
                    .join("settings.json");
            }
            fallback_settings_path()
        }
    }

    /// Load settings from [`Self::default_path()`], falling back to defaults if
    /// missing or corrupt.
    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    /// Load settings from `path`, falling back to defaults if missing or corrupt.
    pub fn load_from(path: &Path) -> Self {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(_) => return Self::default(),
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(mut parsed) => {
                parsed.sanitize();
                parsed
            }
            Err(err) => {
                warn!(
                    "settings file {} is corrupt ({err}); falling back to defaults",
                    path.display()
                );
                Self::default()
            }
        }
    }

    /// Atomically persist settings to [`Self::default_path()`].
    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::default_path())
    }

    /// Atomically persist settings to `path` by writing a sibling `.tmp` file
    /// and renaming it into place.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let mut sanitized = self.clone();
        sanitized.sanitize();
        let json = serde_json::to_vec_pretty(&sanitized)
            .context("failed to serialize NectAda settings")?;

        let tmp_path = temp_path_for(path);
        std::fs::write(&tmp_path, &json)
            .with_context(|| format!("failed to write temporary settings {}", tmp_path.display()))?;
        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err).with_context(|| {
                format!(
                    "failed to atomically replace settings file {}",
                    path.display()
                )
            });
        }
        Ok(())
    }

    fn sanitize(&mut self) {
        if !self.speaker.gain.is_finite() {
            self.speaker.gain = SpeakerSettings::default().gain;
        } else {
            self.speaker.gain = self.speaker.gain.clamp(0.0, 2.0);
        }
        if !self.mic.gain.is_finite() {
            self.mic.gain = MicSettings::default().gain;
        } else {
            self.mic.gain = self.mic.gain.clamp(0.0, 16.0);
        }
    }
}

fn fallback_settings_path() -> PathBuf {
    let dir = std::env::temp_dir();
    if dir.as_os_str().is_empty() {
        PathBuf::from(".nectada_settings.json")
    } else {
        dir.join(".nectada_settings.json")
    }
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

/// Returns `true` when Windows reports an active fullscreen D3D game or busy
/// fullscreen presentation (`QUNS_RUNNING_D3D_FULL_SCREEN` / `QUNS_BUSY`).
///
/// Calls are rate-limited to at most once every 500 ms so polling from preview
/// or telemetry loops is effectively free.
pub fn is_fullscreen_game_active() -> bool {
    const CACHE_TTL_MS: u64 = 500;
    static LAST_CHECK_MS: AtomicU64 = AtomicU64::new(0);
    static CACHED_ACTIVE: AtomicBool = AtomicBool::new(false);

    let now = crate::monotonic_ms();
    let last = LAST_CHECK_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < CACHE_TTL_MS {
        return CACHED_ACTIVE.load(Ordering::Relaxed);
    }

    let active = query_fullscreen_game_uncached();
    CACHED_ACTIVE.store(active, Ordering::Relaxed);
    LAST_CHECK_MS.store(now, Ordering::Relaxed);
    active
}

fn query_fullscreen_game_uncached() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::{
            SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
        };
        match unsafe { SHQueryUserNotificationState() } {
            Ok(state) => state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_BUSY,
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nectada_proto::crypto::generate_hex_id;

    #[test]
    fn settings_round_trip_save_and_load() {
        let dir = std::env::temp_dir().join(format!("nectada_settings_test_{}", generate_hex_id()));
        let path = dir.join("settings.json");

        let custom = AppSettings {
            speaker: SpeakerSettings {
                enabled: false,
                device_id: Some("{0.0.0.00000000}.{abc-123}".to_string()),
                pcm_24bit: false,
                latency_mode: LatencyMode::Stable,
                gain: 0.75,
                sync_windows_volume: false,
            },
            mic: MicSettings {
                enabled: false,
                sink_device_id: Some("{0.0.0.00000000}.{cable-in}".to_string()),
                gain: 4.5,
                echo_guard: false,
            },
            camera: CameraSettings {
                enabled: false,
                preset: VideoPreset::High,
                codec: VideoCodec::Hevc,
                lens: CameraLens::BackUltrawide,
                torch: true,
                lock_ae_af: true,
            },
            run_in_background: false,
        };

        custom.save_to(&path).expect("save settings");
        assert!(path.exists(), "settings file should exist");
        assert!(
            !temp_path_for(&path).exists(),
            "temporary file should be renamed away"
        );

        let loaded = AppSettings::load_from(&path);
        assert_eq!(loaded, custom);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_missing_settings_fall_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("nectada_settings_corrupt_{}", generate_hex_id()));
        let missing = dir.join("does_not_exist.json");
        assert_eq!(AppSettings::load_from(&missing), AppSettings::default());

        std::fs::create_dir_all(&dir).unwrap();
        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, b"{not valid json!!!").unwrap();
        assert_eq!(AppSettings::load_from(&corrupt), AppSettings::default());

        // Partial JSON fills omitted fields from Default.
        let partial = dir.join("partial.json");
        std::fs::write(&partial, br#"{"run_in_background": false}"#).unwrap();
        let loaded = AppSettings::load_from(&partial);
        assert!(!loaded.run_in_background);
        assert_eq!(loaded.speaker, SpeakerSettings::default());
        assert_eq!(loaded.mic, MicSettings::default());
        assert_eq!(loaded.camera, CameraSettings::default());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fullscreen_game_detection_does_not_panic() {
        let _ = is_fullscreen_game_active();
        let _ = is_fullscreen_game_active();
    }
}
