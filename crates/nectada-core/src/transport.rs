//! Authenticated & end-to-end encrypted transport abstraction for NectAda Protocol v2:
//! - Control plane (`TCP :49200`): Ephemeral P-256 ECDH + PIN/PSK mutual auth -> AES-256-GCM
//! - Media plane (`UsbTetherTransport` over dual-pipe `TCP_NODELAY :49201/:49203`):
//!   every packet is authenticated & encrypted with AES-256-GCM + 64-packet anti-replay window.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use nectada_proto::crypto::{
    b64_decode_fixed, b64_encode, compute_transcript_hash, derive_pin_credential, random_bytes,
    ControlCipher, EphemeralKeyPair, MediaCipher, SessionKeys, DIR_CLIENT_TO_SERVER,
    DIR_SERVER_TO_CLIENT, GCM_TAG_LEN, P256_UNCOMPRESSED_PUB_LEN, RANDOM_NONCE_LEN,
};
use nectada_proto::{
    encode_control_frame, flags, AuthMode, ControlMessage, HidEvent, MediaHeader, StreamId,
    VideoFragHeader, MAX_USB_VIDEO_FRAME_BYTES, MEDIA_HEADER_LEN, MEDIA_SPEAKER_PORT,
    MEDIA_UPSTREAM_PORT, MEDIA_VIDEO_USB_PORT, PROTOCOL_VERSION, VIDEO_FRAG_HEADER_LEN,
};
use parking_lot::Mutex;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{tcp::OwnedReadHalf, tcp::OwnedWriteHalf, TcpStream};
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};

use crate::discovery::is_allowed_lan_ip;
use crate::trust::TrustStore;

/// Monotonic microsecond timestamp relative to process epoch (immune to NTP jumps).
pub fn now_micros() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Incoming demultiplexed & authenticated media packet delivered by the transport receive loop.
#[derive(Debug, Clone)]
pub enum UpstreamPacket {
    MicPcm {
        header: MediaHeader,
        payload: Vec<u8>,
    },
    VideoFrag {
        header: MediaHeader,
        frag: VideoFragHeader,
        payload: Vec<u8>,
    },
    Pong {
        header: MediaHeader,
    },
    HidInput {
        header: MediaHeader,
        event: HidEvent,
    },
}

/// EWMA RTT and RFC 3550-style jitter estimator driven by media-plane Ping/Pong probes.
#[derive(Debug, Clone, Default)]
pub struct RttEstimator {
    rtt_ms: f32,
    jitter_ms: f32,
    last_rtt_ms: Option<f32>,
}

impl RttEstimator {
    pub fn record_sample(&mut self, rtt_ms: f32) {
        let sample = rtt_ms.max(0.0);
        if let Some(prev) = self.last_rtt_ms {
            let diff = (sample - prev).abs();
            self.jitter_ms = if self.jitter_ms == 0.0 {
                diff
            } else {
                self.jitter_ms + (diff - self.jitter_ms) / 16.0
            };
            self.rtt_ms = self.rtt_ms * 0.8 + sample * 0.2;
        } else {
            self.rtt_ms = sample;
            self.jitter_ms = 0.0;
        }
        self.last_rtt_ms = Some(sample);
    }

    pub fn rtt_ms(&self) -> f32 {
        self.rtt_ms
    }

    pub fn jitter_ms(&self) -> f32 {
        self.jitter_ms
    }
}

/// Decoupled transport trait allowing USB, Wi-Fi UDP, or future transports to plug in cleanly.
pub trait Transport: Send + Sync {
    fn is_usb(&self) -> bool;
    fn send_control(&self, msg: ControlMessage) -> Result<()>;
    fn send_media_raw(&self, packet: Vec<u8>) -> Result<()>;
}

/// Encode an unencrypted media packet (`MediaHeader` + plaintext payload) with spare capacity
/// for the 16-byte AES-256-GCM tag so `MediaCipher::seal_in_place` runs with 0 reallocations.
pub fn build_media_packet(
    stream_id: StreamId,
    hdr_flags: u8,
    seq: u32,
    timestamp_us: u64,
    payload: &[u8],
) -> Vec<u8> {
    let hdr = MediaHeader {
        stream_id,
        flags: hdr_flags,
        seq,
        timestamp_us,
    };
    let mut pkt = Vec::with_capacity(MEDIA_HEADER_LEN + payload.len() + GCM_TAG_LEN);
    pkt.extend_from_slice(&hdr.to_bytes());
    pkt.extend_from_slice(payload);
    pkt
}

/// Parse an already-decrypted media header + plaintext body into an `UpstreamPacket`.
pub fn parse_decrypted_upstream(header: MediaHeader, body: Vec<u8>) -> Option<UpstreamPacket> {
    match header.stream_id {
        StreamId::MicPcm => Some(UpstreamPacket::MicPcm {
            header,
            payload: body,
        }),
        StreamId::VideoChunk => {
            if body.len() < VIDEO_FRAG_HEADER_LEN {
                return None;
            }
            let frag = VideoFragHeader::decode(&body[..VIDEO_FRAG_HEADER_LEN]).ok()?;
            Some(UpstreamPacket::VideoFrag {
                header,
                frag,
                payload: body[VIDEO_FRAG_HEADER_LEN..].to_vec(),
            })
        }
        StreamId::Pong => Some(UpstreamPacket::Pong { header }),
        StreamId::HidInput => {
            let event = HidEvent::decode(&body).ok()?;
            Some(UpstreamPacket::HidInput { header, event })
        }
        _ => None,
    }
}

/// Parse a plaintext media datagram/frame (`MediaHeader` + payload) into an `UpstreamPacket`.
pub fn parse_upstream_packet(buf: &[u8]) -> Option<UpstreamPacket> {
    let header = MediaHeader::decode(buf).ok()?;
    parse_decrypted_upstream(header, buf[MEDIA_HEADER_LEN..].to_vec())
}

/// Write a 4-byte LE length-prefixed plaintext JSON `ControlMessage` (used only during Auth handshake).
pub async fn write_control_frame(writer: &mut OwnedWriteHalf, msg: &ControlMessage) -> Result<()> {
    let framed = encode_control_frame(msg).context("failed to encode ControlMessage JSON")?;
    writer
        .write_all(&framed)
        .await
        .context("control TCP write failed")?;
    Ok(())
}

