//! Transport abstraction for NectAda control plane (`TCP :49200`) and media plane
//! (`AdbUsbTransport` over `TCP_NODELAY :49201` and `LanUdpTransport` over UDP with DSCP EF `0xB8`).

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket as StdUdpSocket};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use nectada_proto::{
    encode_control_frame, flags, ControlMessage, MediaHeader, StreamId, VideoFragHeader,
    CONTROL_PORT, MEDIA_HEADER_LEN, MEDIA_SPEAKER_PORT, MEDIA_UPSTREAM_PORT, PROTOCOL_VERSION,
    VIDEO_FRAG_HEADER_LEN,
};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{tcp::OwnedReadHalf, tcp::OwnedWriteHalf, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use parking_lot::Mutex;
use tracing::{info, warn};

/// DSCP Expedited Forwarding (EF = 46 << 2 = 0xB8) for WMM Voice priority over Wi-Fi.
pub const DSCP_EF_TOS: u32 = 0xB8;

/// Monotonic-style microsecond timestamp used in media headers and heartbeats.
pub fn now_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

/// Incoming demultiplexed media packet delivered by the transport receive loop.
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

/// Encode a media packet (`MediaHeader` + payload).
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
    let mut pkt = Vec::with_capacity(MEDIA_HEADER_LEN + payload.len());
    pkt.extend_from_slice(&hdr.to_bytes());
    pkt.extend_from_slice(payload);
    pkt
}

