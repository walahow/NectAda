//! Authenticated & end-to-end encrypted transport abstraction for NectAda Protocol v2:
//! - Control plane (`TCP :49200`): Ephemeral P-256 ECDH + PIN/PSK mutual auth -> AES-256-GCM
//! - Media plane (`AdbUsbTransport` over `TCP_NODELAY :49201` and `LanUdpTransport` over DSCP EF UDP):
//!   every packet is authenticated & encrypted with AES-256-GCM + 64-packet anti-replay window.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket as StdUdpSocket};
use std::path::PathBuf;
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
    encode_control_frame, flags, AuthMode, ControlMessage, MediaHeader, StreamId, VideoFragHeader,
    CONTROL_PORT, MAX_USB_VIDEO_FRAME_BYTES, MEDIA_HEADER_LEN, MEDIA_SPEAKER_PORT,
    MEDIA_UPSTREAM_PORT, MEDIA_VIDEO_USB_PORT, PROTOCOL_VERSION, VIDEO_FRAG_HEADER_LEN,
};
use parking_lot::Mutex;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{tcp::OwnedReadHalf, tcp::OwnedWriteHalf, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::discovery::{is_allowed_lan_ip, validate_adb_serial};
use crate::trust::TrustStore;

/// DSCP Expedited Forwarding (EF = 46 << 2 = 0xB8) for WMM Voice priority over Wi-Fi.
pub const DSCP_EF_TOS: u32 = 0xB8;

/// Monotonic microsecond timestamp relative to process epoch (immune to NTP jumps).
pub fn now_micros() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Resolve and cache the `adb.exe` executable path once per process.
fn cached_adb_command() -> tokio::process::Command {
    static ADB_EXE: OnceLock<PathBuf> = OnceLock::new();
    let exe = ADB_EXE.get_or_init(|| {
        let candidates = [
            std::env::var_os("ANDROID_HOME")
                .map(|p| PathBuf::from(p).join("platform-tools").join("adb.exe")),
            std::env::var_os("ANDROID_SDK_ROOT")
                .map(|p| PathBuf::from(p).join("platform-tools").join("adb.exe")),
            std::env::var_os("LOCALAPPDATA").map(|p| {
                PathBuf::from(p)
                    .join("Android")
                    .join("Sdk")
                    .join("platform-tools")
                    .join("adb.exe")
            }),
        ];
        for candidate in candidates.into_iter().flatten() {
            if candidate.is_file() {
                return candidate;
            }
        }
        PathBuf::from("adb")
    });
    let mut cmd = tokio::process::Command::new(exe);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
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

/// Run `adb [-s serial] forward tcp:<port> tcp:<port>` for control, media, and optional USB video ports.
pub async fn run_adb_forward(serial: Option<&str>) -> Result<()> {
    if let Some(s) = serial.filter(|s| !s.is_empty()) {
        validate_adb_serial(s)?;
    }
    for port in [CONTROL_PORT, MEDIA_SPEAKER_PORT] {
        let mut cmd = cached_adb_command();
        if let Some(s) = serial.filter(|s| !s.is_empty()) {
            cmd.args(["-s", s]);
        }
        let spec = format!("tcp:{port}");
        cmd.args(["forward", &spec, &spec]);
        let output = cmd
            .output()
            .await
            .context("failed to invoke `adb forward` (is platform-tools in PATH?)")?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("adb forward {spec} failed: {}", stderr.trim());
        }
    }
    // Dedicated USB video pipe (:49203) is opportunistic so older Android builds still connect cleanly.
    let mut video_cmd = cached_adb_command();
    if let Some(s) = serial.filter(|s| !s.is_empty()) {
        video_cmd.args(["-s", s]);
    }
    let video_spec = format!("tcp:{MEDIA_VIDEO_USB_PORT}");
    video_cmd.args(["forward", &video_spec, &video_spec]);
    match video_cmd.output().await {
        Ok(output) if !output.status.success() => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            warn!(
                "optional adb forward {video_spec} failed (falling back to :{MEDIA_SPEAKER_PORT}): {}",
                stderr.trim()
            );
        }
        Err(err) => {
            warn!("optional adb forward {video_spec} error (falling back to :{MEDIA_SPEAKER_PORT}): {err}");
        }
        Ok(_) => {}
    }
    Ok(())
}