/// Read a 4-byte LE length-prefixed plaintext JSON `ControlMessage` (used only during Auth handshake).
pub async fn read_control_frame(reader: &mut OwnedReadHalf) -> Result<ControlMessage> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .context("control TCP read length failed")?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > 1_048_576 {
        bail!("invalid control frame length: {len}");
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .await
        .context("control TCP read body failed")?;
    serde_json::from_slice(&payload).context("invalid ControlMessage JSON")
}

/// Write an AES-256-GCM encrypted control frame (`[4B LE ct_len][ciphertext + 16B tag]`).
pub async fn write_encrypted_control_frame(
    writer: &mut OwnedWriteHalf,
    cipher: &mut ControlCipher,
    msg: &ControlMessage,
) -> Result<()> {
    let json = serde_json::to_vec(msg).context("failed to serialize ControlMessage")?;
    let ct = cipher
        .encrypt(&json)
        .context("control AES-256-GCM encrypt failed")?;
    let mut out = Vec::with_capacity(4 + ct.len());
    out.extend_from_slice(&(ct.len() as u32).to_le_bytes());
    out.extend_from_slice(&ct);
    writer
        .write_all(&out)
        .await
        .context("encrypted control TCP write failed")?;
    Ok(())
}

/// Read and authenticate an AES-256-GCM encrypted control frame.
pub async fn read_encrypted_control_frame(
    reader: &mut OwnedReadHalf,
    cipher: &mut ControlCipher,
) -> Result<ControlMessage> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .context("encrypted control TCP read length failed")?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len < GCM_TAG_LEN || len > 1_048_576 + GCM_TAG_LEN {
        bail!("invalid encrypted control frame length: {len}");
    }
    let mut ct = vec![0u8; len];
    reader
        .read_exact(&mut ct)
        .await
        .context("encrypted control TCP read body failed")?;
    let pt = cipher
        .decrypt(&ct)
        .context("control frame AES-256-GCM authentication failed")?;
    serde_json::from_slice(&pt).context("invalid decrypted ControlMessage JSON")
}

/// Shared handle wrapping active control + media channels for Local-Only USB Tethering.
pub struct ActiveTransport {
    pub is_usb: bool,
    pub control_tx: mpsc::Sender<ControlMessage>,
    pub media_tx: mpsc::Sender<Vec<u8>>,
    pub display_tx: Option<mpsc::Sender<Vec<u8>>>,
    pub ping_sent_at: Arc<Mutex<Option<(u32, Instant)>>>,
}

impl ActiveTransport {
    pub fn is_closed(&self) -> bool {
        self.control_tx.is_closed() || self.media_tx.is_closed()
    }

    /// Queue a raw display video frame (`[16B MediaHeader(DisplayVideo)][Annex-B AU]`) onto
    /// the dedicated full-duplex `:49203` TCP video pipe, dropping stale frames on congestion.
    pub fn send_display_video_raw(&self, packet: Vec<u8>) -> Result<()> {
        let tx = self
            .display_tx
            .as_ref()
            .context("dedicated USB video pipe (:49203) unavailable for display streaming")?;
        tx.try_send(packet)
            .map_err(|e| anyhow::anyhow!("display video queue full or closed: {e}"))
    }
}

impl Transport for ActiveTransport {
    fn is_usb(&self) -> bool {
        self.is_usb
    }

    fn send_control(&self, msg: ControlMessage) -> Result<()> {
        self.control_tx
            .try_send(msg)
            .map_err(|e| anyhow::anyhow!("control queue full or closed: {e}"))
    }

    fn send_media_raw(&self, packet: Vec<u8>) -> Result<()> {
        self.media_tx
            .try_send(packet)
            .map_err(|e| anyhow::anyhow!("media queue full or closed: {e}"))
    }
}

/// Result of connecting either USB or Wi-Fi transport, ready for engine task spawning.
pub struct ConnectedSession {
    pub transport: Arc<ActiveTransport>,
    pub control_rx: mpsc::Receiver<ControlMessage>,
    pub mic_rx: mpsc::Receiver<(bool, bool, Vec<u8>)>,
    pub video_rx: mpsc::Receiver<(MediaHeader, VideoFragHeader, Vec<u8>)>,
    pub hid_rx: mpsc::Receiver<HidEvent>,
    pub device_id: String,
    pub device_name: String,
    pub android_api: u32,
    pub peer_app_version: Option<String>,
    pub tx_bytes: Arc<AtomicU64>,
    pub rx_bytes: Arc<AtomicU64>,
    pub rtt_ms_bits: Arc<AtomicU32>,
    pub jitter_ms_bits: Arc<AtomicU32>,
    pub dropped_video_frags: Arc<AtomicU64>,
    pub last_rx_ms: Arc<AtomicU64>,
    pub disconnect_rx: watch::Receiver<Option<String>>,
    pub tasks: Vec<tokio::task::JoinHandle<()>>,
}

fn signal_disconnect(tx: &watch::Sender<Option<String>>, reason: impl Into<String>) {
    let reason = reason.into();
    let _ = tx.send_if_modified(|cur| {
        if cur.is_none() {
            *cur = Some(reason);
            true
        } else {
            false
        }
    });
}

