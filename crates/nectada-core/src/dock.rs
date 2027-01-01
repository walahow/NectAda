//! Windows OLED Dock Mode backend:
//! - SMTC (`GlobalSystemMediaTransportControlsSessionManager`) Now Playing reader & media control
//!   supporting Spotify, YouTube, YouTube Music (Chrome/Edge/Firefox/PWA), with `VK_MEDIA_*` fallback.
//! - Zero-lock live Windows clipboard watcher (`GetClipboardSequenceNumber`) respecting password-manager
//!   privacy flags (`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory`).
//! - Native Win32 `SendInput` Touch Bar shortcuts & `LockWorkStation`.

use anyhow::{bail, Result};
use nectada_proto::{ClipboardKind, DockAction, StratagemDir, MAX_STRATAGEM_LEN};
use serde::{Deserialize, Serialize};

const MAX_CLIPBOARD_PREVIEW_CHARS: usize = 140;
const MAX_MEDIA_TEXT_CHARS: usize = 84;
#[cfg(windows)]
const SMTC_THUMB_MAX_W: u32 = 160;
#[cfg(windows)]
const SMTC_THUMB_MAX_H: u32 = 160;
#[cfg(windows)]
const SMTC_THUMB_MAX_JPEG_BYTES: usize = 24 * 1024;
#[cfg(windows)]
const MAX_SMTC_THUMBNAIL_RAW_BYTES: u64 = 4 * 1024 * 1024;
#[cfg(windows)]
const CLIPBOARD_IMG_MAX_W: u32 = 360;
#[cfg(windows)]
const CLIPBOARD_IMG_MAX_H: u32 = 220;
#[cfg(windows)]
const CLIPBOARD_IMG_MAX_JPEG_BYTES: usize = 44 * 1024;
#[cfg(windows)]
const MAX_CLIPBOARD_PNG_BYTES: usize = 16 * 1024 * 1024;
#[cfg(windows)]
const MAX_CLIPBOARD_DIB_BYTES: usize = 32 * 1024 * 1024;
pub const GITHUB_RELEASES_FALLBACK_URL: &str = "https://github.com/walahow/NectAda/releases";

/// Result of checking GitHub Releases API for a newer NectAda desktop release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes_preview: Option<String>,
    pub error: Option<String>,
}

/// Hardware Set-1 keyboard scan code with extended-key flag (required for Arrow keys in DirectInput).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScancodeKey {
    pub scan: u16,
    pub extended: bool,
}

/// Official Helldivers 2 Reinforce (Revive Teammate) sequence: ↑ ↓ → ← ↑.
pub const HD2_REINFORCE_SEQ: [StratagemDir; 5] = [
    StratagemDir::Up,
    StratagemDir::Down,
    StratagemDir::Right,
    StratagemDir::Left,
    StratagemDir::Up,
];

/// Official Helldivers 2 Mission Hellbomb (NUX-223) sequence: ↓ ↑ ← ↓ ↑ → ↓ ↑.
pub const HD2_HELLBOMB_SEQ: [StratagemDir; 8] = [
    StratagemDir::Down,
    StratagemDir::Up,
    StratagemDir::Left,
    StratagemDir::Down,
    StratagemDir::Up,
    StratagemDir::Right,
    StratagemDir::Down,
    StratagemDir::Up,
];

/// Official Helldivers 2 Buzzard Napalm Barrage prototype sequence: ↑ ← ← → ↓ ↓.
pub const HD2_BUZZARD_NAPALM_SEQ: [StratagemDir; 6] = [
    StratagemDir::Up,
    StratagemDir::Left,
    StratagemDir::Left,
    StratagemDir::Right,
    StratagemDir::Down,
    StratagemDir::Down,
];

/// Official Helldivers 2 Buzzard Mini-Nuke Strike prototype sequence: ↑ ← ↓ ↓ ↑ ↑.
pub const HD2_BUZZARD_MININUKE_SEQ: [StratagemDir; 6] = [
    StratagemDir::Up,
    StratagemDir::Left,
    StratagemDir::Down,
    StratagemDir::Down,
    StratagemDir::Up,
    StratagemDir::Up,
];

/// Return a pseudo-random delay in `[min_ms, max_ms]` using OS-seeded `RandomState`.
pub fn jitter_ms(min_ms: u64, max_ms: u64, salt: u64) -> u64 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    if max_ms <= min_ms {
        return min_ms;
    }
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(salt);
    let r = hasher.finish();
    min_ms + (r % (max_ms - min_ms + 1))
}

/// Map a stratagem direction to its US QWERTY Set-1 hardware scan code (WASD or Arrow keys).
pub fn stratagem_dir_scancode(dir: StratagemDir, use_arrows: bool) -> ScancodeKey {
    if use_arrows {
        match dir {
            StratagemDir::Up => ScancodeKey { scan: 0x48, extended: true },
            StratagemDir::Down => ScancodeKey { scan: 0x50, extended: true },
            StratagemDir::Left => ScancodeKey { scan: 0x4B, extended: true },
            StratagemDir::Right => ScancodeKey { scan: 0x4D, extended: true },
        }
    } else {
        match dir {
            StratagemDir::Up => ScancodeKey { scan: 0x11, extended: false },    // W
            StratagemDir::Down => ScancodeKey { scan: 0x1F, extended: false },  // S
            StratagemDir::Left => ScancodeKey { scan: 0x1E, extended: false },  // A
            StratagemDir::Right => ScancodeKey { scan: 0x20, extended: false }, // D
        }
    }
}

/// Snapshot of Windows Now Playing metadata from SMTC.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaSnapshot {
    pub source: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub playing: bool,
    pub thumbnail_b64: Option<String>,
}

/// Snapshot of current Windows clipboard content (sanitized & privacy-filtered).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClipboardSnapshot {
    pub kind: ClipboardKind,
    pub preview: Option<String>,
    pub image_b64: Option<String>,
}

/// Sanitize arbitrary clipboard text into a compact single-line preview capped at `max_chars`.
pub fn sanitize_preview_text(raw: &str, max_chars: usize) -> Option<String> {
    let mut out = String::new();
    let mut prev_space = true;
    let mut count = 0usize;
    let mut truncated = false;

    for ch in raw.chars() {
        let normalized = if ch.is_whitespace() || ch.is_control() {
            ' '
        } else {
            ch
        };
        if normalized == ' ' {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        if count >= max_chars {
            truncated = true;
            break;
        }
        out.push(normalized);
        count += 1;
    }

    let trimmed = out.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    if truncated {
        let mut s = trimmed.to_string();
        s.push('…');
        Some(s)
    } else {
        Some(trimmed.to_string())
    }
}

/// Normalize a Windows SMTC `SourceAppUserModelId` and optional track title into a clean
/// source badge (detecting Spotify, YouTube Music, YouTube, and common browsers/players)
/// while stripping redundant `" - YouTube"` / `" - YouTube Music"` suffixes from browser titles.
pub fn normalize_media_source_and_title(
    raw_aumid: &str,
    raw_title: &str,
) -> (Option<String>, Option<String>) {
    let lower = raw_aumid.to_ascii_lowercase();
    let mut title = raw_title.trim().to_string();

    let mut source: Option<&'static str> = if lower.contains("spotify") {
        Some("SPOTIFY")
    } else if lower.contains("cinhimbnkkaeohfgghhklpknlkffjgod") || lower.contains("youtubemusic") {
        Some("YT MUSIC")
    } else if lower.contains("agimnkijcaahngcdmfeangaknmldooml") || lower.contains("youtube") {
        Some("YOUTUBE")
    } else if lower.contains("chrome") {
        Some("CHROME")
    } else if lower.contains("msedge") || lower.contains("edge") {
        Some("EDGE")
    } else if lower.contains("firefox") {
        Some("FIREFOX")
    } else if lower.contains("brave") {
        Some("BRAVE")
    } else if lower.contains("opera") {
        Some("OPERA")
    } else if lower.contains("vivaldi") {
        Some("VIVALDI")
    } else if lower.contains("vlc") {
        Some("VLC")
    } else if lower.contains("foobar") {
        Some("FOOBAR")
    } else if lower.contains("music.ui") || lower.contains("zunemusic") || lower.contains("mediaplayer") {
        Some("MEDIA")
    } else if !raw_aumid.trim().is_empty() {
        Some("MEDIA")
    } else {
        None
    };

    if let Some(stripped) = title.strip_suffix(" - YouTube Music") {
        source = Some("YT MUSIC");
        title = stripped.trim().to_string();
    } else if let Some(stripped) = title.strip_suffix(" - YouTube") {
        source = Some("YOUTUBE");
        title = stripped.trim().to_string();
    }

    let clean_title = sanitize_preview_text(&title, MAX_MEDIA_TEXT_CHARS);
    (source.map(str::to_string), clean_title)
}

/// Stateful Windows clipboard watcher using zero-lock `GetClipboardSequenceNumber()`.
#[derive(Default)]
pub struct ClipboardWatcher {
    last_seq: u32,
    initialized: bool,
    last_snapshot: ClipboardSnapshot,
}

impl ClipboardWatcher {
    pub fn reset(&mut self) {
        self.last_seq = 0;
        self.initialized = false;
        self.last_snapshot = ClipboardSnapshot::default();
    }

