use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod crypto;

/// Control channel TCP port (4-byte LE length-prefixed UTF-8 JSON; AES-256-GCM encrypted after AuthOk).
pub const CONTROL_PORT: u16 = 49200;
/// Media port for PC -> Phone Speaker (UDP over Wi-Fi; multiplexed TCP over USB `adb forward`).
pub const MEDIA_SPEAKER_PORT: u16 = 49201;
/// Media port for Phone -> PC Mic & Video (UDP over Wi-Fi).
pub const MEDIA_UPSTREAM_PORT: u16 = 49202;
/// Dedicated USB video TCP port (4-byte LE length-prefixed whole Annex-B frames over `adb forward`).
pub const MEDIA_VIDEO_USB_PORT: u16 = 49203;
/// mDNS service type advertised by Android devices on LAN.
pub const MDNS_SERVICE_TYPE: &str = "_nectada._tcp.local.";

pub const PROTOCOL_VERSION: u16 = 2;
pub const MAGIC: [u8; 2] = *b"NA";
pub const MEDIA_HEADER_LEN: usize = 16;
pub const VIDEO_FRAG_HEADER_LEN: usize = 4;
pub const HID_PACKET_LEN: usize = 8;
pub const MAX_INPUT_TEXT_CHARS: usize = 256;

/// Fixed 48 kHz master audio rate (matches Android AAudio native mixer).
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
/// 192 stereo frames @ 48 kHz = 4.0 ms (fits inside a single UDP MTU even at 24-bit stereo).
pub const AUDIO_FRAME_SAMPLES: usize = 192;
/// Maximum video payload per UDP fragment (fits safely under 1472 B MTU with headers).
pub const MAX_UDP_VIDEO_PAYLOAD: usize = 1350;
/// Maximum sealed packet size accepted on the dedicated USB video TCP pipe (2 MiB safety cap).
pub const MAX_USB_VIDEO_FRAME_BYTES: usize = 2 * 1024 * 1024;

pub mod flags {
    /// Video: keyframe (IDR). Audio: reserved / impulse marker.
    pub const END_OR_KEYFRAME: u8 = 1 << 0;
    /// Audio: 24-bit packed LE PCM (0 = 16-bit LE PCM).
    pub const PCM_24BIT: u8 = 1 << 1;
    /// Video: HEVC/H.265 Annex-B (0 = H.264/AVC Annex-B).
    pub const VIDEO_HEVC: u8 = 1 << 2;
    /// Audio: stereo interleaved L/R (0 = mono).
    pub const STEREO: u8 = 1 << 3;
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtoError {
    #[error("packet too short: expected at least {expected} bytes, got {actual}")]
    TooShort { expected: usize, actual: usize },
    #[error("invalid magic bytes: {0:?}")]
    InvalidMagic([u8; 2]),
    #[error("unknown stream id: {0}")]
    UnknownStreamId(u8),
    #[error("invalid fragment metadata: idx={idx} count={count}")]
    InvalidFragment { idx: u8, count: u8 },
    #[error("invalid HID event field: {0}")]
    InvalidHidEvent(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum StreamId {
    SpeakerPcm = 1,
    MicPcm = 2,
    VideoChunk = 3,
    Ping = 4,
    Pong = 5,
    HidInput = 6,
    DisplayVideo = 7,
}

impl TryFrom<u8> for StreamId {
    type Error = ProtoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::SpeakerPcm),
            2 => Ok(Self::MicPcm),
            3 => Ok(Self::VideoChunk),
            4 => Ok(Self::Ping),
            5 => Ok(Self::Pong),
            6 => Ok(Self::HidInput),
            7 => Ok(Self::DisplayVideo),
            other => Err(ProtoError::UnknownStreamId(other)),
        }
    }
}

/// Mouse buttons supported by NectAda's binary HID input stream (`StreamId::HidInput`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HidButton {
    Left = 1,
    Right = 2,
    Middle = 3,
    X1 = 4,
    X2 = 5,
}

impl TryFrom<u8> for HidButton {
    type Error = ProtoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Left),
            2 => Ok(Self::Right),
            3 => Ok(Self::Middle),
            4 => Ok(Self::X1),
            5 => Ok(Self::X2),
            other => Err(ProtoError::InvalidHidEvent(other)),
        }
    }
}

/// Touch contact lifecycle phase for `HidEvent::TouchContact` (native multi-touch injection).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TouchPhase {
    Down = 1,
    Move = 2,
    Up = 3,
    Cancel = 4,
}

impl TryFrom<u8> for TouchPhase {
    type Error = ProtoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Down),
            2 => Ok(Self::Move),
            3 => Ok(Self::Up),
            4 => Ok(Self::Cancel),
            other => Err(ProtoError::InvalidHidEvent(other)),
        }
    }
}

/// Fixed 8-byte binary HID event carried inside `StreamId::HidInput` media packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HidEvent {
    MouseMove { dx: i16, dy: i16 },
    MouseButton { button: HidButton, pressed: bool },
    MouseWheel { delta_x: i16, delta_y: i16 },
    KeyEvent { scan: u16, extended: bool, pressed: bool },
    ReleaseAll,
    MouseMoveAbs { x_norm: u16, y_norm: u16 },
    TouchContact {
        contact_id: u8,
        phase: TouchPhase,
        x_norm: u16,
        y_norm: u16,
    },
}