/// Parse a raw media datagram/frame (`MediaHeader` + payload) into an `UpstreamPacket`.
pub fn parse_upstream_packet(buf: &[u8]) -> Option<UpstreamPacket> {
    let header = MediaHeader::decode(buf).ok()?;
    let body = &buf[MEDIA_HEADER_LEN..];
    match header.stream_id {
        StreamId::MicPcm => Some(UpstreamPacket::MicPcm {
            header,
            payload: body.to_vec(),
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

/// Write a 4-byte LE length-prefixed JSON `ControlMessage` onto TCP `:49200`.
pub async fn write_control_frame(writer: &mut OwnedWriteHalf, msg: &ControlMessage) -> Result<()> {
    let framed = encode_control_frame(msg).context("failed to encode ControlMessage JSON")?;
    writer
        .write_all(&framed)
        .await
        .context("control TCP write failed")?;
    Ok(())
}

/// Read a 4-byte LE length-prefixed JSON `ControlMessage` from TCP `:49200`.
pub async fn read_control_frame(reader: &mut OwnedReadHalf) -> Result<ControlMessage> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .context("control TCP read length failed")?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > 1_048_576 {
        anyhow::bail!("invalid control frame length: {len}");
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .await
        .context("control TCP read body failed")?;
    serde_json::from_slice(&payload).context("invalid ControlMessage JSON")
}

/// Run `adb [-s serial] forward tcp:<port> tcp:<port>` for both control and media ports.
pub async fn run_adb_forward(serial: Option<&str>) -> Result<()> {
    for port in [CONTROL_PORT, MEDIA_SPEAKER_PORT] {
        let mut cmd = crate::discovery::adb_command();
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
            anyhow::bail!("adb forward {spec} failed: {}", stderr.trim());
        }
    }
    Ok(())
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
    pub upstream_rx: mpsc::Receiver<UpstreamPacket>,
    pub device_name: String,
    pub android_api: u32,
    pub tx_bytes: Arc<std::sync::atomic::AtomicU64>,
    pub rx_bytes: Arc<std::sync::atomic::AtomicU64>,
    pub tasks: Vec<tokio::task::JoinHandle<()>>,
}

/// Perform the Control TCP `:49200` `Hello`/`Welcome` handshake.
async fn control_handshake(
    reader: &mut OwnedReadHalf,
    writer: &mut OwnedWriteHalf,
) -> Result<(String, u32)> {
    let host_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "NectAda-PC".to_string());
    let welcome = ControlMessage::Welcome {
        protocol_version: PROTOCOL_VERSION,
        host_name,
        speaker_udp_port: MEDIA_SPEAKER_PORT,
        upstream_udp_port: MEDIA_UPSTREAM_PORT,
    };

    // Android sends Hello immediately upon accept; reply with Welcome.
    let hello = tokio::time::timeout(std::time::Duration::from_secs(4), read_control_frame(reader))
        .await
        .context("timed out waiting for Hello from Android")??;

    let (device_name, android_api) = match hello {
        ControlMessage::Hello {
            device_name,
            android_api,
            protocol_version,
            ..
        } => {
            if protocol_version != PROTOCOL_VERSION {
                warn!("protocol version mismatch: phone={protocol_version}, pc={PROTOCOL_VERSION}");
            }
            (device_name, android_api)
        }
        other => {
            warn!("expected Hello, got {other:?}; continuing handshake");
            ("Android Device".to_string(), 0)
        }
    };

    write_control_frame(writer, &welcome).await?;
    Ok((device_name, android_api))
}

fn spawn_control_tasks(
    mut reader: OwnedReadHalf,
    mut writer: OwnedWriteHalf,
    mut ctrl_out_rx: mpsc::Receiver<ControlMessage>,
    ctrl_in_tx: mpsc::Sender<ControlMessage>,
) -> Vec<tokio::task::JoinHandle<()>> {
    let t_write = tokio::spawn(async move {
        while let Some(msg) = ctrl_out_rx.recv().await {
            if let Err(err) = write_control_frame(&mut writer, &msg).await {
                warn!("control TCP write task exited: {err:#}");
                break;
            }
        }
    });

    let t_read = tokio::spawn(async move {
        loop {
            match read_control_frame(&mut reader).await {
                Ok(msg) => {
                    if ctrl_in_tx.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    info!("control TCP read task exited: {err:#}");
                    break;
                }
            }
        }
    });

    vec![t_write, t_read]
}

/// Wired USB transport over `adb forward` using length-prefixed `TCP_NODELAY`.
pub struct AdbUsbTransport;

impl AdbUsbTransport {
    pub async fn connect(serial: Option<String>) -> Result<ConnectedSession> {
        run_adb_forward(serial.as_deref()).await?;

        let ctrl_stream = TcpStream::connect(("127.0.0.1", CONTROL_PORT))
            .await
            .context("USB control TCP :49200 connect failed")?;
        ctrl_stream.set_nodelay(true)?;
        let (mut ctrl_r, mut ctrl_w) = ctrl_stream.into_split();
        let (device_name, android_api) = control_handshake(&mut ctrl_r, &mut ctrl_w).await?;

        let media_stream = TcpStream::connect(("127.0.0.1", MEDIA_SPEAKER_PORT))
            .await
            .context("USB media TCP :49201 connect failed")?;
        media_stream.set_nodelay(true)?;
        let (mut media_r, mut media_w) = media_stream.into_split();

        let (ctrl_out_tx, ctrl_out_rx) = mpsc::channel(64);
        let (ctrl_in_tx, ctrl_in_rx) = mpsc::channel(64);
        let (media_out_tx, mut media_out_rx) = mpsc::channel::<Vec<u8>>(128);
        let (upstream_tx, upstream_rx) = mpsc::channel(256);
        let tx_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let rx_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));

        let mut tasks = spawn_control_tasks(ctrl_r, ctrl_w, ctrl_out_rx, ctrl_in_tx);

        let tx_counter = Arc::clone(&tx_bytes);
        tasks.push(tokio::spawn(async move {
            while let Some(pkt) = media_out_rx.recv().await {
                if pkt.len() > u16::MAX as usize {
                    continue;
                }
                let len_prefix = (pkt.len() as u16).to_le_bytes();
                if media_w.write_all(&len_prefix).await.is_err()
                    || media_w.write_all(&pkt).await.is_err()
                {
                    break;
                }
                tx_counter.fetch_add((2 + pkt.len()) as u64, std::sync::atomic::Ordering::Relaxed);
            }
        }));

        let rx_counter = Arc::clone(&rx_bytes);
        tasks.push(tokio::spawn(async move {
            let mut len_buf = [0u8; 2];
            let mut pkt_buf = vec![0u8; 4096];
            loop {
                if media_r.read_exact(&mut len_buf).await.is_err() {
                    break;
                }
                let len = u16::from_le_bytes(len_buf) as usize;
                if len < MEDIA_HEADER_LEN {
                    continue;
                }
                if pkt_buf.len() < len {
                    pkt_buf.resize(len, 0);
                }
                if media_r.read_exact(&mut pkt_buf[..len]).await.is_err() {
                    break;
                }
                rx_counter.fetch_add((2 + len) as u64, std::sync::atomic::Ordering::Relaxed);
                if let Some(up) = parse_upstream_packet(&pkt_buf[..len]) {
                    let _ = upstream_tx.try_send(up);
                }
            }
        }));

        let transport = Arc::new(ActiveTransport {
            is_usb: true,
            control_tx: ctrl_out_tx,
            media_tx: media_out_tx,
            ping_sent_at: Arc::new(Mutex::new(None)),
        });

        Ok(ConnectedSession {
            transport,
            control_rx: ctrl_in_rx,
            upstream_rx,
            device_name,
            android_api,
            tx_bytes,
            rx_bytes,
            tasks,
        })
    }
}