/// Remove `adb forward` tunnels for NectAda ports on disconnect/exit (H-04).
pub async fn remove_adb_forward(serial: Option<&str>) {
    if let Some(s) = serial.filter(|s| !s.is_empty()) {
        if validate_adb_serial(s).is_err() {
            return;
        }
    }
    for port in [CONTROL_PORT, MEDIA_SPEAKER_PORT, MEDIA_VIDEO_USB_PORT] {
        let mut cmd = cached_adb_command();
        if let Some(s) = serial.filter(|s| !s.is_empty()) {
            cmd.args(["-s", s]);
        }
        let spec = format!("tcp:{port}");
        cmd.args(["forward", "--remove", &spec]);
        let _ = cmd.output().await;
    }
}

/// Bind a UDP socket with DSCP EF (`IP_TOS = 0xB8`) and low-latency nonblocking mode.
fn bind_dscp_udp(port: u16) -> Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .context("socket2 UDP create failed")?;
    if let Err(err) = socket.set_tos(DSCP_EF_TOS) {
        warn!("could not set IP_TOS=0xB8 (DSCP EF) on UDP socket: {err}");
    }
    let _ = socket.set_recv_buffer_size(2 * 1024 * 1024);
    let _ = socket.set_send_buffer_size(512 * 1024);
    socket.set_nonblocking(true)?;
    socket
        .bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port).into())
        .with_context(|| format!("UDP bind :{port} failed"))?;
    let std_sock: StdUdpSocket = socket.into();
    UdpSocket::from_std(std_sock).context("tokio UdpSocket::from_std failed")
}

/// Shared handle wrapping active control + media channels for either USB or Wi-Fi.
pub struct ActiveTransport {
    pub is_usb: bool,
    pub control_tx: mpsc::Sender<ControlMessage>,
    pub media_tx: mpsc::Sender<Vec<u8>>,
    pub ping_sent_at: Arc<Mutex<Option<(u32, Instant)>>>,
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
    pub device_id: String,
    pub device_name: String,
    pub android_api: u32,
    pub tx_bytes: Arc<AtomicU64>,
    pub rx_bytes: Arc<AtomicU64>,
    pub rtt_ms_bits: Arc<AtomicU32>,
    pub jitter_ms_bits: Arc<AtomicU32>,
    pub dropped_video_frags: Arc<AtomicU64>,
    pub tasks: Vec<tokio::task::JoinHandle<()>>,
}

/// Directly demux an in-place decrypted upstream media frame to the Mic, Video, or Pong
/// consumer without an intermediate Tokio channel hop or demux task.
#[allow(clippy::too_many_arguments)]
fn dispatch_decrypted_upstream(
    hdr: MediaHeader,
    body: &[u8],
    mic_tx: &mpsc::Sender<(bool, bool, Vec<u8>)>,
    vid_tx: &mpsc::Sender<(MediaHeader, VideoFragHeader, Vec<u8>)>,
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
        _ => {}
    }
}

struct HandshakeOutcome {
    device_id: String,
    device_name: String,
    android_api: u32,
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

