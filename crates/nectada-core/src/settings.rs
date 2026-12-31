//! Persistent desktop engine settings (`%APPDATA%\NectAda\settings.json`) and
//! lightweight Windows fullscreen-game detection via `SHQueryUserNotificationState`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result};
use nectada_proto::{
    CameraLens, DisplayBitratePreset, DisplayResolutionPreset, DockMacroAccent, DockMacroButton,
    LatencyMode, VideoCodec, VideoPreset, MAX_CUSTOM_DOCK_MACROS,
};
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

/// Persisted PC -> Phone USB Extended Display (`DISPLAY`) settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    pub enabled: bool,
    pub use_virtual_display: bool,
    pub monitor_device_name: Option<String>,
    pub resolution: DisplayResolutionPreset,
    pub fps: u32,
    pub bitrate: DisplayBitratePreset,
    pub codec: VideoCodec,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            use_virtual_display: true,
            monitor_device_name: None,
            resolution: DisplayResolutionPreset::Fhd16x9,
            fps: 60,
            bitrate: DisplayBitratePreset::Balanced,
            codec: VideoCodec::H264,
        }
    }
}

/// Action executed on the PC when a custom OLED Dock button is tapped on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CustomMacroAction {
    Hotkey { modifiers: Vec<String>, key: String },
    Preset { preset: String },
    NectadaToggle { target: String },
    AppLaunch { path: String },
}

/// User-configurable OLED Dock button persisted on the PC; only display metadata is synced to phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomDockMacro {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub sublabel: String,
    #[serde(default)]
    pub accent: DockMacroAccent,
    pub action: CustomMacroAction,
}

impl CustomDockMacro {
    /// Convert to display-only wire metadata sent PC -> Phone via `ControlMessage::SyncDockMacros`.
    pub fn to_wire_button(&self) -> DockMacroButton {
        DockMacroButton {
            id: self.id.clone(),
            label: self.label.clone(),
            sublabel: self.sublabel.clone(),
            accent: self.accent,
        }
    }
}

/// The 6 built-in OLED Dock macro buttons matching NectAda's classic Touch Bar strip.
pub fn default_dock_macros() -> Vec<CustomDockMacro> {
    vec![
        CustomDockMacro {
            id: "default_escape".to_string(),
            label: "ESC".to_string(),
            sublabel: "KEY".to_string(),
            accent: DockMacroAccent::Neutral,
            action: CustomMacroAction::Preset {
                preset: "escape".to_string(),
            },
        },
        CustomDockMacro {
            id: "default_snip".to_string(),
            label: "SNIP".to_string(),
            sublabel: "WIN+SHIFT+S".to_string(),
            accent: DockMacroAccent::Neutral,
            action: CustomMacroAction::Preset {
                preset: "snip".to_string(),
            },
        },
        CustomDockMacro {
            id: "default_task_view".to_string(),
            label: "TASK VIEW".to_string(),
            sublabel: "WIN+TAB".to_string(),
            accent: DockMacroAccent::Neutral,
            action: CustomMacroAction::Preset {
                preset: "task_view".to_string(),
            },
        },
        CustomDockMacro {
            id: "default_emoji".to_string(),
            label: "EMOJI".to_string(),
            sublabel: "WIN+.".to_string(),
            accent: DockMacroAccent::Neutral,
            action: CustomMacroAction::Preset {
                preset: "emoji".to_string(),
            },
        },
        CustomDockMacro {
            id: "default_desktop".to_string(),
            label: "DESKTOP".to_string(),
            sublabel: "WIN+D".to_string(),
            accent: DockMacroAccent::Neutral,
            action: CustomMacroAction::Preset {
                preset: "show_desktop".to_string(),
            },
        },
        CustomDockMacro {
            id: "default_lock_pc".to_string(),
            label: "LOCK PC".to_string(),
            sublabel: "WIN+L".to_string(),
            accent: DockMacroAccent::Amber,
            action: CustomMacroAction::Preset {
                preset: "lock_pc".to_string(),
            },
        },
    ]
}