impl HidEvent {
    pub fn encode(&self) -> [u8; HID_PACKET_LEN] {
        match *self {
            Self::MouseMove { dx, dy } => {
                let [dx_lo, dx_hi] = dx.to_le_bytes();
                let [dy_lo, dy_hi] = dy.to_le_bytes();
                [1, 0, dx_lo, dx_hi, dy_lo, dy_hi, 0, 0]
            }
            Self::MouseButton { button, pressed } => {
                [2, button as u8, u8::from(pressed), 0, 0, 0, 0, 0]
            }
            Self::MouseWheel { delta_x, delta_y } => {
                let [dx_lo, dx_hi] = delta_x.to_le_bytes();
                let [dy_lo, dy_hi] = delta_y.to_le_bytes();
                [3, 0, dx_lo, dx_hi, dy_lo, dy_hi, 0, 0]
            }
            Self::KeyEvent {
                scan,
                extended,
                pressed,
            } => {
                let [scan_lo, scan_hi] = scan.to_le_bytes();
                [4, u8::from(extended), u8::from(pressed), 0, scan_lo, scan_hi, 0, 0]
            }
            Self::ReleaseAll => [5, 0, 0, 0, 0, 0, 0, 0],
            Self::MouseMoveAbs { x_norm, y_norm } => {
                let [x_lo, x_hi] = x_norm.to_le_bytes();
                let [y_lo, y_hi] = y_norm.to_le_bytes();
                [6, 0, x_lo, x_hi, y_lo, y_hi, 0, 0]
            }
            Self::TouchContact {
                contact_id,
                phase,
                x_norm,
                y_norm,
            } => {
                let [x_lo, x_hi] = x_norm.to_le_bytes();
                let [y_lo, y_hi] = y_norm.to_le_bytes();
                [7, contact_id, phase as u8, 0, x_lo, x_hi, y_lo, y_hi]
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtoError> {
        if bytes.len() < HID_PACKET_LEN {
            return Err(ProtoError::TooShort {
                expected: HID_PACKET_LEN,
                actual: bytes.len(),
            });
        }
        match bytes[0] {
            1 => Ok(Self::MouseMove {
                dx: i16::from_le_bytes([bytes[2], bytes[3]]),
                dy: i16::from_le_bytes([bytes[4], bytes[5]]),
            }),
            2 => {
                let button = HidButton::try_from(bytes[1])?;
                let pressed = match bytes[2] {
                    0 => false,
                    1 => true,
                    other => return Err(ProtoError::InvalidHidEvent(other)),
                };
                Ok(Self::MouseButton { button, pressed })
            }
            3 => Ok(Self::MouseWheel {
                delta_x: i16::from_le_bytes([bytes[2], bytes[3]]),
                delta_y: i16::from_le_bytes([bytes[4], bytes[5]]),
            }),
            4 => {
                let extended = match bytes[1] {
                    0 => false,
                    1 => true,
                    other => return Err(ProtoError::InvalidHidEvent(other)),
                };
                let pressed = match bytes[2] {
                    0 => false,
                    1 => true,
                    other => return Err(ProtoError::InvalidHidEvent(other)),
                };
                let scan = u16::from_le_bytes([bytes[4], bytes[5]]);
                Ok(Self::KeyEvent {
                    scan,
                    extended,
                    pressed,
                })
            }
            5 => Ok(Self::ReleaseAll),
            6 => Ok(Self::MouseMoveAbs {
                x_norm: u16::from_le_bytes([bytes[2], bytes[3]]),
                y_norm: u16::from_le_bytes([bytes[4], bytes[5]]),
            }),
            7 => Ok(Self::TouchContact {
                contact_id: bytes[1],
                phase: TouchPhase::try_from(bytes[2])?,
                x_norm: u16::from_le_bytes([bytes[4], bytes[5]]),
                y_norm: u16::from_le_bytes([bytes[6], bytes[7]]),
            }),
            other => Err(ProtoError::InvalidHidEvent(other)),
        }
    }
}

/// Fixed 16-byte little-endian binary header prepended to every media packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaHeader {
    pub stream_id: StreamId,
    pub flags: u8,
    pub seq: u32,
    pub timestamp_us: u64,
}

impl MediaHeader {
    pub fn encode(&self, out: &mut [u8; MEDIA_HEADER_LEN]) {
        out[0..2].copy_from_slice(&MAGIC);
        out[2] = self.stream_id as u8;
        out[3] = self.flags;
        out[4..8].copy_from_slice(&self.seq.to_le_bytes());
        out[8..16].copy_from_slice(&self.timestamp_us.to_le_bytes());
    }

    pub fn to_bytes(&self) -> [u8; MEDIA_HEADER_LEN] {
        let mut buf = [0u8; MEDIA_HEADER_LEN];
        self.encode(&mut buf);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtoError> {
        if bytes.len() < MEDIA_HEADER_LEN {
            return Err(ProtoError::TooShort {
                expected: MEDIA_HEADER_LEN,
                actual: bytes.len(),
            });
        }
        let magic = [bytes[0], bytes[1]];
        if magic != MAGIC {
            return Err(ProtoError::InvalidMagic(magic));
        }
        let stream_id = StreamId::try_from(bytes[2])?;
        let flags = bytes[3];
        let seq = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let timestamp_us = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        Ok(Self {
            stream_id,
            flags,
            seq,
            timestamp_us,
        })
    }
}

/// 4-byte sub-header immediately following `MediaHeader` when `stream_id == StreamId::VideoChunk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoFragHeader {
    pub frame_id: u16,
    pub frag_idx: u8,
    pub frag_count: u8,
}

impl VideoFragHeader {
    pub fn to_bytes(&self) -> [u8; VIDEO_FRAG_HEADER_LEN] {
        let mut out = [0u8; VIDEO_FRAG_HEADER_LEN];
        out[0..2].copy_from_slice(&self.frame_id.to_le_bytes());
        out[2] = self.frag_idx;
        out[3] = self.frag_count;
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtoError> {
        if bytes.len() < VIDEO_FRAG_HEADER_LEN {
            return Err(ProtoError::TooShort {
                expected: VIDEO_FRAG_HEADER_LEN,
                actual: bytes.len(),
            });
        }
        let frame_id = u16::from_le_bytes([bytes[0], bytes[1]]);
        let frag_idx = bytes[2];
        let frag_count = bytes[3];
        if frag_count == 0 || frag_idx >= frag_count {
            return Err(ProtoError::InvalidFragment {
                idx: frag_idx,
                count: frag_count,
            });
        }
        Ok(Self {
            frame_id,
            frag_idx,
            frag_count,
        })
    }
}

/// Split an encoded Annex-B video access unit into wire fragments (header + sub-header + payload).
pub fn fragment_video_frame(
    frame_id: u16,
    seq_start: &mut u32,
    timestamp_us: u64,
    is_keyframe: bool,
    is_hevc: bool,
    annex_b: &[u8],
    max_chunk: usize,
) -> Vec<Vec<u8>> {
    let chunk_size = max_chunk.max(128);
    let total_chunks = annex_b.len().div_ceil(chunk_size).max(1);
    assert!(
        total_chunks <= u8::MAX as usize,
        "video access unit exceeds 255 fragments"
    );
    let frag_count = total_chunks as u8;
    let mut header_flags = 0u8;
    if is_keyframe {
        header_flags |= flags::END_OR_KEYFRAME;
    }
    if is_hevc {
        header_flags |= flags::VIDEO_HEVC;
    }

    let mut out = Vec::with_capacity(total_chunks);
    for idx in 0..total_chunks {
        let start = idx * chunk_size;
        let end = (start + chunk_size).min(annex_b.len());
        let slice = &annex_b[start..end];

        let media_hdr = MediaHeader {
            stream_id: StreamId::VideoChunk,
            flags: header_flags,
            seq: *seq_start,
            timestamp_us,
        };
        *seq_start = seq_start.wrapping_add(1);

        let frag_hdr = VideoFragHeader {
            frame_id,
            frag_idx: idx as u8,
            frag_count,
        };

        let mut pkt = Vec::with_capacity(MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN + slice.len());
        pkt.extend_from_slice(&media_hdr.to_bytes());
        pkt.extend_from_slice(&frag_hdr.to_bytes());
        pkt.extend_from_slice(slice);
        out.push(pkt);
    }
    out
}

/// Completed video access unit output by [`VideoReassembler`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReassembledFrame {
    pub frame_id: u16,
    pub timestamp_us: u64,
    pub is_keyframe: bool,
    pub is_hevc: bool,
    pub data: Vec<u8>,
}

/// Outcome of pushing a single video fragment into [`VideoReassembler`].
#[derive(Debug, PartialEq, Eq)]
pub enum ReassembleOutcome {
    Incomplete,
    Complete(ReassembledFrame),
    /// Previous frame was dropped incomplete; caller should request an IDR keyframe if needed.
    DroppedPrevious {
        completed: Option<ReassembledFrame>,
    },
}

/// Pre-allocated contiguous slab size for [`VideoReassembler`] (fits 1080p keyframes with 0 allocs).
const INITIAL_VIDEO_SLAB_CAPACITY: usize = 256 * 1024;

/// Low-latency single-inflight video access-unit reassembler backed by a single reusable
/// contiguous slab (eliminates per-fragment heap allocations and never stalls on lost UDP frames).
pub struct VideoReassembler {
    active_frame_id: Option<u16>,
    timestamp_us: u64,
    is_keyframe: bool,
    is_hevc: bool,
    frag_count: u8,
    received_count: u8,
    in_order: bool,
    slab: Vec<u8>,
    offsets: [usize; 256],
    lens: [usize; 256],
    present: [bool; 256],
}

impl Default for VideoReassembler {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoReassembler {
    pub fn new() -> Self {
        Self {
            active_frame_id: None,
            timestamp_us: 0,
            is_keyframe: false,
            is_hevc: false,
            frag_count: 0,
            received_count: 0,
            in_order: true,
            slab: Vec::with_capacity(INITIAL_VIDEO_SLAB_CAPACITY),
            offsets: [0; 256],
            lens: [0; 256],
            present: [false; 256],
        }
    }

    pub fn reset(&mut self) {
        self.present[..self.frag_count as usize].fill(false);
        self.active_frame_id = None;
        self.received_count = 0;
        self.frag_count = 0;
        self.in_order = true;
        self.slab.clear();
    }

    pub fn push(
        &mut self,
        header: &MediaHeader,
        frag: &VideoFragHeader,
        payload: &[u8],
    ) -> ReassembleOutcome {
        let mut dropped_prev = false;

        if let Some(cur_id) = self.active_frame_id {
            if cur_id != frag.frame_id {
                // Compare modular 16-bit distance: ignore stale older fragments.
                let diff = frag.frame_id.wrapping_sub(cur_id);
                if diff > 0x8000 {
                    return ReassembleOutcome::Incomplete;
                }
                if self.received_count < self.frag_count {
                    dropped_prev = true;
                }
                self.start_frame(header, frag);
            }
        } else {
            self.start_frame(header, frag);
        }

        let idx = frag.frag_idx as usize;
        if idx < self.frag_count as usize && !self.present[idx] {
            if idx != self.received_count as usize {
                self.in_order = false;
            }
            let off = self.slab.len();
            self.slab.extend_from_slice(payload);
            self.offsets[idx] = off;
            self.lens[idx] = payload.len();
            self.present[idx] = true;
            self.received_count += 1;
        }

        let completed = if self.received_count == self.frag_count && self.frag_count > 0 {
            let total_len = self.slab.len();
            let mut data = Vec::with_capacity(total_len);
            if self.in_order {
                data.extend_from_slice(&self.slab);
            } else {
                for i in 0..self.frag_count as usize {
                    if self.present[i] {
                        let off = self.offsets[i];
                        let len = self.lens[i];
                        data.extend_from_slice(&self.slab[off..off + len]);
                    }
                }
            }
            let frame = ReassembledFrame {
                frame_id: frag.frame_id,
                timestamp_us: self.timestamp_us,
                is_keyframe: self.is_keyframe,
                is_hevc: self.is_hevc,
                data,
            };
            self.present[..self.frag_count as usize].fill(false);
            self.active_frame_id = None;
            self.received_count = 0;
            self.frag_count = 0;
            self.in_order = true;
            self.slab.clear();
            Some(frame)
        } else {
            None
        };

        if dropped_prev {
            ReassembleOutcome::DroppedPrevious { completed }
        } else if let Some(frame) = completed {
            ReassembleOutcome::Complete(frame)
        } else {
            ReassembleOutcome::Incomplete
        }
    }

    fn start_frame(&mut self, header: &MediaHeader, frag: &VideoFragHeader) {
        self.present[..self.frag_count as usize].fill(false);
        self.active_frame_id = Some(frag.frame_id);
        self.timestamp_us = header.timestamp_us;
        self.is_keyframe = (header.flags & flags::END_OR_KEYFRAME) != 0;
        self.is_hevc = (header.flags & flags::VIDEO_HEVC) != 0;
        self.frag_count = frag.frag_count;
        self.received_count = 0;
        self.in_order = true;
        self.slab.clear();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LatencyMode {
    /// Minimum buffer: 1 burst USB (~4 ms), 2 bursts Wi-Fi (~8 ms). Best for competitive gaming.
    UltraGame,
    /// Balanced buffer: ~12 ms target. Great for general gaming/video on Wi-Fi.
    Balanced,
    /// Extra jitter headroom: ~24 ms target for congested Wi-Fi.
    Stable,
}

impl LatencyMode {
    pub fn target_buffer_ms(self, is_usb: bool) -> f32 {
        match (self, is_usb) {
            // Must exceed Windows WASAPI shared loopback's 10 ms engine burst to prevent underrun pops.
            (Self::UltraGame, true) => 12.0,
            (Self::UltraGame, false) => 18.0,
            (Self::Balanced, true) => 18.0,
            (Self::Balanced, false) => 26.0,
            (Self::Stable, true) => 28.0,
            (Self::Stable, false) => 40.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPreset {
    /// 22 Mbps H.264/HEVC — visually lossless 1080p30.
    High,
    /// 12 Mbps H.264/HEVC — recommended Wi-Fi default.
    Balanced,
    /// 6 Mbps H.264/HEVC — light bandwidth mode.
    Lite,
}

impl VideoPreset {
    pub fn bitrate_bps(self) -> u32 {
        match self {
            Self::High => 22_000_000,
            Self::Balanced => 12_000_000,
            Self::Lite => 6_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
    Hevc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayResolutionPreset {
    Fhd16x9,
    Hd16x9,
    Phone20x9,
    Phone20x9Lite,
}

impl DisplayResolutionPreset {
    pub fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Fhd16x9 => (1920, 1080),
            Self::Hd16x9 => (1280, 720),
            Self::Phone20x9 => (2400, 1080),
            Self::Phone20x9Lite => (1600, 720),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayBitratePreset {
    Lite,
    Balanced,
    High,
}

impl DisplayBitratePreset {
    pub fn bitrate_bps(self) -> u32 {
        match self {
            Self::Lite => 10_000_000,
            Self::Balanced => 20_000_000,
            Self::High => 35_000_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraLens {
    BackMain,
    BackUltrawide,
    Front,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    Pin,
    Psk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockAction {
    ToggleMic,
    ToggleSpeaker,
    ToggleCamera,
    ToggleTorch,
    CycleLens,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    KeyEscape,
    ScreenSnip,
    TaskView,
    EmojiPicker,
    ClipboardHistory,
    ShowDesktop,
    LockPc,
    Hd2ReinforceWasd,
    Hd2ReinforceArrows,
    Hd2HellbombWasd,
    Hd2HellbombArrows,
    Hd2BuzzardNapalmWasd,
    Hd2BuzzardNapalmArrows,
    Hd2BuzzardMiniNukeWasd,
    Hd2BuzzardMiniNukeArrows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardKind {
    #[default]
    Empty,
    Text,
    Image,
    Files,
    Protected,
}

/// Strictly-typed directional input for Helldivers 2 stratagems (never arbitrary keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StratagemDir {
    Up,
    Down,
    Left,
    Right,
}

/// Hard upper bound on stratagem sequence length accepted by the PC engine.
pub const MAX_STRATAGEM_LEN: usize = 12;

/// Hard upper bound on user-configured custom Deck macro buttons synced to the phone.
pub const MAX_CUSTOM_DOCK_MACROS: usize = 8;

/// Monochrome/OLED visual accent for a custom Dock button synced from PC to Phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockMacroAccent {
    #[default]
    Neutral,
    Live,
    Amber,
    Gold,
}

/// Display-only metadata for a custom Dock button sent PC -> Phone.
/// The phone never receives or executes raw commands/paths; it only sends back `RunCustomMacro { id }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockMacroButton {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub sublabel: String,
    #[serde(default)]
    pub accent: DockMacroAccent,
}

/// JSON messages sent over Control TCP (:49200) with a 4-byte LE length prefix.
/// Messages after `AuthOk` are encrypted with AES-256-GCM via [`crypto::ControlCipher`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    AuthInit {
        protocol_version: u16,
        client_id: String,
        host_name: String,
        client_eph_pub: String,
        client_nonce: String,
        has_psk: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_version: Option<String>,
    },
    AuthChallenge {
        protocol_version: u16,
        device_id: String,
        server_eph_pub: String,
        server_nonce: String,
        auth_mode: AuthMode,
    },
    AuthVerify {
        client_proof: String,
    },
    AuthOk {
        server_proof: String,
        device_name: String,
        android_api: u32,
        native_sample_rate: u32,
        native_burst_frames: u32,
        speaker_udp_port: u16,
        upstream_udp_port: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_version: Option<String>,
    },
    AuthError {
        reason: String,
    },
    Hello {
        protocol_version: u16,
        device_name: String,
        android_api: u32,
        native_sample_rate: u32,
        native_burst_frames: u32,
    },
    Welcome {
        protocol_version: u16,
        host_name: String,
        speaker_udp_port: u16,
        upstream_udp_port: u16,
    },
    ConfigureAudio {
        speaker_enabled: bool,
        mic_enabled: bool,
        pcm_24bit: bool,
        latency_mode: LatencyMode,
        speaker_gain: f32,
        mic_gain: f32,
    },
    ConfigureCamera {
        enabled: bool,
        width: u32,
        height: u32,
        fps: u32,
        preset: VideoPreset,
        codec: VideoCodec,
        lens: CameraLens,
        torch: bool,
        lock_ae_af: bool,
    },
    RequestKeyframe,
    SetOledBlackout {
        enabled: bool,
    },
    LatencyImpulse {
        probe_id: u32,
    },
    PhoneTelemetry {
        buffer_fill_ms: f32,
        underruns: u32,
        overruns: u32,
        battery_pct: u8,
        temp_c: f32,
        oled_blackout: bool,
    },
    Heartbeat {
        timestamp_us: u64,
    },
    DockAction {
        action: DockAction,
    },
    RunStratagem {
        sequence: Vec<StratagemDir>,
        use_arrows: bool,
    },
    DockState {
        speaker_enabled: bool,
        mic_enabled: bool,
        camera_enabled: bool,
        torch_enabled: bool,
        lens: CameraLens,
        media_source: Option<String>,
        media_title: Option<String>,
        media_artist: Option<String>,
        media_playing: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media_thumbnail_b64: Option<String>,
        clipboard_kind: ClipboardKind,
        clipboard_preview: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clipboard_image_b64: Option<String>,
    },
    SyncDockMacros {
        macros: Vec<DockMacroButton>,
    },
    RunCustomMacro {
        id: String,
    },
    InputText {
        text: String,
    },
    ConfigureDisplay {
        enabled: bool,
        width: u32,
        height: u32,
        fps: u32,
        codec: VideoCodec,
        bitrate_bps: u32,
    },
    RequestDisplayKeyframe,
    SetDisplayActive {
        enabled: bool,
    },
}

/// Encode a `ControlMessage` with a 4-byte little-endian length prefix.
pub fn encode_control_frame(msg: &ControlMessage) -> Result<Vec<u8>, serde_json::Error> {
    let json = serde_json::to_vec(msg)?;
    let mut out = Vec::with_capacity(4 + json.len());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_header_roundtrip() {
        let hdr = MediaHeader {
            stream_id: StreamId::SpeakerPcm,
            flags: flags::STEREO | flags::PCM_24BIT,
            seq: 0x1234_5678,
            timestamp_us: 987_654_321_012,
        };
        let bytes = hdr.to_bytes();
        assert_eq!(bytes.len(), MEDIA_HEADER_LEN);
        let decoded = MediaHeader::decode(&bytes).unwrap();
        assert_eq!(decoded, hdr);
    }

    #[test]
    fn media_header_rejects_bad_magic() {
        let mut bytes = [0u8; MEDIA_HEADER_LEN];
        bytes[0..2].copy_from_slice(b"XX");
        assert_eq!(
            MediaHeader::decode(&bytes),
            Err(ProtoError::InvalidMagic(*b"XX"))
        );
    }

    #[test]
    fn video_fragment_and_reassemble_out_of_order() {
        let payload: Vec<u8> = (0..4000).map(|i| (i % 251) as u8).collect();
        let mut seq = 10u32;
        let frags = fragment_video_frame(
            42,
            &mut seq,
            123456,
            true,
            false,
            &payload,
            MAX_UDP_VIDEO_PAYLOAD,
        );
        assert_eq!(frags.len(), 3);
        assert_eq!(seq, 13);

        let mut reassembler = VideoReassembler::new();
        // Deliver fragment 2, then 0, then 1 (out of order)
        for &order in &[2usize, 0, 1] {
            let pkt = &frags[order];
            let mh = MediaHeader::decode(&pkt[..MEDIA_HEADER_LEN]).unwrap();
            let fh = VideoFragHeader::decode(
                &pkt[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN],
            )
            .unwrap();
            let data = &pkt[MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN..];
            let res = reassembler.push(&mh, &fh, data);
            if order != 1 {
                assert_eq!(res, ReassembleOutcome::Incomplete);
            } else {
                match res {
                    ReassembleOutcome::Complete(frame) => {
                        assert_eq!(frame.frame_id, 42);
                        assert!(frame.is_keyframe);
                        assert!(!frame.is_hevc);
                        assert_eq!(frame.data, payload);
                    }
                    other => panic!("expected Complete, got {other:?}"),
                }
            }
        }
    }

    #[test]
    fn video_reassembler_detects_dropped_frame() {
        let mut seq = 0u32;
        let f1 = fragment_video_frame(1, &mut seq, 1000, true, false, &[1u8; 2000], 1000);
        let f2 = fragment_video_frame(2, &mut seq, 2000, false, false, &[2u8; 500], 1000);

        let mut r = VideoReassembler::new();
        // Only deliver first fragment of frame 1
        let mh1 = MediaHeader::decode(&f1[0][..MEDIA_HEADER_LEN]).unwrap();
        let fh1 = VideoFragHeader::decode(
            &f1[0][MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN],
        )
        .unwrap();
        assert_eq!(
            r.push(&mh1, &fh1, &f1[0][MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN..]),
            ReassembleOutcome::Incomplete
        );

        // Now deliver complete single-fragment frame 2
        let mh2 = MediaHeader::decode(&f2[0][..MEDIA_HEADER_LEN]).unwrap();
        let fh2 = VideoFragHeader::decode(
            &f2[0][MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN],
        )
        .unwrap();
        match r.push(&mh2, &fh2, &f2[0][MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN..]) {
            ReassembleOutcome::DroppedPrevious { completed: Some(f) } => {
                assert_eq!(f.frame_id, 2);
                assert_eq!(f.data.len(), 500);
            }
            other => panic!("expected DroppedPrevious with completed frame 2, got {other:?}"),
        }
    }

    #[test]
    fn control_message_json_roundtrip() {
        let msg = ControlMessage::ConfigureCamera {
            enabled: true,
            width: 1920,
            height: 1080,
            fps: 30,
            preset: VideoPreset::Balanced,
            codec: VideoCodec::H264,
            lens: CameraLens::BackMain,
            torch: false,
            lock_ae_af: true,
        };
        let framed = encode_control_frame(&msg).unwrap();
        let len = u32::from_le_bytes([framed[0], framed[1], framed[2], framed[3]]) as usize;
        assert_eq!(len + 4, framed.len());
        let decoded: ControlMessage = serde_json::from_slice(&framed[4..]).unwrap();
        assert_eq!(decoded, msg);
    }

    #[test]
    fn dock_messages_json_roundtrip() {
        let action = ControlMessage::DockAction {
            action: DockAction::MediaPlayPause,
        };
        let framed = encode_control_frame(&action).unwrap();
        let decoded: ControlMessage = serde_json::from_slice(&framed[4..]).unwrap();
        assert_eq!(decoded, action);
        assert!(std::str::from_utf8(&framed[4..])
            .unwrap()
            .contains(r#""type":"dock_action""#));

        let hd2 = ControlMessage::DockAction {
            action: DockAction::Hd2ReinforceArrows,
        };
        let hd2_framed = encode_control_frame(&hd2).unwrap();
        let hd2_decoded: ControlMessage = serde_json::from_slice(&hd2_framed[4..]).unwrap();
        assert_eq!(hd2_decoded, hd2);
        assert!(std::str::from_utf8(&hd2_framed[4..])
            .unwrap()
            .contains(r#""action":"hd2_reinforce_arrows""#));

        for action in [
            DockAction::Hd2HellbombWasd,
            DockAction::Hd2HellbombArrows,
            DockAction::Hd2BuzzardNapalmWasd,
            DockAction::Hd2BuzzardNapalmArrows,
            DockAction::Hd2BuzzardMiniNukeWasd,
            DockAction::Hd2BuzzardMiniNukeArrows,
        ] {
            let msg = ControlMessage::DockAction { action };
            let f = encode_control_frame(&msg).unwrap();
            let dec: ControlMessage = serde_json::from_slice(&f[4..]).unwrap();
            assert_eq!(dec, msg);
        }

        let run_strat = ControlMessage::RunStratagem {
            sequence: vec![
                StratagemDir::Up,
                StratagemDir::Right,
                StratagemDir::Down,
                StratagemDir::Down,
                StratagemDir::Down,
            ],
            use_arrows: true,
        };
        let rs_framed = encode_control_frame(&run_strat).unwrap();
        let rs_decoded: ControlMessage = serde_json::from_slice(&rs_framed[4..]).unwrap();
        assert_eq!(rs_decoded, run_strat);
        assert!(std::str::from_utf8(&rs_framed[4..])
            .unwrap()
            .contains(r#""type":"run_stratagem""#));

        let state = ControlMessage::DockState {
            speaker_enabled: true,
            mic_enabled: false,
            camera_enabled: true,
            torch_enabled: false,
            lens: CameraLens::Front,
            media_source: Some("SPOTIFY".to_string()),
            media_title: Some("Midnight City".to_string()),
            media_artist: Some("M83".to_string()),
            media_playing: true,
            media_thumbnail_b64: Some("/9j/4AAQSkZJRg==".to_string()),
            clipboard_kind: ClipboardKind::Image,
            clipboard_preview: Some("IMAGE COPIED".to_string()),
            clipboard_image_b64: Some("/9j/2wBDAAgGBgc=".to_string()),
        };
        let framed_state = encode_control_frame(&state).unwrap();
        let state_json = std::str::from_utf8(&framed_state[4..]).unwrap();
        assert!(state_json.contains(r#""media_thumbnail_b64":"/9j/4AAQSkZJRg==""#));
        assert!(state_json.contains(r#""clipboard_image_b64":"/9j/2wBDAAgGBgc=""#));
        let decoded_state: ControlMessage = serde_json::from_slice(&framed_state[4..]).unwrap();
        assert_eq!(decoded_state, state);

        let state_no_imgs = ControlMessage::DockState {
            speaker_enabled: true,
            mic_enabled: false,
            camera_enabled: false,
            torch_enabled: false,
            lens: CameraLens::Front,
            media_source: None,
            media_title: None,
            media_artist: None,
            media_playing: false,
            media_thumbnail_b64: None,
            clipboard_kind: ClipboardKind::Empty,
            clipboard_preview: None,
            clipboard_image_b64: None,
        };
        let framed_no_imgs = encode_control_frame(&state_no_imgs).unwrap();
        let no_imgs_json = std::str::from_utf8(&framed_no_imgs[4..]).unwrap();
        assert!(!no_imgs_json.contains("media_thumbnail_b64"));
        assert!(!no_imgs_json.contains("clipboard_image_b64"));
        let decoded_no_imgs: ControlMessage =
            serde_json::from_slice(&framed_no_imgs[4..]).unwrap();
        assert_eq!(decoded_no_imgs, state_no_imgs);

        let sync = ControlMessage::SyncDockMacros {
            macros: vec![
                DockMacroButton {
                    id: "macro-1".to_string(),
                    label: "MUTE DC".to_string(),
                    sublabel: "CTRL+SHIFT+M".to_string(),
                    accent: DockMacroAccent::Amber,
                },
                DockMacroButton {
                    id: "macro-2".to_string(),
                    label: "SPOTIFY".to_string(),
                    sublabel: "LAUNCH".to_string(),
                    accent: DockMacroAccent::Live,
                },
            ],
        };
        let sync_framed = encode_control_frame(&sync).unwrap();
        let sync_decoded: ControlMessage = serde_json::from_slice(&sync_framed[4..]).unwrap();
        assert_eq!(sync_decoded, sync);
        assert!(std::str::from_utf8(&sync_framed[4..])
            .unwrap()
            .contains(r#""type":"sync_dock_macros""#));

        let run_macro = ControlMessage::RunCustomMacro {
            id: "macro-1".to_string(),
        };
        let rm_framed = encode_control_frame(&run_macro).unwrap();
        let rm_decoded: ControlMessage = serde_json::from_slice(&rm_framed[4..]).unwrap();
        assert_eq!(rm_decoded, run_macro);
        assert!(std::str::from_utf8(&rm_framed[4..])
            .unwrap()
            .contains(r#""type":"run_custom_macro""#));
    }

    #[test]
    fn dock_state_image_fields_are_optional_and_backward_compatible() {
        let legacy_dock_state = r#"{"type":"dock_state","speaker_enabled":true,"mic_enabled":false,"camera_enabled":true,"torch_enabled":false,"lens":"front","media_source":"SPOTIFY","media_title":"Midnight City","media_artist":"M83","media_playing":true,"clipboard_kind":"text","clipboard_preview":"hello"}"#;
        let decoded: ControlMessage = serde_json::from_str(legacy_dock_state).unwrap();
        assert_eq!(
            decoded,
            ControlMessage::DockState {
                speaker_enabled: true,
                mic_enabled: false,
                camera_enabled: true,
                torch_enabled: false,
                lens: CameraLens::Front,
                media_source: Some("SPOTIFY".to_string()),
                media_title: Some("Midnight City".to_string()),
                media_artist: Some("M83".to_string()),
                media_playing: true,
                media_thumbnail_b64: None,
                clipboard_kind: ClipboardKind::Text,
                clipboard_preview: Some("hello".to_string()),
                clipboard_image_b64: None,
            }
        );
    }

    #[test]
    fn auth_handshake_app_version_is_optional_and_backward_compatible() {
        let legacy_init = r#"{"type":"auth_init","protocol_version":2,"client_id":"pc1","host_name":"PC","client_eph_pub":"AA","client_nonce":"BB","has_psk":false}"#;
        let dec_init: ControlMessage = serde_json::from_str(legacy_init).unwrap();
        assert_eq!(
            dec_init,
            ControlMessage::AuthInit {
                protocol_version: 2,
                client_id: "pc1".to_string(),
                host_name: "PC".to_string(),
                client_eph_pub: "AA".to_string(),
                client_nonce: "BB".to_string(),
                has_psk: false,
                app_version: None,
            }
        );

        let v2_ok = ControlMessage::AuthOk {
            server_proof: "PP".to_string(),
            device_name: "Infinix".to_string(),
            android_api: 36,
            native_sample_rate: 48000,
            native_burst_frames: 192,
            speaker_udp_port: 49201,
            upstream_udp_port: 49202,
            app_version: Some("0.1.0".to_string()),
        };
        let framed = encode_control_frame(&v2_ok).unwrap();
        let dec_ok: ControlMessage = serde_json::from_slice(&framed[4..]).unwrap();
        assert_eq!(dec_ok, v2_ok);
    }

    #[test]
    fn video_reassembler_slab_reuses_without_reallocation_across_frames() {
        let mut r = VideoReassembler::new();
        let initial_cap = r.slab.capacity();
        assert!(initial_cap >= INITIAL_VIDEO_SLAB_CAPACITY);

        let mut seq = 1u32;
        for frame_id in 1..=5u16 {
            let payload: Vec<u8> = (0..(5000 + frame_id as usize * 317))
                .map(|i| ((i + frame_id as usize * 13) % 251) as u8)
                .collect();
            let frags = fragment_video_frame(
                frame_id,
                &mut seq,
                frame_id as u64 * 33_333,
                frame_id % 2 == 1,
                frame_id == 4,
                &payload,
                MAX_UDP_VIDEO_PAYLOAD,
            );
            // Reverse order on odd frames (with duplicate fragment), in-order on even frames
            let order: Vec<usize> = if frame_id % 2 == 1 {
                let mut v: Vec<usize> = (0..frags.len()).rev().collect();
                v.insert(1, frags.len() - 1); // duplicate first-arrived fragment
                v
            } else {
                (0..frags.len()).collect()
            };

            let mut got = None;
            for idx in order {
                let pkt = &frags[idx];
                let mh = MediaHeader::decode(&pkt[..MEDIA_HEADER_LEN]).unwrap();
                let fh = VideoFragHeader::decode(
                    &pkt[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN],
                )
                .unwrap();
                let data = &pkt[MEDIA_HEADER_LEN + VIDEO_FRAG_HEADER_LEN..];
                if let ReassembleOutcome::Complete(f) = r.push(&mh, &fh, data) {
                    got = Some(f);
                }
            }
            let frame = got.expect("frame should complete");
            assert_eq!(frame.frame_id, frame_id);
            assert_eq!(frame.data, payload);
            assert_eq!(
                r.slab.capacity(),
                initial_cap,
                "slab must reuse pre-allocated capacity across frames"
            );
        }
    }

    #[test]
    fn stream_id_hid_input_and_header_roundtrip() {
        assert_eq!(StreamId::try_from(6), Ok(StreamId::HidInput));
        assert_eq!(StreamId::HidInput as u8, 6);
        assert_eq!(StreamId::try_from(7), Ok(StreamId::DisplayVideo));
        assert_eq!(StreamId::DisplayVideo as u8, 7);
        assert_eq!(StreamId::try_from(8), Err(ProtoError::UnknownStreamId(8)));

        let hdr = MediaHeader {
            stream_id: StreamId::HidInput,
            flags: 0,
            seq: 42,
            timestamp_us: 123_456_789,
        };
        let bytes = hdr.to_bytes();
        assert_eq!(bytes[2], 6);
        assert_eq!(MediaHeader::decode(&bytes), Ok(hdr));

        let disp_hdr = MediaHeader {
            stream_id: StreamId::DisplayVideo,
            flags: flags::END_OR_KEYFRAME | flags::VIDEO_HEVC,
            seq: 101,
            timestamp_us: 999_888_777,
        };
        let disp_bytes = disp_hdr.to_bytes();
        assert_eq!(disp_bytes[2], 7);
        assert_eq!(MediaHeader::decode(&disp_bytes), Ok(disp_hdr));
    }

    #[test]
    fn hid_event_wire_roundtrip_all_variants() {
        // 1. MouseMove with negative and positive i16 deltas
        let mv = HidEvent::MouseMove { dx: -512, dy: 1024 };
        let mv_bytes = mv.encode();
        assert_eq!(mv_bytes, [1, 0, 0x00, 0xFE, 0x00, 0x04, 0, 0]);
        assert_eq!(HidEvent::decode(&mv_bytes), Ok(mv));

        let mv_extremes = HidEvent::MouseMove {
            dx: i16::MIN,
            dy: i16::MAX,
        };
        assert_eq!(HidEvent::decode(&mv_extremes.encode()), Ok(mv_extremes));

        // 2. MouseButton for all 5 buttons, pressed & released
        for (idx, button) in [
            (1u8, HidButton::Left),
            (2u8, HidButton::Right),
            (3u8, HidButton::Middle),
            (4u8, HidButton::X1),
            (5u8, HidButton::X2),
        ] {
            for pressed in [false, true] {
                let ev = HidEvent::MouseButton { button, pressed };
                let bytes = ev.encode();
                assert_eq!(bytes, [2, idx, u8::from(pressed), 0, 0, 0, 0, 0]);
                assert_eq!(HidEvent::decode(&bytes), Ok(ev));
            }
        }

        // 3. MouseWheel with negative vertical and horizontal scroll
        let wh = HidEvent::MouseWheel {
            delta_x: -120,
            delta_y: 240,
        };
        let wh_bytes = wh.encode();
        assert_eq!(wh_bytes, [3, 0, 0x88, 0xFF, 0xF0, 0x00, 0, 0]);
        assert_eq!(HidEvent::decode(&wh_bytes), Ok(wh));

        // 4. KeyEvent (standard & extended scancodes)
        let key_std = HidEvent::KeyEvent {
            scan: 0x1E,
            extended: false,
            pressed: true,
        };
        assert_eq!(key_std.encode(), [4, 0, 1, 0, 0x1E, 0x00, 0, 0]);
        assert_eq!(HidEvent::decode(&key_std.encode()), Ok(key_std));

        let key_ext = HidEvent::KeyEvent {
            scan: 0x48,
            extended: true,
            pressed: false,
        };
        assert_eq!(key_ext.encode(), [4, 1, 0, 0, 0x48, 0x00, 0, 0]);
        assert_eq!(HidEvent::decode(&key_ext.encode()), Ok(key_ext));

        // 5. ReleaseAll
        let rel = HidEvent::ReleaseAll;
        assert_eq!(rel.encode(), [5, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(HidEvent::decode(&rel.encode()), Ok(rel));

        // 6. MouseMoveAbs
        let abs = HidEvent::MouseMoveAbs {
            x_norm: 0x1234,
            y_norm: 0xABCD,
        };
        assert_eq!(abs.encode(), [6, 0, 0x34, 0x12, 0xCD, 0xAB, 0, 0]);
        assert_eq!(HidEvent::decode(&abs.encode()), Ok(abs));

        let abs_corners = [
            HidEvent::MouseMoveAbs { x_norm: 0, y_norm: 0 },
            HidEvent::MouseMoveAbs {
                x_norm: u16::MAX,
                y_norm: u16::MAX,
            },
        ];
        for ev in abs_corners {
            assert_eq!(HidEvent::decode(&ev.encode()), Ok(ev));
        }

        // 7. TouchContact (all 4 phases)
        for (phase_byte, phase) in [
            (1u8, TouchPhase::Down),
            (2u8, TouchPhase::Move),
            (3u8, TouchPhase::Up),
            (4u8, TouchPhase::Cancel),
        ] {
            let ev = HidEvent::TouchContact {
                contact_id: 2,
                phase,
                x_norm: 0x1234,
                y_norm: 0xABCD,
            };
            assert_eq!(ev.encode(), [7, 2, phase_byte, 0, 0x34, 0x12, 0xCD, 0xAB]);
            assert_eq!(HidEvent::decode(&ev.encode()), Ok(ev));
        }
        assert_eq!(
            HidEvent::decode(&[7, 0, 99, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(99))
        );
    }

    #[test]
    fn hid_event_decode_rejects_invalid_packets() {
        // Too short
        assert_eq!(
            HidEvent::decode(&[1, 0, 0, 0, 0, 0, 0]),
            Err(ProtoError::TooShort {
                expected: HID_PACKET_LEN,
                actual: 7,
            })
        );
        // Unknown kind & invalid touch phase
        assert_eq!(
            HidEvent::decode(&[0, 0, 0, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(0))
        );
        assert_eq!(
            HidEvent::decode(&[7, 0, 0, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(0))
        );
        assert_eq!(
            HidEvent::decode(&[8, 0, 0, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(8))
        );
        // Invalid mouse button
        assert_eq!(
            HidEvent::decode(&[2, 0, 1, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(0))
        );
        assert_eq!(
            HidEvent::decode(&[2, 6, 1, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(6))
        );
        // Invalid mouse pressed byte
        assert_eq!(
            HidEvent::decode(&[2, 1, 2, 0, 0, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(2))
        );
        // Invalid key extended flag (non-bit0)
        assert_eq!(
            HidEvent::decode(&[4, 2, 1, 0, 0x1E, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(2))
        );
        // Invalid key pressed byte
        assert_eq!(
            HidEvent::decode(&[4, 1, 3, 0, 0x48, 0, 0, 0]),
            Err(ProtoError::InvalidHidEvent(3))
        );
    }

    #[test]
    fn control_message_input_text_json_roundtrip() {
        let msg = ControlMessage::InputText {
            text: "Hello, NectAda! 🚀\nLine 2\tOK".to_string(),
        };
        let framed = encode_control_frame(&msg).unwrap();
        let json = std::str::from_utf8(&framed[4..]).unwrap();
        assert!(json.contains(r#""type":"input_text""#));
        let decoded: ControlMessage = serde_json::from_slice(&framed[4..]).unwrap();
        assert_eq!(decoded, msg);
    }

    #[test]
    fn display_presets_and_control_messages_roundtrip() {
        assert_eq!(DisplayResolutionPreset::Fhd16x9.dimensions(), (1920, 1080));
        assert_eq!(DisplayResolutionPreset::Hd16x9.dimensions(), (1280, 720));
        assert_eq!(DisplayResolutionPreset::Phone20x9.dimensions(), (2400, 1080));
        assert_eq!(DisplayResolutionPreset::Phone20x9Lite.dimensions(), (1600, 720));

        assert_eq!(DisplayBitratePreset::Lite.bitrate_bps(), 10_000_000);
        assert_eq!(DisplayBitratePreset::Balanced.bitrate_bps(), 20_000_000);
        assert_eq!(DisplayBitratePreset::High.bitrate_bps(), 35_000_000);

        assert_eq!(
            serde_json::to_string(&DisplayResolutionPreset::Phone20x9Lite).unwrap(),
            "\"phone20x9_lite\""
        );
        assert_eq!(
            serde_json::to_string(&DisplayBitratePreset::Balanced).unwrap(),
            "\"balanced\""
        );

        let cfg = ControlMessage::ConfigureDisplay {
            enabled: true,
            width: 2160,
            height: 1080,
            fps: 60,
            codec: VideoCodec::Hevc,
            bitrate_bps: 20_000_000,
        };
        let cfg_framed = encode_control_frame(&cfg).unwrap();
        let cfg_json = std::str::from_utf8(&cfg_framed[4..]).unwrap();
        assert!(cfg_json.contains(r#""type":"configure_display""#));
        assert_eq!(
            serde_json::from_slice::<ControlMessage>(&cfg_framed[4..]).unwrap(),
            cfg
        );

        let kf = ControlMessage::RequestDisplayKeyframe;
        let kf_framed = encode_control_frame(&kf).unwrap();
        let kf_json = std::str::from_utf8(&kf_framed[4..]).unwrap();
        assert!(kf_json.contains(r#""type":"request_display_keyframe""#));
        assert_eq!(
            serde_json::from_slice::<ControlMessage>(&kf_framed[4..]).unwrap(),
            kf
        );

        let active = ControlMessage::SetDisplayActive { enabled: false };
        let active_framed = encode_control_frame(&active).unwrap();
        let active_json = std::str::from_utf8(&active_framed[4..]).unwrap();
        assert!(active_json.contains(r#""type":"set_display_active""#));
        assert_eq!(
            serde_json::from_slice::<ControlMessage>(&active_framed[4..]).unwrap(),
            active
        );
    }
}