/// Low-latency Wi-Fi transport: TCP `:49200` control + DSCP EF UDP media sockets.
pub struct LanUdpTransport;

impl LanUdpTransport {
    pub async fn connect(host: &str, control_port: u16) -> Result<ConnectedSession> {
        let addr_str = format!("{host}:{control_port}");
        let ctrl_stream = TcpStream::connect(&addr_str)
            .await
            .with_context(|| format!("Wi-Fi control TCP connect to {addr_str} failed"))?;
        ctrl_stream.set_nodelay(true)?;
        let peer_ip = ctrl_stream.peer_addr()?.ip();

        let (mut ctrl_r, mut ctrl_w) = ctrl_stream.into_split();
        let (device_name, android_api) = control_handshake(&mut ctrl_r, &mut ctrl_w).await?;

        let speaker_sock = bind_dscp_udp(0)?;
        let upstream_sock = match bind_dscp_udp(MEDIA_UPSTREAM_PORT) {
            Ok(s) => s,
            Err(err) => {
                warn!("could not bind UDP :{MEDIA_UPSTREAM_PORT} ({err:#}); falling back to ephemeral port");
                bind_dscp_udp(0)?
            }
        };
        let speaker_target = SocketAddr::new(peer_ip, MEDIA_SPEAKER_PORT);

        let (ctrl_out_tx, ctrl_out_rx) = mpsc::channel(64);
        let (ctrl_in_tx, ctrl_in_rx) = mpsc::channel(64);
        let (media_out_tx, mut media_out_rx) = mpsc::channel::<Vec<u8>>(128);
        let (upstream_tx, upstream_rx) = mpsc::channel(256);
        let tx_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let rx_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));

        let mut tasks = spawn_control_tasks(ctrl_r, ctrl_w, ctrl_out_rx, ctrl_in_tx);

        let tx_counter = Arc::clone(&tx_bytes);
        tasks.push(tokio::spawn(async move {
            while let Some(pkt) = media_out_rx.recv().await {
                if let Ok(sent) = speaker_sock.send_to(&pkt, speaker_target).await {
                    tx_counter.fetch_add(sent as u64, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }));

        let rx_counter = Arc::clone(&rx_bytes);
        tasks.push(tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            loop {
                match upstream_sock.recv_from(&mut buf).await {
                    Ok((n, _)) => {
                        rx_counter.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
                        if let Some(up) = parse_upstream_packet(&buf[..n]) {
                            let _ = upstream_tx.try_send(up);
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
            ping_sent_at: Arc::new(Mutex::new(None)),
        });

        Ok(ConnectedSession {
            transport,
            control_rx: ctrl_in_rx,
            upstream_rx,
            device_name,
            android_api,
            tx_bytes,
            rx_bytes,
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
}