/// Directly demux an in-place decrypted upstream media frame to the Mic, Video, or Pong
/// consumer without an intermediate Tokio channel hop or demux task.
#[allow(clippy::too_many_arguments)]
fn dispatch_decrypted_upstream(
    hdr: MediaHeader,
    body: &[u8],
    mic_tx: &mpsc::Sender<(bool, bool, Vec<u8>)>,
    vid_tx: &mpsc::Sender<(MediaHeader, VideoFragHeader, Vec<u8>)>,
    hid_tx: &mpsc::Sender<HidEvent>,
    ping_sent_at: &Mutex<Option<(u32, Instant)>>,
    rtt: &mut RttEstimator,
    rtt_ms_bits: &AtomicU32,
    jitter_ms_bits: &AtomicU32,
    dropped_video_frags: &AtomicU64,
) {
    match hdr.stream_id {
        StreamId::MicPcm => {
            let is_24 = (hdr.flags & flags::PCM_24BIT) != 0;
            let is_stereo = (hdr.flags & flags::STEREO) != 0;
            let _ = mic_tx.try_send((is_24, is_stereo, body.to_vec()));
        }
        StreamId::VideoChunk => {
            if body.len() >= VIDEO_FRAG_HEADER_LEN {
                if let Ok(frag) = VideoFragHeader::decode(&body[..VIDEO_FRAG_HEADER_LEN]) {
                    if vid_tx
                        .try_send((hdr, frag, body[VIDEO_FRAG_HEADER_LEN..].to_vec()))
                        .is_err()
                    {
                        dropped_video_frags.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
        StreamId::Pong => {
            let sent_opt = ping_sent_at.lock().take();
            if let Some((seq, t0)) = sent_opt {
                if seq == hdr.seq {
                    rtt.record_sample(t0.elapsed().as_secs_f32() * 1000.0);
                    rtt_ms_bits.store(rtt.rtt_ms().to_bits(), Ordering::Relaxed);
                    jitter_ms_bits.store(rtt.jitter_ms().to_bits(), Ordering::Relaxed);
                }
            }
        }
        StreamId::HidInput => {
            if let Ok(event) = HidEvent::decode(body) {
                let _ = hid_tx.try_send(event);
            }
        }
        _ => {}
    }
}

struct HandshakeOutcome {
    device_id: String,
    device_name: String,
    android_api: u32,
    peer_app_version: Option<String>,
    ctrl_tx_cipher: ControlCipher,
    ctrl_rx_cipher: ControlCipher,
    session_keys: SessionKeys,
}

/// Perform Protocol v2 P-256 ECDH + PIN/PSK mutual authentication handshake,
/// then send encrypted `Welcome`.
async fn authenticated_control_handshake(
    reader: &mut OwnedReadHalf,
    writer: &mut OwnedWriteHalf,
    trust_store: &Mutex<TrustStore>,
    pairing_pin: Option<&str>,
    upstream_udp_port: u16,
) -> Result<HandshakeOutcome> {
    let host_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "NectAda-PC".to_string());
    let (client_id, has_psk) = {
        let store = trust_store.lock();
        (store.client_id().to_string(), store.has_any_psk())
    };

    let eph = EphemeralKeyPair::generate();
    let client_eph_pub = *eph.public_bytes();
    let client_nonce = random_bytes::<RANDOM_NONCE_LEN>();

    // Step 1: Send AuthInit (before Android leaks any device info!)
    let init = ControlMessage::AuthInit {
        protocol_version: PROTOCOL_VERSION,
        client_id: client_id.clone(),
        host_name: host_name.clone(),
        client_eph_pub: b64_encode(&client_eph_pub),
        client_nonce: b64_encode(&client_nonce),
        has_psk,
        app_version: Some(env!("CARGO_PKG_VERSION").to_string()),
    };
    write_control_frame(writer, &init).await?;

    // Step 2: Receive AuthChallenge (or AuthError)
    let challenge = tokio::time::timeout(Duration::from_secs(5), read_control_frame(reader))
        .await
        .context("timed out waiting for AuthChallenge from Android (update Android NectAda app to v2)")??;

    let (device_id, server_eph_pub_b64, server_nonce_b64, auth_mode) = match challenge {
        ControlMessage::AuthChallenge {
            protocol_version,
            device_id,
            server_eph_pub,
            server_nonce,
            auth_mode,
        } => {
            if protocol_version != PROTOCOL_VERSION {
                bail!("protocol version mismatch: phone=v{protocol_version}, pc=v{PROTOCOL_VERSION}");
            }
            (device_id, server_eph_pub, server_nonce, auth_mode)
        }
        ControlMessage::AuthError { reason } => {
            bail!("Android rejected connection: {reason}");
        }
        other => {
            bail!("unexpected handshake message (expected AuthChallenge, got {other:?})");
        }
    };

    let server_eph_pub = b64_decode_fixed::<P256_UNCOMPRESSED_PUB_LEN>(&server_eph_pub_b64)
        .context("invalid server P-256 public key")?;
    let server_nonce = b64_decode_fixed::<RANDOM_NONCE_LEN>(&server_nonce_b64)
        .context("invalid server nonce")?;

    let credential = match auth_mode {
        AuthMode::Psk => {
            let psk_opt = { trust_store.lock().get_psk(&device_id) };
            match psk_opt {
                Some(psk) => psk,
                None => {
                    let _ = write_control_frame(
                        writer,
                        &ControlMessage::AuthError {
                            reason: "client missing local PSK".to_string(),
                        },
                    )
                    .await;
                    bail!(
                        "PIN_REQUIRED: Local pairing key for this phone is missing. Tap UNPAIR on phone or enter the 6-digit Pairing PIN."
                    );
                }
            }
        }
        AuthMode::Pin => {
            let pin = pairing_pin.map(str::trim).unwrap_or("");
            if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
                let _ = write_control_frame(
                    writer,
                    &ControlMessage::AuthError {
                        reason: "pairing PIN required".to_string(),
                    },
                )
                .await;
                bail!(
                    "PIN_REQUIRED: Enter the 6-digit Pairing PIN shown on your Android NectAda screen."
                );
            }
            // PBKDF2-HMAC-SHA256 (100,000 iters) offloaded to blocking pool (~15 ms).
            let pin_owned = pin.to_string();
            let dev_owned = device_id.clone();
            tokio::task::spawn_blocking(move || {
                derive_pin_credential(&pin_owned, &dev_owned, &server_nonce)
            })
            .await
            .context("PBKDF2 task panicked")?
        }
    };

    let shared = eph
        .diffie_hellman(&server_eph_pub)
        .context("P-256 ECDH key agreement failed")?;
    let transcript_hash = compute_transcript_hash(
        &client_id,
        &device_id,
        &client_eph_pub,
        &server_eph_pub,
        &client_nonce,
        &server_nonce,
    );
    let session_keys = SessionKeys::derive(&shared, &credential, transcript_hash);

    // Step 3: Send client mutual proof
    write_control_frame(
        writer,
        &ControlMessage::AuthVerify {
            client_proof: b64_encode(&session_keys.client_proof()),
        },
    )
    .await?;

    // Step 4: Read AuthOk (or AuthError) and verify server mutual proof in constant time
    let auth_resp = tokio::time::timeout(Duration::from_secs(6), read_control_frame(reader))
        .await
        .context("timed out waiting for AuthOk from Android")??;

    let (server_proof_b64, device_name, android_api, peer_app_version) = match auth_resp {
        ControlMessage::AuthOk {
            server_proof,
            device_name,
            android_api,
            app_version,
            ..
        } => (server_proof, device_name, android_api, app_version),
        ControlMessage::AuthError { reason } => {
            bail!("Authentication failed: {reason}");
        }
        other => {
            bail!("unexpected handshake response (expected AuthOk, got {other:?})");
        }
    };

    let server_proof = b64_decode_fixed::<32>(&server_proof_b64)
        .context("invalid server_proof encoding")?;
    session_keys
        .verify_server_proof(&server_proof)
        .context("MITM / rogue server detected: server authentication proof mismatch")?;

    // Persist newly derived 256-bit PSK only after BOTH sides proved possession of ECDH + PIN
    if auth_mode == AuthMode::Pin {
        let save_res = {
            trust_store
                .lock()
                .save_device(&device_id, &device_name, &session_keys.next_psk)
        };
        if let Err(err) = save_res {
            warn!("failed to persist paired phone PSK: {err:#}");
        }
    }

    let mut ctrl_tx_cipher = ControlCipher::new(
        &session_keys.ctrl_c2s_key,
        session_keys.session_id,
        DIR_CLIENT_TO_SERVER,
    );
    let ctrl_rx_cipher = ControlCipher::new(
        &session_keys.ctrl_s2c_key,
        session_keys.session_id,
        DIR_SERVER_TO_CLIENT,
    );

    // Step 5: Send encrypted Welcome with our actual bound UDP upstream port
    let welcome = ControlMessage::Welcome {
        protocol_version: PROTOCOL_VERSION,
        host_name,
        speaker_udp_port: MEDIA_SPEAKER_PORT,
        upstream_udp_port,
    };
    write_encrypted_control_frame(writer, &mut ctrl_tx_cipher, &welcome).await?;

    Ok(HandshakeOutcome {
        device_id,
        device_name,
        android_api,
        peer_app_version,
        ctrl_tx_cipher,
        ctrl_rx_cipher,
        session_keys,
    })
}

fn spawn_encrypted_control_tasks(
    mut reader: OwnedReadHalf,
    mut writer: OwnedWriteHalf,
    mut tx_cipher: ControlCipher,
    mut rx_cipher: ControlCipher,
    mut ctrl_out_rx: mpsc::Receiver<ControlMessage>,
    ctrl_in_tx: mpsc::Sender<ControlMessage>,
    last_rx_ms: Arc<AtomicU64>,
    disconnect_tx: watch::Sender<Option<String>>,
) -> Vec<tokio::task::JoinHandle<()>> {
    let disc_w = disconnect_tx.clone();
    let t_write = tokio::spawn(async move {
        while let Some(msg) = ctrl_out_rx.recv().await {
            if let Err(err) = write_encrypted_control_frame(&mut writer, &mut tx_cipher, &msg).await
            {
                warn!("encrypted control TCP write task exited: {err:#}");
                signal_disconnect(&disc_w, format!("control TCP write failed: {err:#}"));
                break;
            }
        }
    });

    let t_read = tokio::spawn(async move {
        loop {
            match read_encrypted_control_frame(&mut reader, &mut rx_cipher).await {
                Ok(msg) => {
                    last_rx_ms.store(crate::monotonic_ms(), Ordering::Relaxed);
                    if ctrl_in_tx.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    info!("encrypted control TCP read task exited: {err:#}");
                    signal_disconnect(&disconnect_tx, format!("control TCP closed: {err:#}"));
                    break;
                }
            }
        }
    });

    vec![t_write, t_read]
}

/// Read one 2-byte LE length-prefixed media frame from TCP, draining short/oversized frames
/// cleanly so the stream can never desynchronize (M-05).
pub async fn read_tcp_media_frame<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    pkt_buf: &mut Vec<u8>,
) -> std::io::Result<usize> {
    let mut len_buf = [0u8; 2];
    reader.read_exact(&mut len_buf).await?;
    let len = u16::from_le_bytes(len_buf) as usize;
    if len == 0 {
        return Ok(0);
    }
    if pkt_buf.len() < len {
        pkt_buf.resize(len, 0);
    }
    reader.read_exact(&mut pkt_buf[..len]).await?;
    if len < MEDIA_HEADER_LEN + GCM_TAG_LEN {
        return Ok(0);
    }
    Ok(len)
}

/// Read one 4-byte LE length-prefixed whole-frame video packet from the dedicated USB video pipe
/// (`:49203`), rejecting frames above [`MAX_USB_VIDEO_FRAME_BYTES`] and draining short frames cleanly.
pub async fn read_tcp_video_frame<R: AsyncReadExt + Unpin>(
    reader: &mut R,
    pkt_buf: &mut Vec<u8>,
) -> std::io::Result<usize> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 {
        return Ok(0);
    }
    if len > MAX_USB_VIDEO_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("oversized USB video frame: {len} bytes (max {MAX_USB_VIDEO_FRAME_BYTES})"),
        ));
    }
    if pkt_buf.len() < len {
        pkt_buf.resize(len, 0);
    }
    reader.read_exact(&mut pkt_buf[..len]).await?;
    if len < MEDIA_HEADER_LEN + GCM_TAG_LEN {
        return Ok(0);
    }
    Ok(len)
}