    let (server_proof_b64, device_name, android_api) = match auth_resp {
        ControlMessage::AuthOk {
            server_proof,
            device_name,
            android_api,
            ..
        } => (server_proof, device_name, android_api),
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
) -> Vec<tokio::task::JoinHandle<()>> {
    let t_write = tokio::spawn(async move {
        while let Some(msg) = ctrl_out_rx.recv().await {
            if let Err(err) = write_encrypted_control_frame(&mut writer, &mut tx_cipher, &msg).await
            {
                warn!("encrypted control TCP write task exited: {err:#}");
                break;
            }
        }
    });

    let t_read = tokio::spawn(async move {
        loop {
            match read_encrypted_control_frame(&mut reader, &mut rx_cipher).await {
                Ok(msg) => {
                    if ctrl_in_tx.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    info!("encrypted control TCP read task exited: {err:#}");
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

/// Wired USB transport over `adb forward` using authenticated & encrypted `TCP_NODELAY`.
pub struct AdbUsbTransport;

impl AdbUsbTransport {
    pub async fn connect(
        serial: Option<String>,
        trust_store: &Mutex<TrustStore>,
        pairing_pin: Option<String>,
    ) -> Result<ConnectedSession> {
        run_adb_forward(serial.as_deref()).await?;

        let ctrl_stream = TcpStream::connect(("127.0.0.1", CONTROL_PORT))
            .await
            .context("USB control TCP :49200 connect failed")?;
        ctrl_stream.set_nodelay(true)?;
        let (mut ctrl_r, mut ctrl_w) = ctrl_stream.into_split();
        let hs = authenticated_control_handshake(
            &mut ctrl_r,
            &mut ctrl_w,
            trust_store,
            pairing_pin.as_deref(),
            MEDIA_UPSTREAM_PORT,
        )
        .await?;

        let media_stream = TcpStream::connect(("127.0.0.1", MEDIA_SPEAKER_PORT))
            .await
            .context("USB media TCP :49201 connect failed")?;
        media_stream.set_nodelay(true)?;
        let (media_r_raw, mut media_w) = media_stream.into_split();
        let mut media_r = BufReader::with_capacity(64 * 1024, media_r_raw);

        let tx_cipher = Arc::new(MediaCipher::new_client(&hs.session_keys));
        let mut rx_cipher = MediaCipher::new_client(&hs.session_keys);

        // Immediately send an AEAD-sealed Ping(seq=0) in a single coalesced write so Android
        // cryptographically verifies this USB media TCP connection belongs to the active session!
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

        let (ctrl_out_tx, ctrl_out_rx) = mpsc::channel(64);
        let (ctrl_in_tx, ctrl_in_rx) = mpsc::channel(64);
        let (media_out_tx, mut media_out_rx) = mpsc::channel::<Vec<u8>>(128);
        let (mic_tx, mic_rx) = mpsc::channel::<(bool, bool, Vec<u8>)>(64);
        let (vid_tx, vid_rx) = mpsc::channel::<(MediaHeader, VideoFragHeader, Vec<u8>)>(128);
        let tx_bytes = Arc::new(AtomicU64::new(0));
        let rx_bytes = Arc::new(AtomicU64::new(0));
        let rtt_ms_bits = Arc::new(AtomicU32::new(0));
        let jitter_ms_bits = Arc::new(AtomicU32::new(0));
        let dropped_video_frags = Arc::new(AtomicU64::new(0));
        let ping_sent_at = Arc::new(Mutex::new(None));

        let mut tasks = spawn_encrypted_control_tasks(
            ctrl_r,
            ctrl_w,
            hs.ctrl_tx_cipher,
            hs.ctrl_rx_cipher,
            ctrl_out_rx,
            ctrl_in_tx,
        );

        // Dual-Pipe USB Whole-Frame Video Transport (:49203, 4-byte LE length-prefixed):
        // Dedicated TCP socket isolates 1080p keyframes from 4 ms Speaker/Mic/PONG audio on :49201.
        match tokio::time::timeout(
            Duration::from_millis(500),
            TcpStream::connect(("127.0.0.1", MEDIA_VIDEO_USB_PORT)),
        )
        .await
        {
            Ok(Ok(video_stream)) => {
                let _ = video_stream.set_nodelay(true);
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
                    info!("Dedicated USB video pipe connected on 127.0.0.1:{MEDIA_VIDEO_USB_PORT}");
                    let mut video_r = BufReader::with_capacity(256 * 1024, video_r_raw);
                    let mut rx_video_cipher = MediaCipher::new_client(&hs.session_keys);
                    let v_vid_tx = vid_tx.clone();
                    let v_rx_counter = Arc::clone(&rx_bytes);
                    let v_dropped = Arc::clone(&dropped_video_frags);
                    tasks.push(tokio::spawn(async move {
                        let _keep_video_w = video_w;
                        let mut video_buf = vec![0u8; 256 * 1024];
                        loop {
                            match read_tcp_video_frame(&mut video_r, &mut video_buf).await {
                                Ok(0) => continue,
                                Ok(len) => {
                                    v_rx_counter.fetch_add((4 + len) as u64, Ordering::Relaxed);
                                    if let Ok((hdr, pt_len)) =
                                        rx_video_cipher.open_in_place(&mut video_buf[..len])
                                    {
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
            Ok(Err(err)) => {
                warn!("USB video pipe :{MEDIA_VIDEO_USB_PORT} unavailable ({err}); falling back to :{MEDIA_SPEAKER_PORT}");
            }
            Err(_) => {
                warn!("USB video pipe :{MEDIA_VIDEO_USB_PORT} connect timed out; falling back to :{MEDIA_SPEAKER_PORT}");
            }
        }

        let tx_counter = Arc::clone(&tx_bytes);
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
                if media_w.write_all(&tx_buf).await.is_err() {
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
        tasks.push(tokio::spawn(async move {
            let mut pkt_buf = vec![0u8; 4096];
            let mut rtt = RttEstimator::default();
            loop {
                match read_tcp_media_frame(&mut media_r, &mut pkt_buf).await {
                    Ok(0) => continue,
                    Ok(len) => {
                        rx_counter.fetch_add((2 + len) as u64, Ordering::Relaxed);
                        if let Ok((hdr, pt_len)) = rx_cipher.open_in_place(&mut pkt_buf[..len]) {
                            let body = &pkt_buf[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + pt_len];
                            dispatch_decrypted_upstream(
                                hdr,
                                body,
                                &mic_tx,
                                &vid_tx,
                                &rx_ping,
                                &mut rtt,
                                &rx_rtt_bits,
                                &rx_jitter_bits,
                                &rx_dropped,
                            );
                        }
                    }
                    Err(_) => break,
                }
            }
        }));

        let transport = Arc::new(ActiveTransport {
            is_usb: true,
            control_tx: ctrl_out_tx,
            media_tx: media_out_tx,
            ping_sent_at,
        });

        Ok(ConnectedSession {
            transport,
            control_rx: ctrl_in_rx,
            mic_rx,
            video_rx: vid_rx,
            device_id: hs.device_id,
            device_name: hs.device_name,
            android_api: hs.android_api,
            tx_bytes,
            rx_bytes,
            rtt_ms_bits,
            jitter_ms_bits,
            dropped_video_frags,
            tasks,
        })
    }
}

/// Low-latency Wi-Fi transport: encrypted TCP `:49200` control + AES-256-GCM DSCP EF UDP media.
pub struct LanUdpTransport;

impl LanUdpTransport {
    pub async fn connect(
        host: &str,
        control_port: u16,
        trust_store: &Mutex<TrustStore>,
        pairing_pin: Option<String>,
    ) -> Result<ConnectedSession> {
        // Security (M-04): restrict Wi-Fi connections to private LAN / link-local / loopback IP literals.
        let ip: IpAddr = host
            .trim()
            .parse()
            .with_context(|| format!("Wi-Fi host '{host}' must be a valid local LAN IP address"))?;
        if !is_allowed_lan_ip(ip) {
            bail!("Refusing Wi-Fi connection to non-LAN IP address: {ip}");
        }
        if control_port == 0 {
            bail!("invalid control port 0");
        }

        let speaker_sock = bind_dscp_udp(0)?;
        let upstream_sock = match bind_dscp_udp(MEDIA_UPSTREAM_PORT) {
            Ok(s) => s,
            Err(err) => {
                warn!("could not bind UDP :{MEDIA_UPSTREAM_PORT} ({err:#}); falling back to ephemeral port");
                bind_dscp_udp(0)?
            }
        };
        let actual_upstream_port = upstream_sock.local_addr()?.port();

        let ctrl_stream = TcpStream::connect(SocketAddr::new(ip, control_port))
            .await
            .with_context(|| format!("Wi-Fi control TCP connect to {ip}:{control_port} failed"))?;
        ctrl_stream.set_nodelay(true)?;
        let peer_ip = ctrl_stream.peer_addr()?.ip();

        let (mut ctrl_r, mut ctrl_w) = ctrl_stream.into_split();
        let hs = authenticated_control_handshake(
            &mut ctrl_r,
            &mut ctrl_w,
            trust_store,
            pairing_pin.as_deref(),
            actual_upstream_port,
        )
        .await?;

        let tx_cipher = Arc::new(MediaCipher::new_client(&hs.session_keys));
        let mut rx_cipher = MediaCipher::new_client(&hs.session_keys);
        let speaker_target = SocketAddr::new(peer_ip, MEDIA_SPEAKER_PORT);
        speaker_sock
            .connect(speaker_target)
            .await
            .with_context(|| format!("UDP connect to speaker endpoint {speaker_target} failed"))?;

        let (ctrl_out_tx, ctrl_out_rx) = mpsc::channel(64);
        let (ctrl_in_tx, ctrl_in_rx) = mpsc::channel(64);
        let (media_out_tx, mut media_out_rx) = mpsc::channel::<Vec<u8>>(128);
        let (mic_tx, mic_rx) = mpsc::channel::<(bool, bool, Vec<u8>)>(64);
        let (vid_tx, vid_rx) = mpsc::channel::<(MediaHeader, VideoFragHeader, Vec<u8>)>(128);
        let tx_bytes = Arc::new(AtomicU64::new(0));
        let rx_bytes = Arc::new(AtomicU64::new(0));
        let rtt_ms_bits = Arc::new(AtomicU32::new(0));
        let jitter_ms_bits = Arc::new(AtomicU32::new(0));
        let dropped_video_frags = Arc::new(AtomicU64::new(0));
        let ping_sent_at = Arc::new(Mutex::new(None));

        let mut tasks = spawn_encrypted_control_tasks(
            ctrl_r,
            ctrl_w,
            hs.ctrl_tx_cipher,
            hs.ctrl_rx_cipher,
            ctrl_out_rx,
            ctrl_in_tx,
        );

        let tx_counter = Arc::clone(&tx_bytes);
        tasks.push(tokio::spawn(async move {
            let mut tx_buf = Vec::with_capacity(2048);
            while let Some(pkt) = media_out_rx.recv().await {
                tx_buf.clear();
                tx_buf.extend_from_slice(&pkt);
                if tx_cipher.seal_in_place(&mut tx_buf).is_err() {
                    continue;
                }
                if let Ok(sent) = speaker_sock.send(&tx_buf).await {
                    tx_counter.fetch_add(sent as u64, Ordering::Relaxed);
                }
            }
        }));

        let rx_counter = Arc::clone(&rx_bytes);
        let rx_ping = Arc::clone(&ping_sent_at);
        let rx_rtt_bits = Arc::clone(&rtt_ms_bits);
        let rx_jitter_bits = Arc::clone(&jitter_ms_bits);
        let rx_dropped = Arc::clone(&dropped_video_frags);
        tasks.push(tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            let mut rtt = RttEstimator::default();
            loop {
                match upstream_sock.recv_from(&mut buf).await {
                    Ok((n, src)) => {
                        // Security (C-04): drop any UDP datagram not from our authenticated peer IP,
                        // AND require AES-256-GCM authentication + anti-replay check!
                        if src.ip() != peer_ip {
                            continue;
                        }
                        if let Ok((hdr, pt_len)) = rx_cipher.open_in_place(&mut buf[..n]) {
                            rx_counter.fetch_add(n as u64, Ordering::Relaxed);
                            let body = &buf[MEDIA_HEADER_LEN..MEDIA_HEADER_LEN + pt_len];
                            dispatch_decrypted_upstream(
                                hdr,
                                body,
                                &mic_tx,
                                &vid_tx,
                                &rx_ping,
                                &mut rtt,
                                &rx_rtt_bits,
                                &rx_jitter_bits,
                                &rx_dropped,
                            );
                        }
                    }
                    Err(err) => {
                        warn!("Wi-Fi upstream UDP recv error: {err}");
                        break;
                    }
                }
            }
        }));

        let transport = Arc::new(ActiveTransport {
            is_usb: false,
            control_tx: ctrl_out_tx,
            media_tx: media_out_tx,
            ping_sent_at,
        });

        Ok(ConnectedSession {
            transport,
            control_rx: ctrl_in_rx,
            mic_rx,
            video_rx: vid_rx,
            device_id: hs.device_id,
            device_name: hs.device_name,
            android_api: hs.android_api,
            tx_bytes,
            rx_bytes,
            rtt_ms_bits,
            jitter_ms_bits,
            dropped_video_frags,
            tasks,
        })
    }
}

/// Build a media-plane Ping probe packet.
pub fn build_ping_packet(seq: u32) -> Vec<u8> {
    build_media_packet(StreamId::Ping, flags::END_OR_KEYFRAME, seq, now_micros(), &[])
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