    /// Returns `true` if the Windows clipboard sequence number has changed since the last read.
    /// Zero-lock fast check suitable for deciding whether to dispatch a blocking clipboard read.
    pub fn needs_refresh(&self) -> bool {
        #[cfg(windows)]
        {
            use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
            !self.initialized || unsafe { GetClipboardSequenceNumber() } != self.last_seq
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Returns the last cached clipboard snapshot without touching Win32 clipboard APIs.
    pub fn cached(&self) -> ClipboardSnapshot {
        self.last_snapshot.clone()
    }

    /// Returns the current clipboard snapshot, only opening the Windows clipboard when
    /// `GetClipboardSequenceNumber()` changes since the last successful read.
    pub fn poll(&mut self) -> ClipboardSnapshot {
        #[cfg(windows)]
        {
            self.poll_windows()
        }
        #[cfg(not(windows))]
        {
            self.last_snapshot.clone()
        }
    }

    #[cfg(windows)]
    fn poll_windows(&mut self) -> ClipboardSnapshot {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

        let seq = unsafe { GetClipboardSequenceNumber() };
        if self.initialized && seq == self.last_seq {
            return self.last_snapshot.clone();
        }
        if let Some(snap) = read_windows_clipboard_once() {
            self.last_seq = seq;
            self.initialized = true;
            self.last_snapshot = snap;
        }
        self.last_snapshot.clone()
    }
}

/// Track identity key used by [`MediaWatcher`] to cache SMTC thumbnails across polls.
type MediaTrackKey = (Option<String>, Option<String>, Option<String>);

/// Stateful Windows SMTC media watcher that caches the scaled JPEG thumbnail per
/// `(source, title, artist)` track so artwork is only decoded on track change (plus at most
/// one retry if a player populates artwork asynchronously after changing the track title).
#[derive(Default)]
pub struct MediaWatcher {
    last_track_key: Option<MediaTrackKey>,
    cached_thumbnail_b64: Option<String>,
    missing_attempts: u8,
}

impl MediaWatcher {
    pub fn reset(&mut self) {
        self.last_track_key = None;
        self.cached_thumbnail_b64 = None;
        self.missing_attempts = 0;
    }

    /// Poll Windows SMTC Now Playing state, reusing the cached JPEG thumbnail for unchanged tracks.
    pub fn poll(&mut self) -> MediaSnapshot {
        #[cfg(windows)]
        {
            self.poll_windows()
        }
        #[cfg(not(windows))]
        {
            MediaSnapshot::default()
        }
    }

    fn resolve_thumbnail_with<F>(&mut self, key: MediaTrackKey, fetch: F) -> Option<String>
    where
        F: FnOnce() -> Option<String>,
    {
        if key.0.is_none() && key.1.is_none() && key.2.is_none() {
            self.reset();
            return None;
        }

        if self.last_track_key.as_ref() != Some(&key) {
            self.last_track_key = Some(key);
            self.cached_thumbnail_b64 = fetch();
            self.missing_attempts = if self.cached_thumbnail_b64.is_some() { 0 } else { 1 };
            return self.cached_thumbnail_b64.clone();
        }

        if self.cached_thumbnail_b64.is_none() && self.missing_attempts < 2 {
            self.cached_thumbnail_b64 = fetch();
            self.missing_attempts = 2;
        }
        self.cached_thumbnail_b64.clone()
    }

    #[cfg(windows)]
    fn poll_windows(&mut self) -> MediaSnapshot {
        match read_smtc_snapshot_windows(Some(self)) {
            Some(snap) => snap,
            None => {
                self.reset();
                MediaSnapshot::default()
            }
        }
    }
}

/// Compute aspect-ratio-preserving target dimensions fitting inside `(max_w, max_h)`
/// without ever upscaling.
pub(crate) fn fit_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (0, 0);
    }
    if src_w <= max_w && src_h <= max_h {
        return (src_w, src_h);
    }
    let scale_w = max_w as f64 / src_w as f64;
    let scale_h = max_h as f64 / src_h as f64;
    let scale = scale_w.min(scale_h);
    let dst_w = ((src_w as f64 * scale).round() as u32).clamp(1, max_w);
    let dst_h = ((src_h as f64 * scale).round() as u32).clamp(1, max_h);
    (dst_w, dst_h)
}