fn clamp_trimmed_chars(raw: &str, max_chars: usize) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Sanitize user-configured custom Dock macros:
/// - Clamps list length to [`MAX_CUSTOM_DOCK_MACROS`] (8)
/// - Trims and clamps `label` <= 18 chars (fallback `"MACRO N"` if empty)
/// - Trims and clamps `sublabel` <= 20 chars
/// - Guarantees every entry has a non-empty unique `id`
/// - Normalizes action strings cleanly
pub fn sanitize_dock_macros(raw: Vec<CustomDockMacro>) -> Vec<CustomDockMacro> {
    let mut out = Vec::with_capacity(raw.len().min(MAX_CUSTOM_DOCK_MACROS));
    let mut seen_ids = HashSet::new();
    let mut next_gen = 1usize;

    for (idx, item) in raw.into_iter().take(MAX_CUSTOM_DOCK_MACROS).enumerate() {
        let mut id: String = item
            .id
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(32)
            .collect();
        if id.is_empty() || seen_ids.contains(&id) {
            loop {
                let candidate = format!("macro_{next_gen}");
                next_gen += 1;
                if !seen_ids.contains(&candidate) {
                    id = candidate;
                    break;
                }
            }
        }
        seen_ids.insert(id.clone());

        let mut label = clamp_trimmed_chars(&item.label, 18);
        if label.is_empty() {
            label = format!("MACRO {}", idx + 1);
        }
        let sublabel = clamp_trimmed_chars(&item.sublabel, 20);

        let action = match item.action {
            CustomMacroAction::Hotkey { modifiers, key } => {
                let mut seen_mods = HashSet::new();
                let clean_mods = modifiers
                    .into_iter()
                    .map(|m| m.trim().to_ascii_lowercase())
                    .filter(|m| !m.is_empty() && seen_mods.insert(m.clone()))
                    .collect();
                let clean_key = key.trim().to_ascii_uppercase();
                CustomMacroAction::Hotkey {
                    modifiers: clean_mods,
                    key: clean_key,
                }
            }
            CustomMacroAction::Preset { preset } => CustomMacroAction::Preset {
                preset: preset.trim().to_ascii_lowercase(),
            },
            CustomMacroAction::NectadaToggle { target } => CustomMacroAction::NectadaToggle {
                target: target.trim().to_ascii_lowercase(),
            },
            CustomMacroAction::AppLaunch { path } => CustomMacroAction::AppLaunch {
                path: path.trim().to_string(),
            },
        };

        out.push(CustomDockMacro {
            id,
            label,
            sublabel,
            accent: item.accent,
            action,
        });
    }

    out
}

fn default_true() -> bool {
    true
}