/// Connect a `TCP_NODELAY` stream, optionally binding the local source address to `local_bind_ip`
/// via `socket2` so packets are strictly pinned to the USB Tethering NIC at the OS socket layer.
pub(crate) async fn connect_tcp_bound(
    target: SocketAddr,
    local_bind_ip: Option<Ipv4Addr>,
    timeout: Duration,
) -> Result<TcpStream> {
    if let Some(pc_ip) = local_bind_ip {
        let target_v4 = match target {
            SocketAddr::V4(v4) => v4,
            SocketAddr::V6(_) => bail!("USB Tether local IPv4 bind requires an IPv4 target"),
        };
        let std_stream = tokio::task::spawn_blocking(move || -> Result<std::net::TcpStream> {
            let sock = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))
                .context("socket2 TCP create failed")?;
            let _ = sock.set_nodelay(true);
            sock.bind(&SocketAddrV4::new(pc_ip, 0).into()).with_context(|| {
                format!("failed to bind outbound TCP socket to USB Tether IP {pc_ip}")
            })?;
            sock.connect_timeout(&target_v4.into(), timeout)
                .with_context(|| {
                    format!("TCP connect from {pc_ip} to {target_v4} failed")
                })?;
            sock.set_nonblocking(true)
                .context("failed to set nonblocking on TCP socket")?;
            Ok(sock.into())
        })
        .await
        .context("bounded TCP connect task panicked")??;
        let stream = TcpStream::from_std(std_stream).context("tokio TcpStream::from_std failed")?;
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }

    let stream = tokio::time::timeout(timeout, TcpStream::connect(target))
        .await
        .with_context(|| format!("TCP connect to {target} timed out"))?
        .with_context(|| format!("TCP connect to {target} failed"))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Shared Dual-Pipe Encrypted TCP transport used by both `UsbTetherTransport` (direct point-to-point
/// USB NIC) and `AdbUsbTransport` (`127.0.0.1` via `adb forward`):
/// - `:49200` (or `control_port`): Protocol v2 ECDH + PIN/PSK mutual auth -> AES-256-GCM Control
/// - `:49201`: 2-byte LE framed AES-256-GCM Speaker/Mic/Ping-Pong audio pipe
/// - `:49203`: Optional dedicated 4-byte LE framed AES-256-GCM whole-frame video pipe
async fn connect_dual_pipe_tcp(
    target_ip: IpAddr,
    control_port: u16,
    local_bind_ip: Option<Ipv4Addr>,
    trust_store: &Mutex<TrustStore>,
    pairing_pin: Option<String>,
) -> Result<ConnectedSession> {
    let ctrl_addr = SocketAddr::new(target_ip, control_port);
    let ctrl_stream = connect_tcp_bound(ctrl_addr, local_bind_ip, Duration::from_secs(4))
        .await
        .with_context(|| format!("USB control TCP {ctrl_addr} connect failed"))?;
    let (mut ctrl_r, mut ctrl_w) = ctrl_stream.into_split();
    let hs = authenticated_control_handshake(
        &mut ctrl_r,
        &mut ctrl_w,
        trust_store,
        pairing_pin.as_deref(),
        MEDIA_UPSTREAM_PORT,
    )
    .await?;

    let media_addr = SocketAddr::new(target_ip, MEDIA_SPEAKER_PORT);
    let media_stream = connect_tcp_bound(media_addr, local_bind_ip, Duration::from_secs(4))
        .await
        .with_context(|| format!("USB media TCP {media_addr} connect failed"))?;
    let (media_r_raw, mut media_w) = media_stream.into_split();
    let mut media_r = BufReader::with_capacity(64 * 1024, media_r_raw);

    let tx_cipher = Arc::new(MediaCipher::new_client(&hs.session_keys));
    let mut rx_cipher = MediaCipher::new_client(&hs.session_keys);

    // Immediately send an AEAD-sealed Ping(seq=0) in a single coalesced write so Android
    // cryptographically verifies this USB media TCP connection belongs to the active session,
    // and WAIT for Android's encrypted Pong(seq=0) before marking the session connected!
    // This prevents half-open/rejected :49201 media pipes from ever showing as CONNECTED.
    let initial_ping_sent = Instant::now();
    let mut tx_buf = Vec::with_capacity(2048);
    tx_buf.extend_from_slice(&[0u8; 2]);
    tx_buf.extend_from_slice(&build_ping_packet(0));
    let auth_len = tx_cipher
        .seal_in_place_at(&mut tx_buf, 2)
        .context("failed to seal initial USB auth ping")?;
    let auth_prefix = (auth_len as u16).to_le_bytes();
    tx_buf[0] = auth_prefix[0];
    tx_buf[1] = auth_prefix[1];
    media_w.write_all(&tx_buf).await?;

    let mut init_pkt_buf = vec![0u8; 4096];
    let initial_rtt_ms = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let len = read_tcp_media_frame(&mut media_r, &mut init_pkt_buf)
                .await
                .context("USB media pipe (:49201) closed before initial Pong")?;
            if len == 0 {
                continue;
            }
            if let Ok((hdr, _pt_len)) = rx_cipher.open_in_place(&mut init_pkt_buf[..len]) {
                if hdr.stream_id == StreamId::Pong && hdr.seq == 0 {
                    return Ok::<f32, anyhow::Error>(
                        initial_ping_sent.elapsed().as_secs_f32() * 1000.0,
                    );
                }
            }
        }
    })
    .await
    .context("USB media pipe (:49201) timed out waiting for initial Pong")??;

    let (ctrl_out_tx, ctrl_out_rx) = mpsc::channel(64);
    let (ctrl_in_tx, ctrl_in_rx) = mpsc::channel(64);
    let (media_out_tx, mut media_out_rx) = mpsc::channel::<Vec<u8>>(128);
    let (mic_tx, mic_rx) = mpsc::channel::<(bool, bool, Vec<u8>)>(64);
    let (vid_tx, vid_rx) = mpsc::channel::<(MediaHeader, VideoFragHeader, Vec<u8>)>(128);
    let (hid_tx, hid_rx) = mpsc::channel::<HidEvent>(256);
    let tx_bytes = Arc::new(AtomicU64::new(0));
    let rx_bytes = Arc::new(AtomicU64::new(0));
    let rtt_ms_bits = Arc::new(AtomicU32::new(initial_rtt_ms.max(0.05).to_bits()));
    let jitter_ms_bits = Arc::new(AtomicU32::new(0));
    let dropped_video_frags = Arc::new(AtomicU64::new(0));
    let last_rx_ms = Arc::new(AtomicU64::new(crate::monotonic_ms()));
    let (disconnect_tx, disconnect_rx) = watch::channel::<Option<String>>(None);
    let ping_sent_at = Arc::new(Mutex::new(None));

    let mut tasks = spawn_encrypted_control_tasks(
        ctrl_r,
        ctrl_w,
        hs.ctrl_tx_cipher,
        hs.ctrl_rx_cipher,
        ctrl_out_rx,
        ctrl_in_tx,
        Arc::clone(&last_rx_ms),
        disconnect_tx.clone(),
    );

    // Dual-Pipe USB Whole-Frame Video Transport (:49203, 4-byte LE length-prefixed, full-duplex):
    // Dedicated TCP socket isolates Phone -> PC 1080p camera keyframes AND PC -> Phone extended display
    // video from 4 ms Speaker/Mic/PONG audio on :49201.
    let mut display_tx_opt: Option<mpsc::Sender<Vec<u8>>> = None;
    let video_addr = SocketAddr::new(target_ip, MEDIA_VIDEO_USB_PORT);
    match connect_tcp_bound(video_addr, local_bind_ip, Duration::from_millis(600)).await {
        Ok(video_stream) => {
            let (video_r_raw, mut video_w) = video_stream.into_split();
            let mut video_auth_buf = Vec::with_capacity(64);
            video_auth_buf.extend_from_slice(&[0u8; 4]);
            video_auth_buf.extend_from_slice(&build_ping_packet(1));
            let video_auth_ok = match tx_cipher.seal_in_place_at(&mut video_auth_buf, 4) {
                Ok(auth_len) => {
                    let prefix = (auth_len as u32).to_le_bytes();
                    video_auth_buf[0..4].copy_from_slice(&prefix);
                    match video_w.write_all(&video_auth_buf).await {
                        Ok(()) => true,
                        Err(err) => {
                            warn!("USB video pipe :{MEDIA_VIDEO_USB_PORT} auth write failed: {err:#}");
                            false
                        }
                    }
                }
                Err(err) => {
                    warn!("USB video pipe :{MEDIA_VIDEO_USB_PORT} auth seal failed: {err:#}");
                    false
                }
            };

            if video_auth_ok {
                info!("Dedicated full-duplex USB video pipe connected on {video_addr}");
                let (disp_out_tx, mut disp_out_rx) = mpsc::channel::<Vec<u8>>(3);
                display_tx_opt = Some(disp_out_tx);

                let v_tx_cipher = Arc::clone(&tx_cipher);
                let v_tx_counter = Arc::clone(&tx_bytes);
                tasks.push(tokio::spawn(async move {
                    let mut framed = Vec::with_capacity(256 * 1024);
                    while let Some(pkt) = disp_out_rx.recv().await {
                        if pkt.len() < MEDIA_HEADER_LEN
                            || pkt.len() + GCM_TAG_LEN > MAX_USB_VIDEO_FRAME_BYTES
                        {
                            continue;
                        }
                        framed.clear();
                        framed.extend_from_slice(&[0u8; 4]);
                        framed.extend_from_slice(&pkt);
                        let Ok(sealed_len) = v_tx_cipher.seal_in_place_at(&mut framed, 4) else {
                            continue;
                        };
                        let prefix = (sealed_len as u32).to_le_bytes();
                        framed[0..4].copy_from_slice(&prefix);
                        if let Err(err) = video_w.write_all(&framed).await {
                            warn!("USB display video TCP write (:{MEDIA_VIDEO_USB_PORT}) exited: {err}");
                            break;
                        }
                        v_tx_counter.fetch_add(framed.len() as u64, Ordering::Relaxed);
                    }
                }));

                let mut video_r = BufReader::with_capacity(256 * 1024, video_r_raw);
                let mut rx_video_cipher = MediaCipher::new_client(&hs.session_keys);
                let v_vid_tx = vid_tx.clone();
                let v_rx_counter = Arc::clone(&rx_bytes);
                let v_dropped = Arc::clone(&dropped_video_frags);
                let v_last_rx = Arc::clone(&last_rx_ms);
                tasks.push(tokio::spawn(async move {
                    let mut video_buf = vec![0u8; 256 * 1024];
                    loop {
                        match read_tcp_video_frame(&mut video_r, &mut video_buf).await {
                            Ok(0) => continue,
                            Ok(len) => {
                                v_rx_counter.fetch_add((4 + len) as u64, Ordering::Relaxed);
                                if let Ok((hdr, pt_len)) =
                                    rx_video_cipher.open_in_place(&mut video_buf[..len])
                                {
                                    v_last_rx.store(crate::monotonic_ms(), Ordering::Relaxed);
                                    if hdr.stream_id == StreamId::VideoChunk
                                        && pt_len >= VIDEO_FRAG_HEADER_LEN
                                    {
                                        let body = &video_buf
                                            [MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + pt_len];
                                        if let Ok(frag) = VideoFragHeader::decode(
                                            &body[..VIDEO_FRAG_HEADER_LEN],
                                        ) {
                                            if v_vid_tx
                                                .try_send((
                                                    hdr,
                                                    frag,
                                                    body[VIDEO_FRAG_HEADER_LEN..].to_vec(),
                                                ))
                                                .is_err()
                                            {
                                                v_dropped.fetch_add(1, Ordering::Relaxed);
                                            }
                                        }
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }));
            }
        }
        Err(err) => {
            warn!("USB video pipe {video_addr} unavailable ({err:#}); falling back to :{MEDIA_SPEAKER_PORT}");
        }
    }

    let tx_counter = Arc::clone(&tx_bytes);
    let media_tx_disc = disconnect_tx.clone();
    tasks.push(tokio::spawn(async move {
        while let Some(pkt) = media_out_rx.recv().await {
            if pkt.len() < MEDIA_HEADER_LEN || pkt.len() + GCM_TAG_LEN > u16::MAX as usize {
                continue;
            }
            tx_buf.clear();
            tx_buf.extend_from_slice(&[0u8; 2]);
            tx_buf.extend_from_slice(&pkt);
            let Ok(sealed_len) = tx_cipher.seal_in_place_at(&mut tx_buf, 2) else {
                continue;
            };
            let len_prefix = (sealed_len as u16).to_le_bytes();
            tx_buf[0] = len_prefix[0];
            tx_buf[1] = len_prefix[1];
            if let Err(err) = media_w.write_all(&tx_buf).await {
                warn!("USB media TCP write task exited: {err}");
                signal_disconnect(&media_tx_disc, format!("media TCP write failed: {err}"));
                break;
            }
            tx_counter.fetch_add(tx_buf.len() as u64, Ordering::Relaxed);
        }
    }));

    let rx_counter = Arc::clone(&rx_bytes);
    let rx_ping = Arc::clone(&ping_sent_at);
    let rx_rtt_bits = Arc::clone(&rtt_ms_bits);
    let rx_jitter_bits = Arc::clone(&jitter_ms_bits);
    let rx_dropped = Arc::clone(&dropped_video_frags);
    let rx_last_rx = Arc::clone(&last_rx_ms);
    let media_rx_disc = disconnect_tx;
    tasks.push(tokio::spawn(async move {
        let mut pkt_buf = vec![0u8; 4096];
        let mut rtt = RttEstimator::default();
        rtt.record_sample(initial_rtt_ms);
        loop {
            match read_tcp_media_frame(&mut media_r, &mut pkt_buf).await {
                Ok(0) => continue,
                Ok(len) => {
                    rx_counter.fetch_add((2 + len) as u64, Ordering::Relaxed);
                    if let Ok((hdr, pt_len)) = rx_cipher.open_in_place(&mut pkt_buf[..len]) {
                        rx_last_rx.store(crate::monotonic_ms(), Ordering::Relaxed);
                        let body = &pkt_buf[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + pt_len];
                        dispatch_decrypted_upstream(
                            hdr,
                            body,
                            &mic_tx,
                            &vid_tx,
                            &hid_tx,
                            &rx_ping,
                            &mut rtt,
                            &rx_rtt_bits,
                            &rx_jitter_bits,
                            &rx_dropped,
                        );
                    }
                }
                Err(err) => {
                    info!("USB media TCP read task exited: {err}");
                    signal_disconnect(&media_rx_disc, format!("media TCP closed: {err}"));
                    break;
                }
            }
        }
    }));

    let transport = Arc::new(ActiveTransport {
        is_usb: true,
        control_tx: ctrl_out_tx,
        media_tx: media_out_tx,
        display_tx: display_tx_opt,
        ping_sent_at,
    });

    Ok(ConnectedSession {
        transport,
        control_rx: ctrl_in_rx,
        mic_rx,
        video_rx: vid_rx,
        hid_rx,
        device_id: hs.device_id,
        device_name: hs.device_name,
        android_api: hs.android_api,
        peer_app_version: hs.peer_app_version,
        tx_bytes,
        rx_bytes,
        rtt_ms_bits,
        jitter_ms_bits,
        dropped_video_frags,
        last_rx_ms,
        disconnect_rx,
        tasks,
    })
}

/// Primary wired USB transport over Local-Only USB Tethering (`Remote NDIS` / `UsbNcm`, zero ADB)
/// using Dual-Pipe AES-256-GCM `TCP_NODELAY` bound strictly to the USB NIC's local IPv4 address.
pub struct UsbTetherTransport;

impl UsbTetherTransport {
    pub async fn connect(
        host: &str,
        control_port: u16,
        local_bind_ip: Option<Ipv4Addr>,
        trust_store: &Mutex<TrustStore>,
        pairing_pin: Option<String>,
    ) -> Result<ConnectedSession> {
        let ip: IpAddr = host
            .trim()
            .parse()
            .with_context(|| format!("USB Tether host '{host}' must be a valid private IP address"))?;
        if !is_allowed_lan_ip(ip) {
            bail!("Refusing USB Tether connection to non-private IP address: {ip}");
        }
        if control_port == 0 {
            bail!("invalid control port 0");
        }
        if let Some(pc_ip) = local_bind_ip {
            if !pc_ip.is_private() && !pc_ip.is_loopback() {
                bail!("Refusing USB Tether local bind to non-private IP: {pc_ip}");
            }
            if let IpAddr::V4(target_v4) = ip {
                let pc_str = pc_ip.to_string();
                let adapters = crate::usb_tether::detect_usb_tether_adapters();
                if let Some(ad) = adapters.iter().find(|a| a.pc_ip == pc_str) {
                    if !crate::usb_tether::is_same_ipv4_subnet(pc_ip, ad.prefix_len, target_v4) {
                        bail!(
                            "Refusing USB Tether connection: target {target_v4} is outside USB adapter subnet {pc_ip}/{}",
                            ad.prefix_len
                        );
                    }
                }
            }
        }

        connect_dual_pipe_tcp(ip, control_port, local_bind_ip, trust_store, pairing_pin).await
    }
}

/// Build a media-plane Ping probe packet.
pub fn build_ping_packet(seq: u32) -> Vec<u8> {
    build_media_packet(StreamId::Ping, flags::END_OR_KEYFRAME, seq, now_micros(), &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use nectada_proto::CONTROL_PORT;

    #[test]
    fn rtt_estimator_smooths_rtt_and_jitter() {
        let mut est = RttEstimator::default();
        est.record_sample(10.0);
        assert!((est.rtt_ms() - 10.0).abs() < 1e-4);
        assert!((est.jitter_ms() - 0.0).abs() < 1e-4);

        est.record_sample(14.0);
        assert!(est.rtt_ms() > 10.0 && est.rtt_ms() < 14.0);
        assert!((est.jitter_ms() - 4.0).abs() < 1e-4);

        est.record_sample(12.0);
        assert!(est.jitter_ms() < 4.0);
    }

    #[test]
    fn parses_upstream_mic_and_pong_packets() {
        let mic_pkt = build_media_packet(StreamId::MicPcm, flags::STEREO, 7, 1234, &[1, 2, 3, 4]);
        match parse_upstream_packet(&mic_pkt).unwrap() {
            UpstreamPacket::MicPcm { header, payload } => {
                assert_eq!(header.seq, 7);
                assert_eq!(payload, vec![1, 2, 3, 4]);
            }
            other => panic!("expected MicPcm, got {other:?}"),
        }

        let pong_pkt = build_media_packet(StreamId::Pong, 0, 99, 5555, &[]);
        match parse_upstream_packet(&pong_pkt).unwrap() {
            UpstreamPacket::Pong { header } => assert_eq!(header.seq, 99),
            other => panic!("expected Pong, got {other:?}"),
        }

        let hid_ev = HidEvent::MouseMove { dx: -25, dy: 40 };
        let hid_pkt = build_media_packet(StreamId::HidInput, 0, 12, 8888, &hid_ev.encode());
        match parse_upstream_packet(&hid_pkt).unwrap() {
            UpstreamPacket::HidInput { header, event } => {
                assert_eq!(header.seq, 12);
                assert_eq!(event, hid_ev);
            }
            other => panic!("expected HidInput, got {other:?}"),
        }

        // Malformed short HidInput packet returns None cleanly
        let bad_hid = build_media_packet(StreamId::HidInput, 0, 13, 9999, &[1, 2, 3]);
        assert!(parse_upstream_packet(&bad_hid).is_none());
    }

    #[tokio::test]
    async fn tcp_media_reader_drains_short_frames_without_desync() {
        // Frame 1: malformed short frame (len = 5 bytes)
        // Frame 2: valid-length 36-byte frame
        let mut wire = Vec::new();
        wire.extend_from_slice(&5u16.to_le_bytes());
        wire.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x99]);
        let payload2 = vec![0x42u8; MEDIA_HEADER_LEN + GCM_TAG_LEN + 4];
        wire.extend_from_slice(&(payload2.len() as u16).to_le_bytes());
        wire.extend_from_slice(&payload2);

        let mut cursor = std::io::Cursor::new(wire);
        let mut buf = vec![0u8; 64];
        // First frame drained and ignored cleanly (returns 0)
        assert_eq!(read_tcp_media_frame(&mut cursor, &mut buf).await.unwrap(), 0);
        // Second frame reads aligned at exact byte boundary!
        let n = read_tcp_media_frame(&mut cursor, &mut buf).await.unwrap();
        assert_eq!(n, payload2.len());
        assert_eq!(&buf[..n], &payload2[..]);
    }

    #[tokio::test]
    async fn tcp_video_reader_handles_large_short_and_oversized_frames() {
        // Frame 1: malformed short frame (len = 7 bytes) -> drained & returns 0
        // Frame 2: valid whole-frame > 65535 bytes (90_000 bytes) -> returned intact
        // Frame 3: oversized frame (> MAX_USB_VIDEO_FRAME_BYTES) -> rejected with InvalidData
        let mut wire = Vec::new();
        wire.extend_from_slice(&7u32.to_le_bytes());
        wire.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7]);

        let large_len = 90_000usize;
        let payload2: Vec<u8> = (0..large_len).map(|i| (i % 251) as u8).collect();
        wire.extend_from_slice(&(payload2.len() as u32).to_le_bytes());
        wire.extend_from_slice(&payload2);

        let oversized_len = (MAX_USB_VIDEO_FRAME_BYTES + 1) as u32;
        wire.extend_from_slice(&oversized_len.to_le_bytes());

        let mut cursor = std::io::Cursor::new(wire);
        let mut buf = vec![0u8; 1024];

        assert_eq!(read_tcp_video_frame(&mut cursor, &mut buf).await.unwrap(), 0);

        let n = read_tcp_video_frame(&mut cursor, &mut buf).await.unwrap();
        assert_eq!(n, payload2.len());
        assert_eq!(&buf[..n], &payload2[..]);

        let err = read_tcp_video_frame(&mut cursor, &mut buf).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn tcp_bound_binds_local_interface_and_roundtrips_media_frame() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, peer) = listener.accept().await.unwrap();
            assert_eq!(peer.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
            let mut buf = vec![0u8; 128];
            let n = read_tcp_media_frame(&mut sock, &mut buf).await.unwrap();
            buf[..n].to_vec()
        });

        let mut client = connect_tcp_bound(
            addr,
            Some(Ipv4Addr::LOCALHOST),
            Duration::from_secs(2),
        )
        .await
        .expect("bound TCP connect should succeed");
        assert_eq!(client.local_addr().unwrap().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));

        let payload = vec![0x5Au8; MEDIA_HEADER_LEN + GCM_TAG_LEN + 8];
        let mut wire = Vec::with_capacity(2 + payload.len());
        wire.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        wire.extend_from_slice(&payload);
        client.write_all(&wire).await.unwrap();

        let received = server.await.unwrap();
        assert_eq!(received, payload);
    }

    #[tokio::test]
    async fn usb_tether_transport_rejects_public_ip_and_zero_port() {
        let tmp = std::env::temp_dir().join(format!(
            "nectada_tether_tr_test_{}.json",
            nectada_proto::crypto::generate_hex_id()
        ));
        let store = Mutex::new(TrustStore::load_from(tmp.clone()));

        assert!(UsbTetherTransport::connect("8.8.8.8", CONTROL_PORT, None, &store, None)
            .await
            .is_err());
        assert!(UsbTetherTransport::connect("192.168.42.129", 0, None, &store, None)
            .await
            .is_err());
        assert!(UsbTetherTransport::connect(
            "192.168.42.129",
            CONTROL_PORT,
            Some(Ipv4Addr::new(8, 8, 4, 4)),
            &store,
            None
        )
        .await
        .is_err());

        let _ = std::fs::remove_file(tmp);
    }

    #[test]
    fn send_display_video_raw_enforces_bounded_queue_and_unavailable_pipe() {
        let (ctrl_tx, _ctrl_rx) = mpsc::channel(2);
        let (media_tx, _media_rx) = mpsc::channel(2);
        let no_pipe = ActiveTransport {
            is_usb: true,
            control_tx: ctrl_tx.clone(),
            media_tx: media_tx.clone(),
            display_tx: None,
            ping_sent_at: Arc::new(Mutex::new(None)),
        };
        assert!(no_pipe.send_display_video_raw(vec![1, 2, 3]).is_err());

        let (disp_tx, mut disp_rx) = mpsc::channel(3);
        let with_pipe = ActiveTransport {
            is_usb: true,
            control_tx: ctrl_tx,
            media_tx,
            display_tx: Some(disp_tx),
            ping_sent_at: Arc::new(Mutex::new(None)),
        };
        for seq in 1..=3u32 {
            let pkt = build_media_packet(StreamId::DisplayVideo, flags::END_OR_KEYFRAME, seq, 100, &[0, 0, 0, 1, 0x65]);
            with_pipe.send_display_video_raw(pkt).unwrap();
        }
        // 4th frame drops immediately instead of blocking/queuing latency.
        assert!(with_pipe.send_display_video_raw(vec![0u8; 20]).is_err());
        assert!(disp_rx.try_recv().is_ok());
    }
}