/// Prepend a valid 14-byte `BITMAPFILEHEADER` to raw Windows `CF_DIB` bytes so WIC can decode it.
pub(crate) fn build_bmp_from_cf_dib(dib: &[u8]) -> Option<Vec<u8>> {
    const BMP_FILE_HEADER_LEN: usize = 14;
    const BI_BITFIELDS: u32 = 3;
    const BI_ALPHABITFIELDS: u32 = 6;

    if dib.len() < 12 {
        return None;
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    if header_size < 12 || header_size > dib.len() {
        return None;
    }

    let extra_bytes = if header_size == 12 {
        // BITMAPCOREHEADER
        let bit_count = u16::from_le_bytes([dib[10], dib[11]]);
        if bit_count <= 8 {
            (1usize << bit_count).checked_mul(3)?
        } else {
            0
        }
    } else if header_size >= 40 {
        // BITMAPINFOHEADER / BITMAPV4HEADER / BITMAPV5HEADER
        let bit_count = u16::from_le_bytes([dib[14], dib[15]]);
        let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
        let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]) as usize;

        let masks_bytes = if header_size == 40 {
            match compression {
                BI_BITFIELDS => 12usize,
                BI_ALPHABITFIELDS => 16usize,
                _ => 0usize,
            }
        } else {
            0usize
        };
        let palette_entries = if clr_used > 0 {
            clr_used
        } else if bit_count <= 8 {
            1usize << bit_count
        } else {
            0usize
        };
        let palette_bytes = palette_entries.checked_mul(4)?;
        masks_bytes.checked_add(palette_bytes)?
    } else {
        return None;
    };

    let bf_off_bits = BMP_FILE_HEADER_LEN
        .checked_add(header_size)?
        .checked_add(extra_bytes)?;
    let bf_size = BMP_FILE_HEADER_LEN.checked_add(dib.len())?;
    if bf_off_bits > bf_size || bf_size > u32::MAX as usize {
        return None;
    }

    let mut bmp = Vec::with_capacity(bf_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(bf_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(bf_off_bits as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

/// Decode arbitrary PNG/JPEG/BMP/etc. image bytes via Windows WIC, proportionally downscale
/// into `(max_w, max_h)` without upscaling, encode to JPEG bounded by `max_jpeg_bytes`, and
/// return standard Base64. Never panics; returns `None` on any error.
pub fn encode_image_bytes_to_jpeg_b64(
    raw: &[u8],
    max_w: u32,
    max_h: u32,
    max_jpeg_bytes: usize,
) -> Option<String> {
    #[cfg(windows)]
    {
        encode_image_bytes_to_jpeg_b64_windows(raw, max_w, max_h, max_jpeg_bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = (raw, max_w, max_h, max_jpeg_bytes);
        None
    }
}

/// Execute an OS-level `DockAction` on Windows (SMTC media control, `SendInput` shortcuts, or lock).
/// Returns `true` if handled as an OS action, or `false` for NectAda-internal toggle actions.
pub fn execute_os_dock_action(action: DockAction) -> bool {
    match action {
        DockAction::ToggleMic
        | DockAction::ToggleSpeaker
        | DockAction::ToggleCamera
        | DockAction::ToggleTorch
        | DockAction::CycleLens => false,
        other => {
            #[cfg(windows)]
            execute_os_dock_action_windows(other);
            #[cfg(not(windows))]
            let _ = other;
            true
        }
    }
}

/// Execute a validated Helldivers 2 stratagem directional sequence (1..=12 arrows)
/// using standard Win32 `SendInput` scan codes and randomized human-paced per-key delays.
pub fn execute_stratagem_sequence(sequence: &[StratagemDir], use_arrows: bool) {
    if sequence.is_empty() || sequence.len() > MAX_STRATAGEM_LEN {
        return;
    }
    #[cfg(windows)]
    execute_hd2_stratagem(sequence, use_arrows);
    #[cfg(not(windows))]
    let _ = (sequence, use_arrows);
}

/// Read current Windows SMTC media metadata (prioritizing any currently-playing session across
/// Spotify, Chrome/Edge/Firefox YouTube & YouTube Music, and other media apps).
pub fn read_media_snapshot() -> MediaSnapshot {
    MediaWatcher::default().poll()
}

/// Normalize a semantic version string by trimming whitespace and stripping a leading `v`/`V`.
pub fn normalize_version_str(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// Parse a semver string (e.g. `"v1.2.3"`, `"0.2.0-beta.1"`) into `(major, minor, patch)`.
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let norm = normalize_version_str(raw);
    let core = norm.split(['-', '+']).next()?.trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = match parts.next() {
        Some(p) => p.parse::<u64>().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `true` if `latest` parses to a strictly greater `(major, minor, patch)` than `current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Map an allowlisted modifier name (`ctrl`, `shift`, `alt`, `win`) to its Set-1 hardware scan code.
fn modifier_scancode(name: &str) -> Option<(&'static str, ScancodeKey)> {
    match name.trim().to_ascii_lowercase().as_str() {
        "ctrl" => Some(("ctrl", ScancodeKey { scan: 0x1D, extended: false })),
        "shift" => Some(("shift", ScancodeKey { scan: 0x2A, extended: false })),
        "alt" => Some(("alt", ScancodeKey { scan: 0x38, extended: false })),
        "win" => Some(("win", ScancodeKey { scan: 0x5B, extended: true })),
        _ => None,
    }
}

/// Map an allowlisted key name to its US QWERTY Set-1 hardware scan code (with `extended` flag).
fn key_scancode(name: &str) -> Option<(&'static str, ScancodeKey)> {
    match name.trim().to_ascii_uppercase().as_str() {
        "A" => Some(("A", ScancodeKey { scan: 0x1E, extended: false })),
        "B" => Some(("B", ScancodeKey { scan: 0x30, extended: false })),
        "C" => Some(("C", ScancodeKey { scan: 0x2E, extended: false })),
        "D" => Some(("D", ScancodeKey { scan: 0x20, extended: false })),
        "E" => Some(("E", ScancodeKey { scan: 0x12, extended: false })),
        "F" => Some(("F", ScancodeKey { scan: 0x21, extended: false })),
        "G" => Some(("G", ScancodeKey { scan: 0x22, extended: false })),
        "H" => Some(("H", ScancodeKey { scan: 0x23, extended: false })),
        "I" => Some(("I", ScancodeKey { scan: 0x17, extended: false })),
        "J" => Some(("J", ScancodeKey { scan: 0x24, extended: false })),
        "K" => Some(("K", ScancodeKey { scan: 0x25, extended: false })),
        "L" => Some(("L", ScancodeKey { scan: 0x26, extended: false })),
        "M" => Some(("M", ScancodeKey { scan: 0x32, extended: false })),
        "N" => Some(("N", ScancodeKey { scan: 0x31, extended: false })),
        "O" => Some(("O", ScancodeKey { scan: 0x18, extended: false })),
        "P" => Some(("P", ScancodeKey { scan: 0x19, extended: false })),
        "Q" => Some(("Q", ScancodeKey { scan: 0x10, extended: false })),
        "R" => Some(("R", ScancodeKey { scan: 0x13, extended: false })),
        "S" => Some(("S", ScancodeKey { scan: 0x1F, extended: false })),
        "T" => Some(("T", ScancodeKey { scan: 0x14, extended: false })),
        "U" => Some(("U", ScancodeKey { scan: 0x16, extended: false })),
        "V" => Some(("V", ScancodeKey { scan: 0x2F, extended: false })),
        "W" => Some(("W", ScancodeKey { scan: 0x11, extended: false })),
        "X" => Some(("X", ScancodeKey { scan: 0x2D, extended: false })),
        "Y" => Some(("Y", ScancodeKey { scan: 0x15, extended: false })),
        "Z" => Some(("Z", ScancodeKey { scan: 0x2C, extended: false })),
        "1" => Some(("1", ScancodeKey { scan: 0x02, extended: false })),
        "2" => Some(("2", ScancodeKey { scan: 0x03, extended: false })),
        "3" => Some(("3", ScancodeKey { scan: 0x04, extended: false })),
        "4" => Some(("4", ScancodeKey { scan: 0x05, extended: false })),
        "5" => Some(("5", ScancodeKey { scan: 0x06, extended: false })),
        "6" => Some(("6", ScancodeKey { scan: 0x07, extended: false })),
        "7" => Some(("7", ScancodeKey { scan: 0x08, extended: false })),
        "8" => Some(("8", ScancodeKey { scan: 0x09, extended: false })),
        "9" => Some(("9", ScancodeKey { scan: 0x0A, extended: false })),
        "0" => Some(("0", ScancodeKey { scan: 0x0B, extended: false })),
        "F1" => Some(("F1", ScancodeKey { scan: 0x3B, extended: false })),
        "F2" => Some(("F2", ScancodeKey { scan: 0x3C, extended: false })),
        "F3" => Some(("F3", ScancodeKey { scan: 0x3D, extended: false })),
        "F4" => Some(("F4", ScancodeKey { scan: 0x3E, extended: false })),
        "F5" => Some(("F5", ScancodeKey { scan: 0x3F, extended: false })),
        "F6" => Some(("F6", ScancodeKey { scan: 0x40, extended: false })),
        "F7" => Some(("F7", ScancodeKey { scan: 0x41, extended: false })),
        "F8" => Some(("F8", ScancodeKey { scan: 0x42, extended: false })),
        "F9" => Some(("F9", ScancodeKey { scan: 0x43, extended: false })),
        "F10" => Some(("F10", ScancodeKey { scan: 0x44, extended: false })),
        "F11" => Some(("F11", ScancodeKey { scan: 0x57, extended: false })),
        "F12" => Some(("F12", ScancodeKey { scan: 0x58, extended: false })),
        "F13" => Some(("F13", ScancodeKey { scan: 0x64, extended: false })),
        "F14" => Some(("F14", ScancodeKey { scan: 0x65, extended: false })),
        "F15" => Some(("F15", ScancodeKey { scan: 0x66, extended: false })),
        "F16" => Some(("F16", ScancodeKey { scan: 0x67, extended: false })),
        "F17" => Some(("F17", ScancodeKey { scan: 0x68, extended: false })),
        "F18" => Some(("F18", ScancodeKey { scan: 0x69, extended: false })),
        "F19" => Some(("F19", ScancodeKey { scan: 0x6A, extended: false })),
        "F20" => Some(("F20", ScancodeKey { scan: 0x6B, extended: false })),
        "F21" => Some(("F21", ScancodeKey { scan: 0x6C, extended: false })),
        "F22" => Some(("F22", ScancodeKey { scan: 0x6D, extended: false })),
        "F23" => Some(("F23", ScancodeKey { scan: 0x6E, extended: false })),
        "F24" => Some(("F24", ScancodeKey { scan: 0x76, extended: false })),
        "ESC" => Some(("ESC", ScancodeKey { scan: 0x01, extended: false })),
        "TAB" => Some(("TAB", ScancodeKey { scan: 0x0F, extended: false })),
        "ENTER" => Some(("ENTER", ScancodeKey { scan: 0x1C, extended: false })),
        "SPACE" => Some(("SPACE", ScancodeKey { scan: 0x39, extended: false })),
        "BACKSPACE" => Some(("BACKSPACE", ScancodeKey { scan: 0x0E, extended: false })),
        "DELETE" => Some(("DELETE", ScancodeKey { scan: 0x53, extended: true })),
        "INSERT" => Some(("INSERT", ScancodeKey { scan: 0x52, extended: true })),
        "HOME" => Some(("HOME", ScancodeKey { scan: 0x47, extended: true })),
        "END" => Some(("END", ScancodeKey { scan: 0x4F, extended: true })),
        "PGUP" => Some(("PGUP", ScancodeKey { scan: 0x49, extended: true })),
        "PGDN" => Some(("PGDN", ScancodeKey { scan: 0x51, extended: true })),
        "UP" => Some(("UP", ScancodeKey { scan: 0x48, extended: true })),
        "DOWN" => Some(("DOWN", ScancodeKey { scan: 0x50, extended: true })),
        "LEFT" => Some(("LEFT", ScancodeKey { scan: 0x4B, extended: true })),
        "RIGHT" => Some(("RIGHT", ScancodeKey { scan: 0x4D, extended: true })),
        "PERIOD" => Some(("PERIOD", ScancodeKey { scan: 0x34, extended: false })),
        "COMMA" => Some(("COMMA", ScancodeKey { scan: 0x33, extended: false })),
        "MINUS" => Some(("MINUS", ScancodeKey { scan: 0x0C, extended: false })),
        "EQUAL" => Some(("EQUAL", ScancodeKey { scan: 0x0D, extended: false })),
        "PRTSC" => Some(("PRTSC", ScancodeKey { scan: 0x37, extended: true })),
        _ => None,
    }
}

/// Validate an allowlisted hotkey combination and resolve its Set-1 hardware scan codes.
/// Explicitly rejects `Ctrl+Alt+Delete` and any modifier/key outside the safe allowlist.
pub fn validate_hotkey_combo(
    modifiers: &[String],
    key: &str,
) -> Result<(Vec<ScancodeKey>, ScancodeKey)> {
    let mut mod_keys = Vec::with_capacity(modifiers.len());
    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut seen = Vec::with_capacity(modifiers.len());

    for raw in modifiers {
        let Some((canon, sc)) = modifier_scancode(raw) else {
            bail!("unsupported hotkey modifier: '{}'", raw.trim());
        };
        if !seen.contains(&canon) {
            seen.push(canon);
            mod_keys.push(sc);
            if canon == "ctrl" {
                has_ctrl = true;
            } else if canon == "alt" {
                has_alt = true;
            }
        }
    }

    let Some((canon_key, key_sc)) = key_scancode(key) else {
        bail!("unsupported hotkey key: '{}'", key.trim());
    };

    if has_ctrl && has_alt && canon_key == "DELETE" {
        bail!("Ctrl+Alt+Delete is explicitly blocked");
    }

    Ok((mod_keys, key_sc))
}

/// Execute an allowlisted hotkey combination via Win32 `SendInput` using Set-1 hardware scan codes.
pub fn execute_hotkey_combo(modifiers: &[String], key: &str) -> Result<()> {
    let (mod_keys, key_sc) = validate_hotkey_combo(modifiers, key)?;
    #[cfg(windows)]
    {
        send_scancode_combo(&mod_keys, key_sc);
    }
    #[cfg(not(windows))]
    {
        let _ = (mod_keys, key_sc);
    }
    Ok(())
}

/// Execute a named preset macro (Windows shortcuts, media controls, or master volume/mute).
pub fn execute_preset_macro(preset: &str) {
    match preset.trim().to_ascii_lowercase().as_str() {
        "escape" => {
            let _ = execute_os_dock_action(DockAction::KeyEscape);
        }
        "snip" => {
            let _ = execute_os_dock_action(DockAction::ScreenSnip);
        }
        "task_view" => {
            let _ = execute_os_dock_action(DockAction::TaskView);
        }
        "emoji" => {
            let _ = execute_os_dock_action(DockAction::EmojiPicker);
        }
        "show_desktop" => {
            let _ = execute_os_dock_action(DockAction::ShowDesktop);
        }
        "lock_pc" => {
            let _ = execute_os_dock_action(DockAction::LockPc);
        }
        "media_play_pause" => {
            let _ = execute_os_dock_action(DockAction::MediaPlayPause);
        }
        "media_next" => {
            let _ = execute_os_dock_action(DockAction::MediaNext);
        }
        "media_prev" => {
            let _ = execute_os_dock_action(DockAction::MediaPrev);
        }
        "mute_pc" => {
            #[cfg(windows)]
            {
                use windows::Win32::UI::Input::KeyboardAndMouse::VK_VOLUME_MUTE;
                send_key_combo(&[VK_VOLUME_MUTE]);
            }
        }
        "vol_up" => {
            #[cfg(windows)]
            {
                if !adjust_windows_master_volume(0.06) {
                    use windows::Win32::UI::Input::KeyboardAndMouse::VK_VOLUME_UP;
                    for _ in 0..3 {
                        send_key_combo(&[VK_VOLUME_UP]);
                    }
                }
            }
        }
        "vol_down" => {
            #[cfg(windows)]
            {
                if !adjust_windows_master_volume(-0.06) {
                    use windows::Win32::UI::Input::KeyboardAndMouse::VK_VOLUME_DOWN;
                    for _ in 0..3 {
                        send_key_combo(&[VK_VOLUME_DOWN]);
                    }
                }
            }
        }
        other => {
            tracing::warn!("Unknown preset macro: '{other}'");
        }
    }
}

/// Launch a local Windows application/shortcut via `ShellExecuteW("open", path, None, None, SW_SHOWNORMAL)`.
/// Never passes arbitrary command-line arguments.
pub fn execute_app_launch(path: &str) -> Result<()> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        bail!("application path is empty");
    }
    if trimmed.contains('\0') {
        bail!("application path contains NUL byte");
    }

    #[cfg(windows)]
    {
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        let res = unsafe {
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = res.0 as isize;
        if code <= 32 {
            bail!("ShellExecuteW failed to launch application (code {code})");
        }
    }
    Ok(())
}

/// Open a native Win32 file picker (`GetOpenFileNameW`) for selecting an `.exe` or `.lnk` macro target.
/// Call from `tokio::task::spawn_blocking` so it never blocks the async runtime.
pub fn browse_macro_app() -> Option<String> {
    #[cfg(windows)]
    {
        use windows::core::{PCWSTR, PWSTR};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR,
            OFN_NODEREFERENCELINKS, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        };

        let filter: Vec<u16> = "Applications (*.exe;*.lnk)\0*.exe;*.lnk\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "Select Application for Dock Macro\0"
            .encode_utf16()
            .collect();
        let mut file_buf = vec![0u16; 4096];

        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: HWND::default(),
            lpstrFilter: PCWSTR(filter.as_ptr()),
            nFilterIndex: 1,
            lpstrFile: PWSTR(file_buf.as_mut_ptr()),
            nMaxFile: file_buf.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_FILEMUSTEXIST
                | OFN_PATHMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_HIDEREADONLY
                | OFN_EXPLORER
                | OFN_NODEREFERENCELINKS,
            ..Default::default()
        };

        let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
        if !ok {
            return None;
        }
        let nul_pos = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        let selected = String::from_utf16_lossy(&file_buf[..nul_pos])
            .trim()
            .to_string();
        if selected.is_empty() {
            None
        } else {
            Some(selected)
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Parse GitHub `/repos/walahow/NectAda/releases/latest` JSON payload into [`UpdateCheckResult`].
pub fn parse_github_release_json(current_version: &str, body_bytes: &[u8]) -> UpdateCheckResult {
    let cur = normalize_version_str(current_version);
    let parsed: serde_json::Value = match serde_json::from_slice(body_bytes) {
        Ok(v) => v,
        Err(err) => {
            return UpdateCheckResult {
                current_version: cur,
                latest_version: None,
                update_available: false,
                release_url: GITHUB_RELEASES_FALLBACK_URL.to_string(),
                release_notes_preview: None,
                error: Some(format!("Failed to parse GitHub release JSON: {err}")),
            };
        }
    };

    let tag_raw = parsed
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(normalize_version_str)
        .filter(|s| !s.is_empty());

    let release_url = parsed
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| s.starts_with("https://"))
        .unwrap_or(GITHUB_RELEASES_FALLBACK_URL)
        .to_string();

    let release_notes_preview = parsed
        .get("body")
        .and_then(|v| v.as_str())
        .and_then(|b| sanitize_preview_text(b, 280));

    let update_available = tag_raw
        .as_deref()
        .map(|lat| is_newer_version(&cur, lat))
        .unwrap_or(false);

    UpdateCheckResult {
        current_version: cur,
        latest_version: tag_raw,
        update_available,
        release_url,
        release_notes_preview,
        error: None,
    }
}

/// Query GitHub Releases API (`api.github.com/repos/walahow/NectAda/releases/latest`) via WinHTTP
/// with a 5-second timeout and zero external HTTP crate dependencies. Never panics.
pub fn check_github_latest_release(current_version: &str) -> UpdateCheckResult {
    let cur = normalize_version_str(current_version);
    let err_result = |msg: String| UpdateCheckResult {
        current_version: cur.clone(),
        latest_version: None,
        update_available: false,
        release_url: GITHUB_RELEASES_FALLBACK_URL.to_string(),
        release_notes_preview: None,
        error: Some(msg),
    };

    #[cfg(windows)]
    {
        match fetch_github_latest_release_winhttp(&cur) {
            Ok((200, bytes)) => parse_github_release_json(&cur, &bytes),
            Ok((404, _)) => err_result("No GitHub releases published yet (HTTP 404)".to_string()),
            Ok((status, _)) => err_result(format!("GitHub API returned HTTP {status}")),
            Err(err) => err_result(err),
        }
    }
    #[cfg(not(windows))]
    {
        err_result("Update check is only supported on Windows".to_string())
    }
}

#[cfg(windows)]
fn fetch_github_latest_release_winhttp(current_version: &str) -> std::result::Result<(u32, Vec<u8>), String> {
    use std::ffi::c_void;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const MAX_RESPONSE_BYTES: usize = 512 * 1024;

    struct WinHttpHandle(*mut c_void);
    impl Drop for WinHttpHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let user_agent: Vec<u16> = format!("NectAda/{current_version}\0")
        .encode_utf16()
        .collect();
    let mut session = unsafe {
        WinHttpOpen(
            PCWSTR(user_agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        session = unsafe {
            WinHttpOpen(
                PCWSTR(user_agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
    }
    if session.is_null() {
        return Err("WinHttpOpen failed".to_string());
    }
    let session = WinHttpHandle(session);

    unsafe {
        let _ = WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 5_000);
    }

    let connect = unsafe {
        WinHttpConnect(
            session.0,
            w!("api.github.com"),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    };
    if connect.is_null() {
        return Err("Failed to connect to api.github.com".to_string());
    }
    let connect = WinHttpHandle(connect);

    let request = unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            w!("/repos/walahow/NectAda/releases/latest"),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if request.is_null() {
        return Err("WinHttpOpenRequest failed".to_string());
    }
    let request = WinHttpHandle(request);

    let headers: Vec<u16> = "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28"
        .encode_utf16()
        .collect();
    unsafe {
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)
            .map_err(|e| format!("Network request failed: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("Failed to receive response from GitHub: {e}"))?;
    }

    let mut status_code: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast::<c_void>()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("Failed to read HTTP status code: {e}"))?;
    }

    if status_code != 200 {
        return Ok((status_code, Vec::new()));
    }

    let mut body = Vec::new();
    loop {
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| format!("Failed reading GitHub response size: {e}"))?;
        }
        if avail == 0 {
            break;
        }
        let remaining = MAX_RESPONSE_BYTES.saturating_sub(body.len());
        if remaining == 0 {
            break;
        }
        let to_read = (avail as usize).min(remaining).min(16 * 1024);
        let mut chunk = vec![0u8; to_read];
        let mut read: u32 = 0;
        unsafe {
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast::<c_void>(),
                to_read as u32,
                &mut read,
            )
            .map_err(|e| format!("Failed reading GitHub response body: {e}"))?;
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }

    Ok((status_code, body))
}

#[cfg(windows)]
fn ensure_com_mta() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    thread_local! {
        static COM_INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    COM_INIT.with(|init| {
        if !init.get() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            init.set(true);
        }
    });
}

#[cfg(windows)]
fn select_best_smtc_session(
    manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
) -> Option<windows::Media::Control::GlobalSystemMediaTransportControlsSession> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus;

    let mut paused_preferred = None;
    if let Ok(sessions) = manager.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(session) = sessions.GetAt(i) else {
                continue;
            };
            let status = session
                .GetPlaybackInfo()
                .ok()
                .and_then(|info| info.PlaybackStatus().ok());
            if status == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing) {
                return Some(session);
            }
            if paused_preferred.is_none()
                && status == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused)
            {
                paused_preferred = Some(session);
            }
        }
    }

    manager.GetCurrentSession().ok().or(paused_preferred)
}

#[cfg(windows)]
fn create_wic_factory() -> Option<windows::Win32::Graphics::Imaging::IWICImagingFactory> {
    use windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

    ensure_com_mta();
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

#[cfg(windows)]
fn encode_wic_source_once(
    factory: &windows::Win32::Graphics::Imaging::IWICImagingFactory,
    source: &windows::Win32::Graphics::Imaging::IWICBitmapSource,
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    quality: f32,
) -> Option<Vec<u8>> {
    use windows::core::{Interface, PWSTR, VARIANT};
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Imaging::{
        GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR, IWICBitmapSource,
        WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant,
        WICBitmapPaletteTypeMedianCut,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
    };
    use windows::Win32::System::Com::{STREAM_SEEK_CUR, STREAM_SEEK_SET};

    const MAX_ENCODED_STREAM_BYTES: usize = 4 * 1024 * 1024;

    unsafe {
        let scaled: IWICBitmapSource = if dst_w < src_w || dst_h < src_h {
            let scaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(source, dst_w, dst_h, WICBitmapInterpolationModeFant)
                .ok()?;
            scaler.cast().ok()?
        } else {
            source.clone()
        };

        // Convert to 24bpp BGR for universal JPEG compatibility (handles 32bpp RGBA/BGRA,
        // indexed PNG/BMP palettes, grayscale, etc.), falling back to `scaled` if conversion fails.
        let write_source: IWICBitmapSource = factory
            .CreateFormatConverter()
            .ok()
            .and_then(|conv| {
                conv.Initialize(
                    &scaled,
                    &GUID_WICPixelFormat24bppBGR,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeMedianCut,
                )
                .ok()?;
                conv.cast().ok()
            })
            .unwrap_or(scaled);

        // `fDeleteOnRelease = true` frees the backing HGLOBAL automatically when `mem_stream` drops.
        let mem_stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .ok()?;
        encoder
            .Initialize(&mem_stream, WICBitmapEncoderNoCache)
            .ok()?;

        let mut frame_encode = None;
        let mut prop_bag: Option<IPropertyBag2> = None;
        encoder
            .CreateNewFrame(&mut frame_encode, &mut prop_bag)
            .ok()?;
        let frame_encode = frame_encode?;

        let bag_for_init = if let Some(ref bag) = prop_bag {
            let mut prop_name: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let prop = PROPBAG2 {
                pstrName: PWSTR(prop_name.as_mut_ptr()),
                ..Default::default()
            };
            let var = VARIANT::from(quality.clamp(0.1, 1.0));
            if bag.Write(1, &prop, &var).is_ok() {
                Some(bag)
            } else {
                None
            }
        } else {
            None
        };
        frame_encode.Initialize(bag_for_init).ok()?;
        frame_encode.SetSize(dst_w, dst_h).ok()?;

        let mut pixel_fmt = GUID_WICPixelFormat24bppBGR;
        let _ = frame_encode.SetPixelFormat(&mut pixel_fmt);
        frame_encode
            .WriteSource(&write_source, std::ptr::null())
            .ok()?;
        frame_encode.Commit().ok()?;
        encoder.Commit().ok()?;

        let mut end_pos = 0u64;
        mem_stream
            .Seek(0, STREAM_SEEK_CUR, Some(&mut end_pos))
            .ok()?;
        let exact_len = usize::try_from(end_pos).ok()?;
        if exact_len == 0 || exact_len > MAX_ENCODED_STREAM_BYTES {
            return None;
        }
        mem_stream.Seek(0, STREAM_SEEK_SET, None).ok()?;

        let mut jpeg = vec![0u8; exact_len];
        let mut total_read = 0usize;
        while total_read < exact_len {
            let mut read_now = 0u32;
            let hr = mem_stream.Read(
                jpeg[total_read..].as_mut_ptr().cast(),
                (exact_len - total_read) as u32,
                Some(&mut read_now),
            );
            if hr.is_err() || read_now == 0 {
                break;
            }
            total_read += read_now as usize;
        }
        jpeg.truncate(total_read);
        if jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8 {
            Some(jpeg)
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn encode_wic_source_to_jpeg_b64(
    factory: &windows::Win32::Graphics::Imaging::IWICImagingFactory,
    source: &windows::Win32::Graphics::Imaging::IWICBitmapSource,
    max_w: u32,
    max_h: u32,
    max_jpeg_bytes: usize,
) -> Option<String> {
    use base64::Engine as _;

    if max_w == 0 || max_h == 0 || max_jpeg_bytes == 0 {
        return None;
    }
    let mut src_w = 0u32;
    let mut src_h = 0u32;
    unsafe {
        source.GetSize(&mut src_w, &mut src_h).ok()?;
    }
    let (base_w, base_h) = fit_dimensions(src_w, src_h, max_w, max_h);
    if base_w == 0 || base_h == 0 {
        return None;
    }

    let attempts = [
        (base_w, base_h, 0.78f32),
        ((base_w / 2).max(1), (base_h / 2).max(1), 0.72f32),
        ((base_w / 4).max(1), (base_h / 4).max(1), 0.62f32),
    ];

    for (idx, &(w, h, quality)) in attempts.iter().enumerate() {
        if idx > 0 && w == attempts[idx - 1].0 && h == attempts[idx - 1].1 {
            // Still try lower quality if dimensions hit 1x1, skip only exact duplicate.
            if (quality - attempts[idx - 1].2).abs() < f32::EPSILON {
                continue;
            }
        }
        if let Some(jpeg) = encode_wic_source_once(factory, source, src_w, src_h, w, h, quality) {
            if jpeg.len() <= max_jpeg_bytes {
                return Some(base64::engine::general_purpose::STANDARD.encode(jpeg));
            }
        }
    }
    None
}

#[cfg(windows)]
fn encode_image_bytes_to_jpeg_b64_windows(
    raw: &[u8],
    max_w: u32,
    max_h: u32,
    max_jpeg_bytes: usize,
) -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Imaging::{IWICBitmapSource, WICDecodeMetadataCacheOnLoad};

    if raw.is_empty() || raw.len() > u32::MAX as usize {
        return None;
    }
    let factory = create_wic_factory()?;
    unsafe {
        let wic_stream = factory.CreateStream().ok()?;
        wic_stream.InitializeFromMemory(raw).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&wic_stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let source: IWICBitmapSource = frame.cast().ok()?;
        encode_wic_source_to_jpeg_b64(&factory, &source, max_w, max_h, max_jpeg_bytes)
    }
}

#[cfg(windows)]
fn encode_hbitmap_to_jpeg_b64(
    hbitmap: windows::Win32::Graphics::Gdi::HBITMAP,
    max_w: u32,
    max_h: u32,
    max_jpeg_bytes: usize,
) -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Gdi::HPALETTE;
    use windows::Win32::Graphics::Imaging::{IWICBitmapSource, WICBitmapIgnoreAlpha};

    if hbitmap.0.is_null() {
        return None;
    }
    let factory = create_wic_factory()?;
    unsafe {
        let bitmap = factory
            .CreateBitmapFromHBITMAP(hbitmap, HPALETTE::default(), WICBitmapIgnoreAlpha)
            .ok()?;
        let source: IWICBitmapSource = bitmap.cast().ok()?;
        encode_wic_source_to_jpeg_b64(&factory, &source, max_w, max_h, max_jpeg_bytes)
    }
}

#[cfg(windows)]
fn read_smtc_thumbnail_jpeg_b64(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    use windows::core::Interface;
    use windows::Storage::Streams::{DataReader, IInputStream};

    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_SMTC_THUMBNAIL_RAW_BYTES {
        let _ = stream.Close();
        return None;
    }
    let _ = stream.Seek(0);
    let size_u32 = u32::try_from(size).ok()?;
    let input_stream: IInputStream = stream.cast().ok()?;
    let reader = DataReader::CreateDataReader(&input_stream).ok()?;

    let mut buf = Vec::with_capacity(size_u32 as usize);
    let mut remaining = size_u32;
    while remaining > 0 {
        let chunk_req = remaining.min(256 * 1024);
        let loaded = match reader.LoadAsync(chunk_req).ok().and_then(|op| op.get().ok()) {
            Some(n) if n > 0 => n,
            _ => break,
        };
        let start = buf.len();
        buf.resize(start + loaded as usize, 0);
        if reader.ReadBytes(&mut buf[start..]).is_err() {
            buf.truncate(start);
            break;
        }
        remaining = remaining.saturating_sub(loaded);
    }
    let _ = reader.Close();
    let _ = stream.Close();

    if buf.is_empty() {
        return None;
    }
    encode_image_bytes_to_jpeg_b64(
        &buf,
        SMTC_THUMB_MAX_W,
        SMTC_THUMB_MAX_H,
        SMTC_THUMB_MAX_JPEG_BYTES,
    )
}

#[cfg(windows)]
fn read_smtc_snapshot_windows(watcher: Option<&mut MediaWatcher>) -> Option<MediaSnapshot> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    ensure_com_mta();
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .get()
        .ok()?;
    let session = select_best_smtc_session(&manager)?;

    let aumid = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let playing = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|info| info.PlaybackStatus().ok())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let props = session
        .TryGetMediaPropertiesAsync()
        .ok()
        .and_then(|op| op.get().ok());
    let (raw_title, raw_artist) = props
        .as_ref()
        .map(|p| {
            let title = p.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
            let artist = p.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();
            (title, artist)
        })
        .unwrap_or_default();

    let (source, title) = normalize_media_source_and_title(&aumid, &raw_title);
    let artist = sanitize_preview_text(&raw_artist, MAX_MEDIA_TEXT_CHARS);

    let track_key = (source.clone(), title.clone(), artist.clone());
    let fetch_thumb = || props.as_ref().and_then(read_smtc_thumbnail_jpeg_b64);
    let thumbnail_b64 = match watcher {
        Some(w) => w.resolve_thumbnail_with(track_key, fetch_thumb),
        None => fetch_thumb(),
    };

    Some(MediaSnapshot {
        source,
        title,
        artist,
        playing,
        thumbnail_b64,
    })
}

#[cfg(windows)]
enum SmtcCommandOutcome {
    Handled,
    /// SMTC session exists, but the requested control is disabled on this media source
    /// (common on standalone YouTube tabs where `IsNextEnabled` / `IsPreviousEnabled` is false).
    ControlDisabled {
        can_seek_start: bool,
        position_secs: i64,
    },
    NoSession,
}

#[cfg(windows)]
fn is_foreground_youtube_window() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len <= 0 {
            return false;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
        title.contains("youtube")
    }
}

#[cfg(windows)]
fn try_smtc_media_command(action: DockAction) -> SmtcCommandOutcome {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;

    ensure_com_mta();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return SmtcCommandOutcome::NoSession;
    };
    let Ok(manager) = op.get() else {
        return SmtcCommandOutcome::NoSession;
    };
    let Some(session) = select_best_smtc_session(&manager) else {
        return SmtcCommandOutcome::NoSession;
    };

    let controls = session.GetPlaybackInfo().ok().and_then(|p| p.Controls().ok());
    let can_seek_start = controls
        .as_ref()
        .and_then(|c| c.IsPlaybackPositionEnabled().ok())
        .unwrap_or(false);
    // WinRT TimeSpan.Duration is in 100-nanosecond ticks (10_000_000 ticks = 1 second).
    let position_secs = session
        .GetTimelineProperties()
        .ok()
        .and_then(|t| t.Position().ok())
        .map(|ts| ts.Duration / 10_000_000)
        .unwrap_or(0);

    match action {
        DockAction::MediaPlayPause => {
            let ok = session
                .TryTogglePlayPauseAsync()
                .and_then(|o| o.get())
                .unwrap_or(false);
            if ok {
                SmtcCommandOutcome::Handled
            } else {
                SmtcCommandOutcome::ControlDisabled {
                    can_seek_start,
                    position_secs,
                }
            }
        }
        DockAction::MediaNext => {
            let enabled = controls
                .as_ref()
                .and_then(|c| c.IsNextEnabled().ok())
                .unwrap_or(false);
            if enabled
                && session
                    .TrySkipNextAsync()
                    .and_then(|o| o.get())
                    .unwrap_or(false)
            {
                return SmtcCommandOutcome::Handled;
            }
            SmtcCommandOutcome::ControlDisabled {
                can_seek_start,
                position_secs,
            }
        }
        DockAction::MediaPrev => {
            let enabled = controls
                .as_ref()
                .and_then(|c| c.IsPreviousEnabled().ok())
                .unwrap_or(false);
            if enabled
                && session
                    .TrySkipPreviousAsync()
                    .and_then(|o| o.get())
                    .unwrap_or(false)
            {
                return SmtcCommandOutcome::Handled;
            }
            SmtcCommandOutcome::ControlDisabled {
                can_seek_start,
                position_secs,
            }
        }
        _ => SmtcCommandOutcome::NoSession,
    }
}

#[cfg(windows)]
fn try_smtc_seek_to_start() -> bool {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;

    ensure_com_mta();
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(manager) = op.get() else {
        return false;
    };
    let Some(session) = select_best_smtc_session(&manager) else {
        return false;
    };
    session
        .TryChangePlaybackPositionAsync(0)
        .and_then(|o| o.get())
        .unwrap_or(false)
}

#[cfg(windows)]
fn execute_os_dock_action_windows(action: DockAction) {
    use tracing::debug;
    use windows::Win32::System::Shutdown::LockWorkStation;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_D, VK_ESCAPE, VK_LSHIFT, VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
        VK_MEDIA_PREV_TRACK, VK_N, VK_OEM_PERIOD, VK_P, VK_S, VK_TAB, VK_V,
    };

    match action {
        DockAction::MediaPlayPause => {
            if !matches!(try_smtc_media_command(action), SmtcCommandOutcome::Handled) {
                debug!("SMTC play/pause unavailable; falling back to VK_MEDIA_PLAY_PAUSE");
                send_key_combo(&[VK_MEDIA_PLAY_PAUSE]);
            }
        }
        DockAction::MediaPrev => match try_smtc_media_command(action) {
            SmtcCommandOutcome::Handled => {}
            SmtcCommandOutcome::ControlDisabled {
                can_seek_start,
                position_secs,
            } => {
                // Standalone YouTube tabs leave SMTC IsPreviousEnabled = false:
                // past 4s, restart video at 0:00 (works even in background); otherwise try YouTube Shift+P.
                if can_seek_start && position_secs > 4 && try_smtc_seek_to_start() {
                    debug!("SMTC prev disabled; restarted playback at 0:00");
                } else if is_foreground_youtube_window() {
                    debug!("SMTC prev disabled on foreground YouTube; sending Shift+P");
                    send_key_combo(&[VK_LSHIFT, VK_P]);
                } else if can_seek_start && try_smtc_seek_to_start() {
                    debug!("SMTC prev disabled; sought playback to 0:00");
                } else {
                    send_key_combo(&[VK_MEDIA_PREV_TRACK]);
                }
            }
            SmtcCommandOutcome::NoSession => {
                send_key_combo(&[VK_MEDIA_PREV_TRACK]);
            }
        },
        DockAction::MediaNext => match try_smtc_media_command(action) {
            SmtcCommandOutcome::Handled => {}
            SmtcCommandOutcome::ControlDisabled { .. } => {
                // Standalone YouTube videos often disable SMTC IsNextEnabled; Shift+N is YouTube's native Next Video key.
                if is_foreground_youtube_window() {
                    debug!("SMTC next disabled on foreground YouTube; sending Shift+N");
                    send_key_combo(&[VK_LSHIFT, VK_N]);
                } else {
                    send_key_combo(&[VK_MEDIA_NEXT_TRACK]);
                }
            }
            SmtcCommandOutcome::NoSession => {
                send_key_combo(&[VK_MEDIA_NEXT_TRACK]);
            }
        },
        DockAction::KeyEscape => send_key_combo(&[VK_ESCAPE]),
        DockAction::ScreenSnip => send_key_combo(&[VK_LWIN, VK_LSHIFT, VK_S]),
        DockAction::TaskView => send_key_combo(&[VK_LWIN, VK_TAB]),
        DockAction::EmojiPicker => send_key_combo(&[VK_LWIN, VK_OEM_PERIOD]),
        DockAction::ClipboardHistory => send_key_combo(&[VK_LWIN, VK_V]),
        DockAction::ShowDesktop => send_key_combo(&[VK_LWIN, VK_D]),
        DockAction::LockPc => unsafe {
            let _ = LockWorkStation();
        },
        DockAction::Hd2ReinforceWasd => {
            execute_hd2_stratagem(&HD2_REINFORCE_SEQ, false);
        }
        DockAction::Hd2ReinforceArrows => {
            execute_hd2_stratagem(&HD2_REINFORCE_SEQ, true);
        }
        DockAction::Hd2HellbombWasd => {
            execute_hd2_stratagem(&HD2_HELLBOMB_SEQ, false);
        }
        DockAction::Hd2HellbombArrows => {
            execute_hd2_stratagem(&HD2_HELLBOMB_SEQ, true);
        }
        DockAction::Hd2BuzzardNapalmWasd => {
            execute_hd2_stratagem(&HD2_BUZZARD_NAPALM_SEQ, false);
        }
        DockAction::Hd2BuzzardNapalmArrows => {
            execute_hd2_stratagem(&HD2_BUZZARD_NAPALM_SEQ, true);
        }
        DockAction::Hd2BuzzardMiniNukeWasd => {
            execute_hd2_stratagem(&HD2_BUZZARD_MININUKE_SEQ, false);
        }
        DockAction::Hd2BuzzardMiniNukeArrows => {
            execute_hd2_stratagem(&HD2_BUZZARD_MININUKE_SEQ, true);
        }
        _ => {}
    }
}

#[cfg(windows)]
fn make_scancode_input(
    key: ScancodeKey,
    key_up: bool,
) -> windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
        KEYEVENTF_SCANCODE, VIRTUAL_KEY,
    };

    let mut flags = KEYEVENTF_SCANCODE;
    if key.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }

    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: key.scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(windows)]
fn send_scancode_key(key: ScancodeKey, key_up: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

    let input = make_scancode_input(key, key_up);
    unsafe {
        let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn send_scancode_combo(modifiers: &[ScancodeKey], key: ScancodeKey) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

    let mut inputs = Vec::with_capacity(modifiers.len() * 2 + 2);
    for &m in modifiers {
        inputs.push(make_scancode_input(m, false));
    }
    inputs.push(make_scancode_input(key, false));
    inputs.push(make_scancode_input(key, true));
    for &m in modifiers.iter().rev() {
        inputs.push(make_scancode_input(m, true));
    }
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
fn adjust_windows_master_volume(delta_scalar: f32) -> bool {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

    ensure_com_mta();
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(vol): windows::core::Result<IAudioEndpointVolume> =
            device.Activate(CLSCTX_ALL, None)
        else {
            return false;
        };
        let Ok(cur) = vol.GetMasterVolumeLevelScalar() else {
            return false;
        };
        let next = (cur + delta_scalar).clamp(0.0, 1.0);
        if delta_scalar > 0.0 {
            let _ = vol.SetMute(false, std::ptr::null());
        }
        vol.SetMasterVolumeLevelScalar(next, std::ptr::null()).is_ok()
    }
}

/// Standard Win32 `SendInput` (hardware scan codes + variable human-paced per-key delays).
/// The user holds the stratagem menu key (`Left Ctrl`) manually on their keyboard; NectAda only
/// pulses the directional inputs (`WASD` or `Arrow Keys`) with randomized hold (38–62 ms) and
/// inter-key gap (32–58 ms) timings.
#[cfg(windows)]
fn execute_hd2_stratagem(sequence: &[StratagemDir], use_arrows: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    static IN_FLIGHT: AtomicBool = AtomicBool::new(false);
    if IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    struct InFlightGuard;
    impl Drop for InFlightGuard {
        fn drop(&mut self) {
            IN_FLIGHT.store(false, Ordering::Release);
        }
    }
    let _in_flight = InFlightGuard;

    for (idx, &dir) in sequence.iter().enumerate() {
        let key = stratagem_dir_scancode(dir, use_arrows);
        send_scancode_key(key, false);
        std::thread::sleep(Duration::from_millis(jitter_ms(38, 62, (idx as u64) * 2)));
        send_scancode_key(key, true);
        if idx + 1 < sequence.len() {
            std::thread::sleep(Duration::from_millis(jitter_ms(
                32,
                58,
                (idx as u64) * 2 + 1,
            )));
        }
    }
}

#[cfg(windows)]
fn send_key_combo(keys: &[windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_LWIN,
        VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_RWIN,
    };

    if keys.is_empty() {
        return;
    }

    let is_extended = |vk: VIRTUAL_KEY| -> bool {
        matches!(
            vk,
            VK_LWIN | VK_RWIN | VK_MEDIA_NEXT_TRACK | VK_MEDIA_PREV_TRACK | VK_MEDIA_PLAY_PAUSE
        )
    };

    let make_input = |vk: VIRTUAL_KEY, key_up: bool| -> INPUT {
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if key_up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    };

    let mut inputs = Vec::with_capacity(keys.len() * 2);
    for &vk in keys {
        inputs.push(make_input(vk, false));
    }
    for &vk in keys.iter().rev() {
        inputs.push(make_input(vk, true));
    }

    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(windows)]
struct ClipboardGuard;

#[cfg(windows)]
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        use windows::Win32::System::DataExchange::CloseClipboard;
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

#[cfg(windows)]
struct GlobalLockGuard {
    hglobal: windows::Win32::Foundation::HGLOBAL,
    ptr: *const u8,
}

#[cfg(windows)]
impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = windows::Win32::System::Memory::GlobalUnlock(self.hglobal);
            }
        }
    }
}

#[cfg(windows)]
fn read_windows_clipboard_once() -> Option<ClipboardSnapshot> {
    use std::sync::OnceLock;
    use windows::core::w;
    use windows::Win32::Foundation::{HGLOBAL, HWND};
    use windows::Win32::Graphics::Gdi::HBITMAP;
    use windows::Win32::System::DataExchange::{
        GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    const CF_BITMAP: u32 = 2;
    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;

    static FMT_EXCLUDE_MONITOR: OnceLock<u32> = OnceLock::new();
    static FMT_CAN_INCLUDE_HISTORY: OnceLock<u32> = OnceLock::new();
    static FMT_PNG: OnceLock<u32> = OnceLock::new();

    let fmt_exclude = *FMT_EXCLUDE_MONITOR.get_or_init(|| unsafe {
        RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))
    });
    let fmt_can_history = *FMT_CAN_INCLUDE_HISTORY.get_or_init(|| unsafe {
        RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"))
    });
    let fmt_png = *FMT_PNG.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("PNG")) });

    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let guard = ClipboardGuard;

        // Honor password-manager privacy markers (Bitwarden, 1Password, KeePass, Windows Hello).
        if fmt_exclude != 0 && IsClipboardFormatAvailable(fmt_exclude).is_ok() {
            return Some(ClipboardSnapshot {
                kind: ClipboardKind::Protected,
                preview: Some("PROTECTED SECRET".to_string()),
                image_b64: None,
            });
        }
        if fmt_can_history != 0 && IsClipboardFormatAvailable(fmt_can_history).is_ok() {
            if let Ok(handle) = GetClipboardData(fmt_can_history) {
                let hglobal = HGLOBAL(handle.0);
                let byte_len = GlobalSize(hglobal);
                if byte_len >= std::mem::size_of::<u32>() {
                    let ptr = GlobalLock(hglobal) as *const u8;
                    if !ptr.is_null() {
                        let _lock = GlobalLockGuard { hglobal, ptr };
                        let allow = *(ptr as *const u32);
                        if allow == 0 {
                            return Some(ClipboardSnapshot {
                                kind: ClipboardKind::Protected,
                                preview: Some("PROTECTED SECRET".to_string()),
                                image_b64: None,
                            });
                        }
                    }
                }
            }
        }

        // 1. Unicode text
        if IsClipboardFormatAvailable(CF_UNICODETEXT).is_ok() {
            if let Ok(handle) = GetClipboardData(CF_UNICODETEXT) {
                let hglobal = HGLOBAL(handle.0);
                let byte_len = GlobalSize(hglobal);
                let ptr = GlobalLock(hglobal) as *const u8;
                if !ptr.is_null() {
                    let text = {
                        let _lock = GlobalLockGuard { hglobal, ptr };
                        let max_u16 = (byte_len / 2).min(512);
                        let slice = std::slice::from_raw_parts(ptr as *const u16, max_u16);
                        let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                        String::from_utf16_lossy(&slice[..nul_pos])
                    };
                    if let Some(preview) = sanitize_preview_text(&text, MAX_CLIPBOARD_PREVIEW_CHARS)
                    {
                        return Some(ClipboardSnapshot {
                            kind: ClipboardKind::Text,
                            preview: Some(preview),
                            image_b64: None,
                        });
                    }
                }
            }
        }

        // 2. Copied files
        if IsClipboardFormatAvailable(CF_HDROP).is_ok() {
            let count = GetClipboardData(CF_HDROP)
                .ok()
                .map(|h| DragQueryFileW(HDROP(h.0), 0xFFFF_FFFF, None))
                .unwrap_or(0);
            let label = if count == 1 {
                "1 FILE COPIED".to_string()
            } else if count > 1 {
                format!("{count} FILES COPIED")
            } else {
                "FILES COPIED".to_string()
            };
            return Some(ClipboardSnapshot {
                kind: ClipboardKind::Files,
                preview: Some(label),
                image_b64: None,
            });
        }

        // 3. Copied image: prefer registered "PNG" format -> CF_BITMAP -> CF_DIB fallback.
        let has_png = fmt_png != 0 && IsClipboardFormatAvailable(fmt_png).is_ok();
        let has_bitmap = IsClipboardFormatAvailable(CF_BITMAP).is_ok();
        let has_dib = IsClipboardFormatAvailable(CF_DIB).is_ok();
        if has_png || has_bitmap || has_dib {
            let mut png_bytes: Option<Vec<u8>> = None;
            if has_png {
                if let Ok(handle) = GetClipboardData(fmt_png) {
                    let hglobal = HGLOBAL(handle.0);
                    let byte_len = GlobalSize(hglobal);
                    if byte_len > 0 && byte_len <= MAX_CLIPBOARD_PNG_BYTES {
                        let ptr = GlobalLock(hglobal) as *const u8;
                        if !ptr.is_null() {
                            let _lock = GlobalLockGuard { hglobal, ptr };
                            png_bytes = Some(std::slice::from_raw_parts(ptr, byte_len).to_vec());
                        }
                    }
                }
            }

            let mut image_b64 = png_bytes.as_deref().and_then(|bytes| {
                encode_image_bytes_to_jpeg_b64(
                    bytes,
                    CLIPBOARD_IMG_MAX_W,
                    CLIPBOARD_IMG_MAX_H,
                    CLIPBOARD_IMG_MAX_JPEG_BYTES,
                )
            });

            if image_b64.is_none() && has_bitmap {
                if let Ok(handle) = GetClipboardData(CF_BITMAP) {
                    let hbitmap = HBITMAP(handle.0);
                    if !hbitmap.0.is_null() {
                        // Never DeleteObject: clipboard owns CF_BITMAP handles.
                        image_b64 = encode_hbitmap_to_jpeg_b64(
                            hbitmap,
                            CLIPBOARD_IMG_MAX_W,
                            CLIPBOARD_IMG_MAX_H,
                            CLIPBOARD_IMG_MAX_JPEG_BYTES,
                        );
                    }
                }
            }

            let mut dib_bytes: Option<Vec<u8>> = None;
            if image_b64.is_none() && has_dib {
                if let Ok(handle) = GetClipboardData(CF_DIB) {
                    let hglobal = HGLOBAL(handle.0);
                    let byte_len = GlobalSize(hglobal);
                    if byte_len >= 12 && byte_len <= MAX_CLIPBOARD_DIB_BYTES {
                        let ptr = GlobalLock(hglobal) as *const u8;
                        if !ptr.is_null() {
                            let _lock = GlobalLockGuard { hglobal, ptr };
                            dib_bytes = Some(std::slice::from_raw_parts(ptr, byte_len).to_vec());
                        }
                    }
                }
            }

            // Release the Windows clipboard lock before any fallback DIB -> BMP -> JPEG encode.
            drop(guard);

            if image_b64.is_none() {
                if let Some(dib) = dib_bytes.as_deref() {
                    if let Some(bmp) = build_bmp_from_cf_dib(dib) {
                        image_b64 = encode_image_bytes_to_jpeg_b64(
                            &bmp,
                            CLIPBOARD_IMG_MAX_W,
                            CLIPBOARD_IMG_MAX_H,
                            CLIPBOARD_IMG_MAX_JPEG_BYTES,
                        );
                    }
                }
            }

            return Some(ClipboardSnapshot {
                kind: ClipboardKind::Image,
                preview: Some("IMAGE COPIED".to_string()),
                image_b64,
            });
        }

        Some(ClipboardSnapshot::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_preview_collapses_whitespace_and_truncates() {
        assert_eq!(sanitize_preview_text("   \n\t  ", 20), None);
        assert_eq!(
            sanitize_preview_text("hello\r\n   world\t!", 20),
            Some("hello world !".to_string())
        );
        assert_eq!(
            sanitize_preview_text("abcdefghij", 5),
            Some("abcde…".to_string())
        );
    }

    #[test]
    fn normalize_media_detects_spotify_youtube_and_yt_music() {
        let (src, title) = normalize_media_source_and_title("Spotify.exe", "Midnight City");
        assert_eq!(src.as_deref(), Some("SPOTIFY"));
        assert_eq!(title.as_deref(), Some("Midnight City"));

        let (src, title) = normalize_media_source_and_title(
            "chrome.exe",
            "Lofi Hip Hop Radio - YouTube",
        );
        assert_eq!(src.as_deref(), Some("YOUTUBE"));
        assert_eq!(title.as_deref(), Some("Lofi Hip Hop Radio"));

        let (src, title) = normalize_media_source_and_title(
            "msedge.exe",
            "Daft Punk - Instant Crush - YouTube Music",
        );
        assert_eq!(src.as_deref(), Some("YT MUSIC"));
        assert_eq!(title.as_deref(), Some("Daft Punk - Instant Crush"));

        let (src, title) = normalize_media_source_and_title(
            "Chrome._crx_cinhimbnkkaeohfgghhklpknlkffjgod",
            "Nightcall",
        );
        assert_eq!(src.as_deref(), Some("YT MUSIC"));
        assert_eq!(title.as_deref(), Some("Nightcall"));
    }

    #[test]
    fn hd2_reinforce_sequence_maps_to_expected_wasd_and_extended_arrow_scancodes() {
        let wasd: Vec<ScancodeKey> = HD2_REINFORCE_SEQ
            .iter()
            .map(|&d| stratagem_dir_scancode(d, false))
            .collect();
        assert_eq!(
            wasd,
            vec![
                ScancodeKey { scan: 0x11, extended: false }, // W (Up)
                ScancodeKey { scan: 0x1F, extended: false }, // S (Down)
                ScancodeKey { scan: 0x20, extended: false }, // D (Right)
                ScancodeKey { scan: 0x1E, extended: false }, // A (Left)
                ScancodeKey { scan: 0x11, extended: false }, // W (Up)
            ]
        );

        let arrows: Vec<ScancodeKey> = HD2_REINFORCE_SEQ
            .iter()
            .map(|&d| stratagem_dir_scancode(d, true))
            .collect();
        assert_eq!(
            arrows,
            vec![
                ScancodeKey { scan: 0x48, extended: true }, // Up
                ScancodeKey { scan: 0x50, extended: true }, // Down
                ScancodeKey { scan: 0x4D, extended: true }, // Right
                ScancodeKey { scan: 0x4B, extended: true }, // Left
                ScancodeKey { scan: 0x48, extended: true }, // Up
            ]
        );
    }

    #[test]
    fn jitter_ms_stays_within_bounds() {
        for i in 0..64u64 {
            let v = jitter_ms(38, 62, i);
            assert!((38..=62).contains(&v), "out of range: {v}");
        }
        assert_eq!(jitter_ms(45, 45, 1), 45);
    }

    #[test]
    fn hd2_hellbomb_napalm_and_mininuke_sequences_are_exact() {
        use StratagemDir::*;
        assert_eq!(
            HD2_HELLBOMB_SEQ,
            [Down, Up, Left, Down, Up, Right, Down, Up]
        );
        assert_eq!(
            HD2_BUZZARD_NAPALM_SEQ,
            [Up, Left, Left, Right, Down, Down]
        );
        assert_eq!(
            HD2_BUZZARD_MININUKE_SEQ,
            [Up, Left, Down, Down, Up, Up]
        );
    }

    #[test]
    fn execute_hotkey_combo_rejects_ctrl_alt_delete_and_unknown_keys() {
        let cad = execute_hotkey_combo(&["ctrl".to_string(), "alt".to_string()], "DELETE");
        assert!(cad.is_err(), "Ctrl+Alt+Delete must be rejected");

        let cad_case = execute_hotkey_combo(&["ALT".to_string(), "Ctrl".to_string()], "delete");
        assert!(cad_case.is_err(), "Case-insensitive Ctrl+Alt+Delete must be rejected");

        assert!(
            execute_hotkey_combo(&["ctrl".to_string()], "UNKNOWN_KEY").is_err(),
            "Unknown key must be rejected"
        );
        assert!(
            execute_hotkey_combo(&[], "").is_err(),
            "Empty key must be rejected"
        );
        assert!(
            execute_hotkey_combo(&["hyper".to_string()], "A").is_err(),
            "Unknown modifier must be rejected"
        );

        // Valid allowlisted combos pass validation with proper extended flags.
        let (mods, key) = validate_hotkey_combo(
            &["win".to_string(), "shift".to_string(), "SHIFT".to_string()],
            "prtsc",
        )
        .expect("valid hotkey");
        assert_eq!(
            mods,
            vec![
                ScancodeKey { scan: 0x5B, extended: true },
                ScancodeKey { scan: 0x2A, extended: false },
            ]
        );
        assert_eq!(key, ScancodeKey { scan: 0x37, extended: true });

        let (mods2, key2) =
            validate_hotkey_combo(&["ctrl".to_string()], "F24").expect("F24 allowed");
        assert_eq!(mods2.len(), 1);
        assert_eq!(key2, ScancodeKey { scan: 0x76, extended: false });
    }

    #[test]
    fn semver_parsing_and_github_release_json_comparison() {
        assert_eq!(normalize_version_str("  v0.2.0 "), "0.2.0");
        assert_eq!(normalize_version_str("V1.4.2"), "1.4.2");
        assert_eq!(parse_semver_tuple("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver_tuple("0.2.0-beta.1"), Some((0, 2, 0)));
        assert_eq!(parse_semver_tuple("invalid"), None);

        assert!(is_newer_version("0.2.0", "v0.2.1"));
        assert!(is_newer_version("0.2.0", "1.0.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.1", "0.2.0"));

        let body = br####"{
            "tag_name": "v0.3.0",
            "html_url": "https://github.com/walahow/NectAda/releases/tag/v0.3.0",
            "body": "### What's New\r\n- Custom Dock Macros\n- Diagnostics"
        }"####;
        let res = parse_github_release_json("0.2.0", body);
        assert_eq!(res.current_version, "0.2.0");
        assert_eq!(res.latest_version.as_deref(), Some("0.3.0"));
        assert!(res.update_available);
        assert_eq!(
            res.release_url,
            "https://github.com/walahow/NectAda/releases/tag/v0.3.0"
        );
        assert!(res.release_notes_preview.unwrap().contains("Custom Dock Macros"));
        assert!(res.error.is_none());

        let same = parse_github_release_json("v0.3.0", body);
        assert!(!same.update_available);
    }

    #[test]
    fn fit_dimensions_preserves_aspect_ratio_and_never_upscales() {
        assert_eq!(fit_dimensions(0, 100, 160, 160), (0, 0));
        assert_eq!(fit_dimensions(100, 80, 160, 160), (100, 80));
        assert_eq!(fit_dimensions(1920, 1080, 360, 220), (360, 203));
        assert_eq!(fit_dimensions(1000, 2000, 360, 220), (110, 220));
        assert_eq!(fit_dimensions(640, 640, 160, 160), (160, 160));
    }

    #[test]
    fn media_watcher_caches_thumbnail_and_retries_once_when_missing() {
        let mut watcher = MediaWatcher::default();
        let mut fetch_calls = 0usize;
        let track_a = (
            Some("SPOTIFY".to_string()),
            Some("Midnight City".to_string()),
            Some("M83".to_string()),
        );
        let track_b = (
            Some("YOUTUBE".to_string()),
            Some("Next Track".to_string()),
            Some("Artist".to_string()),
        );

        // Initial track: thumbnail available immediately -> fetched once, cached on subsequent polls.
        let t1 = watcher.resolve_thumbnail_with(track_a.clone(), || {
            fetch_calls += 1;
            Some("thumb_a".to_string())
        });
        assert_eq!(t1.as_deref(), Some("thumb_a"));
        assert_eq!(fetch_calls, 1);

        let t2 = watcher.resolve_thumbnail_with(track_a.clone(), || {
            fetch_calls += 1;
            Some("should_not_refetch".to_string())
        });
        assert_eq!(t2.as_deref(), Some("thumb_a"));
        assert_eq!(fetch_calls, 1);

        // Track changes to B, initially missing artwork -> allowed 1 retry, then stops retrying.
        let b1 = watcher.resolve_thumbnail_with(track_b.clone(), || {
            fetch_calls += 1;
            None
        });
        assert_eq!(b1, None);
        assert_eq!(fetch_calls, 2);

        let b2 = watcher.resolve_thumbnail_with(track_b.clone(), || {
            fetch_calls += 1;
            None
        });
        assert_eq!(b2, None);
        assert_eq!(fetch_calls, 3);

        let b3 = watcher.resolve_thumbnail_with(track_b.clone(), || {
            fetch_calls += 1;
            Some("late_thumb".to_string())
        });
        assert_eq!(b3, None);
        assert_eq!(fetch_calls, 3, "must not re-fetch after 1 retry");

        // Changing back to track A fetches again; if missing first then arrives on retry, caches it.
        let a_miss = watcher.resolve_thumbnail_with(track_a.clone(), || {
            fetch_calls += 1;
            None
        });
        assert_eq!(a_miss, None);
        assert_eq!(fetch_calls, 4);

        let a_hit = watcher.resolve_thumbnail_with(track_a.clone(), || {
            fetch_calls += 1;
            Some("thumb_a_retry".to_string())
        });
        assert_eq!(a_hit.as_deref(), Some("thumb_a_retry"));
        assert_eq!(fetch_calls, 5);

        let a_cached = watcher.resolve_thumbnail_with(track_a, || {
            fetch_calls += 1;
            None
        });
        assert_eq!(a_cached.as_deref(), Some("thumb_a_retry"));
        assert_eq!(fetch_calls, 5);
    }

    fn make_synthetic_24bpp_bmp(width: u32, height: u32) -> Vec<u8> {
        let row_stride = (width as usize * 3).div_ceil(4) * 4;
        let pixel_bytes = row_stride * height as usize;
        let file_size = 14 + 40 + pixel_bytes;

        let mut bmp = Vec::with_capacity(file_size);
        // BITMAPFILEHEADER (14 bytes)
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&(54u32).to_le_bytes());

        // BITMAPINFOHEADER (40 bytes)
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(width as i32).to_le_bytes());
        bmp.extend_from_slice(&(height as i32).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
        bmp.extend_from_slice(&24u16.to_le_bytes()); // bpp
        bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        bmp.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        bmp.extend_from_slice(&2835i32.to_le_bytes());
        bmp.extend_from_slice(&2835i32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());
        bmp.extend_from_slice(&0u32.to_le_bytes());

        // Deterministic gradient + high-frequency texture pixels
        for y in 0..height as usize {
            for x in 0..width as usize {
                let b = ((x * 7 + y * 3) & 0xFF) as u8;
                let g = ((x * 5 ^ y * 11) & 0xFF) as u8;
                let r = ((x * 13 + y * 17) & 0xFF) as u8;
                bmp.extend_from_slice(&[b, g, r]);
            }
            let pad = row_stride - width as usize * 3;
            bmp.resize(bmp.len() + pad, 0);
        }
        bmp
    }

    #[test]
    fn build_bmp_from_cf_dib_reconstructs_file_header_and_rejects_corrupt_input() {
        let bmp = make_synthetic_24bpp_bmp(8, 6);
        let dib = &bmp[14..];
        let rebuilt = build_bmp_from_cf_dib(dib).expect("valid DIB should produce BMP");
        assert_eq!(rebuilt, bmp);
        assert!(build_bmp_from_cf_dib(&[]).is_none());
        assert!(build_bmp_from_cf_dib(&[0u8; 8]).is_none());
        assert!(build_bmp_from_cf_dib(&[99, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn wic_encode_image_bytes_and_hbitmap_produce_valid_base64_jpeg() {
        use base64::Engine as _;
        use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};

        // 1. Small synthetic BMP -> valid base64 JPEG (SOI 0xFF 0xD8, EOI 0xFF 0xD9)
        let small_bmp = make_synthetic_24bpp_bmp(64, 48);
        let b64 = encode_image_bytes_to_jpeg_b64(&small_bmp, 160, 160, 24 * 1024)
            .expect("WIC should encode synthetic BMP to base64 JPEG");
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(&b64)
            .expect("valid base64");
        assert!(jpeg.len() >= 4 && jpeg.len() <= 24 * 1024);
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "must start with JPEG SOI");
        assert_eq!(
            &jpeg[jpeg.len() - 2..],
            &[0xFF, 0xD9],
            "must end with JPEG EOI"
        );

        // 2. Larger BMP -> downscaled & respects tight size cap via retry path
        let large_bmp = make_synthetic_24bpp_bmp(480, 320);
        let b64_scaled = encode_image_bytes_to_jpeg_b64(&large_bmp, 160, 160, 16 * 1024)
            .expect("WIC should downscale and encode large BMP");
        let jpeg_scaled = base64::engine::general_purpose::STANDARD
            .decode(&b64_scaled)
            .expect("valid base64");
        assert!(jpeg_scaled.len() <= 16 * 1024);
        assert_eq!(&jpeg_scaled[..2], &[0xFF, 0xD8]);
        assert_eq!(&jpeg_scaled[jpeg_scaled.len() - 2..], &[0xFF, 0xD9]);

        // 3. Reconstructed CF_DIB -> valid JPEG
        let rebuilt = build_bmp_from_cf_dib(&small_bmp[14..]).unwrap();
        assert!(encode_image_bytes_to_jpeg_b64(&rebuilt, 360, 220, 44 * 1024).is_some());

        // 4. HBITMAP -> valid JPEG (and cleanly delete our test-owned HBITMAP)
        let bgra: Vec<u8> = (0..(32 * 32 * 4)).map(|i| (i % 251) as u8).collect();
        let hbmp = unsafe { CreateBitmap(32, 32, 1, 32, Some(bgra.as_ptr().cast())) };
        assert!(!hbmp.0.is_null(), "CreateBitmap failed");
        let b64_hbmp = encode_hbitmap_to_jpeg_b64(hbmp, 360, 220, 44 * 1024);
        unsafe {
            let _ = DeleteObject(hbmp);
        }
        let b64_hbmp = b64_hbmp.expect("WIC should encode HBITMAP to base64 JPEG");
        let jpeg_hbmp = base64::engine::general_purpose::STANDARD
            .decode(&b64_hbmp)
            .expect("valid base64");
        assert_eq!(&jpeg_hbmp[..2], &[0xFF, 0xD8]);
        assert_eq!(&jpeg_hbmp[jpeg_hbmp.len() - 2..], &[0xFF, 0xD9]);

        // 5. Invalid/empty inputs cleanly return None without panicking
        assert!(encode_image_bytes_to_jpeg_b64(&[], 160, 160, 24 * 1024).is_none());
        assert!(encode_image_bytes_to_jpeg_b64(b"not an image", 160, 160, 24 * 1024).is_none());
    }
}
