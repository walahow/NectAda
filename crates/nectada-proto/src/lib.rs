use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Control channel TCP port (4-byte LE length-prefixed UTF-8 JSON).
pub const CONTROL_PORT: u16 = 49200;
/// Media port for PC -> Phone Speaker (UDP over Wi-Fi; multiplexed TCP over USB `adb forward`).
pub const MEDIA_SPEAKER_PORT: u16 = 49201;
/// Media port for Phone -> PC Mic & Video (UDP over Wi-Fi).
pub const MEDIA_UPSTREAM_PORT: u16 = 49202;
/// mDNS service type advertised by Android devices on LAN.
pub const MDNS_SERVICE_TYPE: &str = "_nectada._tcp.local.";

pub const PROTOCOL_VERSION: u16 = 1;
pub const MAGIC: [u8; 2] = *b"NA";
pub const MEDIA_HEADER_LEN: usize = 16;
pub const VIDEO_FRAG_HEADER_LEN: usize = 4;

/// Fixed 48 kHz master audio rate (matches Android AAudio native mixer).
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
/// 192 stereo frames @ 48 kHz = 4.0 ms (fits inside a single UDP MTU even at 24-bit stereo).
pub const AUDIO_FRAME_SAMPLES: usize = 192;
/// Maximum video payload per UDP fragment (fits safely under 1472 B MTU with headers).
pub const MAX_UDP_VIDEO_PAYLOAD: usize = 1350;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum StreamId {
    SpeakerPcm = 1,
    MicPcm = 2,
    VideoChunk = 3,
    Ping = 4,
    Pong = 5,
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
            other => Err(ProtoError::UnknownStreamId(other)),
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

/// Low-latency single-inflight video access-unit reassembler (never stalls on lost UDP frames).
pub struct VideoReassembler {
    active_frame_id: Option<u16>,
    timestamp_us: u64,
    is_keyframe: bool,
    is_hevc: bool,
    frag_count: u8,
    received_count: u8,
    frags: Vec<Option<Vec<u8>>>,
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
            frags: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.active_frame_id = None;
        self.received_count = 0;
        self.frag_count = 0;
        self.frags.clear();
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
        if idx < self.frags.len() && self.frags[idx].is_none() {
            self.frags[idx] = Some(payload.to_vec());
            self.received_count += 1;
        }

        let completed = if self.received_count == self.frag_count && self.frag_count > 0 {
            let total_len: usize = self
                .frags
                .iter()
                .map(|f| f.as_ref().map_or(0, Vec::len))
                .sum();
            let mut data = Vec::with_capacity(total_len);
            for slot in &mut self.frags {
                if let Some(chunk) = slot.take() {
                    data.extend_from_slice(&chunk);
                }
            }
            let frame = ReassembledFrame {
                frame_id: frag.frame_id,
                timestamp_us: self.timestamp_us,
                is_keyframe: self.is_keyframe,
                is_hevc: self.is_hevc,
                data,
            };
            self.active_frame_id = None;
            self.received_count = 0;
            self.frag_count = 0;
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
        self.active_frame_id = Some(frag.frame_id);
        self.timestamp_us = header.timestamp_us;
        self.is_keyframe = (header.flags & flags::END_OR_KEYFRAME) != 0;
        self.is_hevc = (header.flags & flags::VIDEO_HEVC) != 0;
        self.frag_count = frag.frag_count;
        self.received_count = 0;
        self.frags.clear();
        self.frags.resize(frag.frag_count as usize, None);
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
pub enum CameraLens {
    BackMain,
    BackUltrawide,
    Front,
}

/// JSON messages sent over Control TCP (:49200) with a 4-byte LE length prefix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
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
}