/// Complete desktop settings owned and persisted by `nectada-core` so headless
/// `--background` tray boots apply user preferences without spawning WebView2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub speaker: SpeakerSettings,
    pub mic: MicSettings,
    pub camera: CameraSettings,
    #[serde(default)]
    pub display: DisplaySettings,
    pub run_in_background: bool,
    #[serde(default = "default_true")]
    pub auto_connect_usb_tether: bool,
    #[serde(default = "default_dock_macros")]
    pub dock_macros: Vec<CustomDockMacro>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            speaker: SpeakerSettings::default(),
            mic: MicSettings::default(),
            camera: CameraSettings::default(),
            display: DisplaySettings::default(),
            run_in_background: true,
            auto_connect_usb_tether: true,
            dock_macros: default_dock_macros(),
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
        self.display.fps = if self.display.fps <= 45 { 30 } else { 60 };
        self.display.monitor_device_name = self
            .display
            .monitor_device_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        self.dock_macros = sanitize_dock_macros(std::mem::take(&mut self.dock_macros));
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
            display: DisplaySettings {
                enabled: true,
                use_virtual_display: false,
                monitor_device_name: Some(r"\\.\DISPLAY2".to_string()),
                resolution: DisplayResolutionPreset::Phone20x9,
                fps: 30,
                bitrate: DisplayBitratePreset::High,
                codec: VideoCodec::Hevc,
            },
            run_in_background: false,
            auto_connect_usb_tether: false,
            dock_macros: vec![
                CustomDockMacro {
                    id: "custom_discord".to_string(),
                    label: "MUTE MIC".to_string(),
                    sublabel: "CTRL+SHIFT+M".to_string(),
                    accent: DockMacroAccent::Live,
                    action: CustomMacroAction::Hotkey {
                        modifiers: vec!["ctrl".to_string(), "shift".to_string()],
                        key: "M".to_string(),
                    },
                },
                CustomDockMacro {
                    id: "custom_app".to_string(),
                    label: "NOTEPAD".to_string(),
                    sublabel: "APP".to_string(),
                    accent: DockMacroAccent::Gold,
                    action: CustomMacroAction::AppLaunch {
                        path: r"C:\Windows\System32\notepad.exe".to_string(),
                    },
                },
            ],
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

        // Partial / legacy JSON without auto_connect_usb_tether fills omitted fields from Default (true).
        let partial = dir.join("partial.json");
        std::fs::write(&partial, br#"{"run_in_background": false}"#).unwrap();
        let loaded = AppSettings::load_from(&partial);
        assert!(!loaded.run_in_background);
        assert!(loaded.auto_connect_usb_tether);
        assert_eq!(loaded.speaker, SpeakerSettings::default());
        assert_eq!(loaded.mic, MicSettings::default());
        assert_eq!(loaded.camera, CameraSettings::default());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_dock_macros_clamps_count_lengths_and_deduplicates_ids() {
        let mut raw = Vec::new();
        for i in 0..12 {
            raw.push(CustomDockMacro {
                id: if i == 0 {
                    "   ".to_string()
                } else {
                    "dup_id".to_string()
                },
                label: if i == 0 {
                    "   ".to_string()
                } else {
                    format!("VERY_LONG_MACRO_LABEL_NUMBER_{i}")
                },
                sublabel: format!("SUBLABEL_EXCEEDING_TWENTY_CHARS_{i}"),
                accent: DockMacroAccent::Neutral,
                action: CustomMacroAction::Hotkey {
                    modifiers: vec![" CTRL ".to_string(), "ctrl".to_string(), "Shift".to_string()],
                    key: " f12 ".to_string(),
                },
            });
        }

        let clean = sanitize_dock_macros(raw);
        assert_eq!(clean.len(), MAX_CUSTOM_DOCK_MACROS);

        let mut ids = HashSet::new();
        for m in &clean {
            assert!(!m.id.is_empty());
            assert!(ids.insert(m.id.clone()), "duplicate id {}", m.id);
            assert!(m.label.chars().count() <= 18, "label too long: {}", m.label);
            assert!(!m.label.is_empty());
            assert!(
                m.sublabel.chars().count() <= 20,
                "sublabel too long: {}",
                m.sublabel
            );
            assert_eq!(
                m.action,
                CustomMacroAction::Hotkey {
                    modifiers: vec!["ctrl".to_string(), "shift".to_string()],
                    key: "F12".to_string(),
                }
            );
        }
        assert_eq!(clean[0].label, "MACRO 1");

        let wire = clean[1].to_wire_button();
        assert_eq!(wire.id, clean[1].id);
        assert_eq!(wire.label, clean[1].label);
        assert_eq!(wire.sublabel, clean[1].sublabel);
        assert_eq!(wire.accent, clean[1].accent);
    }

    #[test]
    fn default_dock_macros_match_expected_six_buttons() {
        let defs = default_dock_macros();
        assert_eq!(defs.len(), 6);
        assert_eq!(defs[0].label, "ESC");
        assert_eq!(defs[0].sublabel, "KEY");
        assert_eq!(defs[1].label, "SNIP");
        assert_eq!(defs[2].label, "TASK VIEW");
        assert_eq!(defs[3].label, "EMOJI");
        assert_eq!(defs[4].label, "DESKTOP");
        assert_eq!(defs[5].label, "LOCK PC");
        assert_eq!(defs[5].accent, DockMacroAccent::Amber);
    }

    #[test]
    fn fullscreen_game_detection_does_not_panic() {
        let _ = is_fullscreen_game_active();
        let _ = is_fullscreen_game_active();
    }
}
