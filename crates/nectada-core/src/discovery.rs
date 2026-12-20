//! Device discovery for USB (`adb devices -l`) and Wi-Fi (mDNS `_nectada._tcp.local.`),
//! plus local LAN IPv4 detection for QR pairing.

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use anyhow::{bail, Result};
use nectada_proto::{CONTROL_PORT, MDNS_SERVICE_TYPE};
use tokio::process::Command;

use crate::{DiscoveredDevice, LinkKind};

const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;

/// Returns `true` only for RFC1918 private LAN, link-local, or loopback IP addresses.
pub fn is_allowed_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
        }
    }
}

/// Validate an ADB device serial to prevent flag injection or malformed arguments.
pub fn validate_adb_serial(serial: &str) -> Result<()> {
    if serial.is_empty() || serial.len() > 64 {
        bail!("invalid ADB serial length");
    }
    if serial.starts_with('-') {
        bail!("invalid ADB serial: cannot start with '-'");
    }
    if !serial
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
    {
        bail!("invalid ADB serial: contains disallowed characters");
    }
    Ok(())
}

fn sanitize_device_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "NectAda Device".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Detect the preferred local LAN IPv4 address used to reach the internet/router.
pub fn detect_local_ipv4() -> Ipv4Addr {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        // No packet is sent on UDP connect(); OS chooses the default egress interface.
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(std::net::SocketAddr::V4(addr)) = sock.local_addr() {
                if !addr.ip().is_loopback() && !addr.ip().is_unspecified() {
                    return *addr.ip();
                }
            }
        }
    }
    Ipv4Addr::LOCALHOST
}

/// Discover attached Android phones over ADB USB and mDNS Wi-Fi.
pub async fn discover_all() -> Result<Vec<DiscoveredDevice>> {
    let (usb_res, wifi_res) = tokio::join!(discover_adb_usb(), discover_mdns_wifi(Duration::from_millis(800)));
    let mut devices = Vec::new();
    if let Ok(usb) = usb_res {
        devices.extend(usb);
    }
    if let Ok(wifi) = wifi_res {
        devices.extend(wifi);
    }
    Ok(devices)
}

/// Build an `adb` `Command` that resolves standard Android SDK locations (even when
/// Explorer hasn't refreshed PATH yet) and suppresses console window popups on Windows.
pub(crate) fn adb_command() -> Command {
    let mut exe = std::path::PathBuf::from("adb");
    let candidates = [
        std::env::var_os("ANDROID_HOME")
            .map(|p| std::path::PathBuf::from(p).join("platform-tools").join("adb.exe")),
        std::env::var_os("ANDROID_SDK_ROOT")
            .map(|p| std::path::PathBuf::from(p).join("platform-tools").join("adb.exe")),
        std::env::var_os("LOCALAPPDATA").map(|p| {
            std::path::PathBuf::from(p)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe")
        }),
    ];
    for candidate in candidates.into_iter().flatten() {
        if candidate.is_file() {
            exe = candidate;
            break;
        }
    }
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Run `adb devices -l` and return connected authorized Android devices.
pub async fn discover_adb_usb() -> Result<Vec<DiscoveredDevice>> {
    let output = adb_command()
        .args(["devices", "-l"])
        .output()
        .await;
    let Ok(output) = output else {
        return Ok(Vec::new());
    };
    if !output.status.success() {
        return Ok(Vec::new());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_adb_devices(&stdout))
}

/// Parse stdout of `adb devices -l`.
pub fn parse_adb_devices(output: &str) -> Vec<DiscoveredDevice> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        if state != "device" {
            continue;
        }
        let mut model: Option<String> = None;
        for token in parts {
            if let Some(val) = token.strip_prefix("model:") {
                model = Some(val.replace('_', " "));
            }
        }
        devices.push(DiscoveredDevice {
            name: model.unwrap_or_else(|| format!("Android ({serial})")),
            host: "127.0.0.1".to_string(),
            port: CONTROL_PORT,
            link_kind: LinkKind::Usb,
            serial: Some(serial.to_string()),
        });
    }
    devices
}

/// Send a multicast DNS PTR query for `_nectada._tcp.local.` and collect responders.
pub async fn discover_mdns_wifi(timeout: Duration) -> Result<Vec<DiscoveredDevice>> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into())?;
    let _ = socket.join_multicast_v4(&MDNS_ADDR, &Ipv4Addr::UNSPECIFIED);

    let std_sock: UdpSocket = socket.into();
    let sock = tokio::net::UdpSocket::from_std(std_sock)?;
    let query = build_mdns_ptr_query(MDNS_SERVICE_TYPE);
    let _ = sock
        .send_to(&query, SocketAddrV4::new(MDNS_ADDR, MDNS_PORT))
        .await;

    let mut devices = Vec::new();
    let mut buf = [0u8; 2048];
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        match tokio::time::timeout(deadline - now, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, peer))) => {
                if let Some(dev) = parse_mdns_response(&buf[..n], peer.ip()) {
                    let dup = devices.iter().any(|d: &DiscoveredDevice| {
                        d.link_kind == LinkKind::Wifi && d.host == dev.host && d.port == dev.port
                    });
                    if !dup {
                        devices.push(dev);
                    }
                }
            }
            _ => break,
        }
    }
    Ok(devices)
}

/// Build a minimal DNS PTR query packet for an mDNS service type.
pub fn build_mdns_ptr_query(service_type: &str) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    // Header: ID=0, Flags=0, QDCOUNT=1, AN/NS/AR=0
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]);
    for label in service_type.trim_end_matches('.').split('.') {
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0); // root label
    pkt.extend_from_slice(&12u16.to_be_bytes()); // QTYPE = PTR
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    pkt
}

/// Parse an mDNS response packet containing PTR/SRV/A records for `_nectada._tcp.local.`.
pub fn parse_mdns_response(pkt: &[u8], sender_ip: std::net::IpAddr) -> Option<DiscoveredDevice> {
    if pkt.len() < 12 {
        return None;
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    if (flags & 0x8000) == 0 {
        return None; // Not a response
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let nscount = u16::from_be_bytes([pkt[8], pkt[9]]) as usize;
    let arcount = u16::from_be_bytes([pkt[10], pkt[11]]) as usize;

    let mut offset = 12usize;
    for _ in 0..qdcount {
        let (_, next) = read_dns_name(pkt, offset)?;
        offset = next + 4;
        if offset > pkt.len() {
            return None;
        }
    }

    let mut matched = false;
    let mut name: Option<String> = None;
    let mut port = CONTROL_PORT;
    let mut ipv4: Option<Ipv4Addr> = None;

    for _ in 0..(ancount + nscount + arcount) {
        let (rr_name, next) = read_dns_name(pkt, offset)?;
        offset = next;
        if offset + 10 > pkt.len() {
            break;
        }
        let rtype = u16::from_be_bytes([pkt[offset], pkt[offset + 1]]);
        let rdlength = u16::from_be_bytes([pkt[offset + 8], pkt[offset + 9]]) as usize;
        offset += 10;
        if offset + rdlength > pkt.len() {
            break;
        }
        let rdata = &pkt[offset..offset + rdlength];
        match rtype {
            12 => {
                // PTR
                if let Some((ptr_name, _)) = read_dns_name(pkt, offset) {
                    if rr_name.to_ascii_lowercase().contains("_nectada._tcp")
                        || ptr_name.to_ascii_lowercase().contains("_nectada._tcp")
                    {
                        matched = true;
                        if let Some(instance) = ptr_name.split("._nectada._tcp").next() {
                            if !instance.is_empty() {
                                name = Some(instance.to_string());
                            }
                        }
                    }
                }
            }
            33 if rdlength >= 6 => {
                // SRV: priority(2) weight(2) port(2) target
                if rr_name.to_ascii_lowercase().contains("_nectada._tcp") {
                    matched = true;
                    port = u16::from_be_bytes([rdata[4], rdata[5]]);
                }
            }
            1 if rdlength == 4 => {
                // A record
                ipv4 = Some(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]));
            }
            _ => {}
        }
        offset += rdlength;
    }

    if !matched {
        return None;
    }

    // Security (M-04): never allow an mDNS A-record to redirect us to a different host or public IP.
    // Only trust `sender_ip` (and reject non-LAN/non-private senders).
    if !is_allowed_lan_ip(sender_ip) {
        return None;
    }
    if let Some(a_ip) = ipv4 {
        if IpAddr::V4(a_ip) != sender_ip {
            return None;
        }
    }
    if port == 0 {
        return None;
    }

    let host = sender_ip.to_string();
    let display_name = name
        .map(|n| sanitize_device_name(&n))
        .unwrap_or_else(|| format!("NectAda ({host})"));
    Some(DiscoveredDevice {
        name: display_name,
        host,
        port,
        link_kind: LinkKind::Wifi,
        serial: None,
    })
}

fn read_dns_name(pkt: &[u8], start: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut next_offset = None;
    let mut jumps = 0usize;

    loop {
        if pos >= pkt.len() || jumps > 16 {
            return None;
        }
        let len = pkt[pos];
        if len == 0 {
            if next_offset.is_none() {
                next_offset = Some(pos + 1);
            }
            break;
        } else if (len & 0xC0) == 0xC0 {
            if pos + 1 >= pkt.len() {
                return None;
            }
            if next_offset.is_none() {
                next_offset = Some(pos + 2);
            }
            let ptr = (((len & 0x3F) as usize) << 8) | pkt[pos + 1] as usize;
            pos = ptr;
            jumps += 1;
        } else {
            let l = len as usize;
            pos += 1;
            if pos + l > pkt.len() {
                return None;
            }
            labels.push(String::from_utf8_lossy(&pkt[pos..pos + l]).into_owned());
            pos += l;
        }
    }
    Some((labels.join("."), next_offset?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_output() {
        let sample = "\
List of devices attached
R5CW123456A\tdevice product:dm3q model:SM_S918B device:dm3q transport_id:2
emulator-5554\toffline transport_id:1
ABC123\tunauthorized
";
        let list = parse_adb_devices(sample);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].serial.as_deref(), Some("R5CW123456A"));
        assert_eq!(list[0].name, "SM S918B");
        assert_eq!(list[0].link_kind, LinkKind::Usb);
        assert_eq!(list[0].port, CONTROL_PORT);
    }

    #[test]
    fn mdns_query_contains_nectada_labels() {
        let q = build_mdns_ptr_query(MDNS_SERVICE_TYPE);
        assert!(q.windows(8).any(|w| w == b"_nectada"));
        assert!(q.windows(4).any(|w| w == b"_tcp"));
        assert!(q.windows(5).any(|w| w == b"local"));
    }

    #[test]
    fn mdns_response_parser_extracts_device() {
        // Craft response: header + PTR (_nectada._tcp.local -> Pixel._nectada._tcp.local) + SRV + A
        let mut pkt = vec![0u8, 0, 0x84, 0x00, 0, 0, 0, 3, 0, 0, 0, 0];
        let write_name = |buf: &mut Vec<u8>, name: &str| {
            for label in name.split('.') {
                buf.push(label.len() as u8);
                buf.extend_from_slice(label.as_bytes());
            }
            buf.push(0);
        };
        // PTR
        write_name(&mut pkt, "_nectada._tcp.local");
        pkt.extend_from_slice(&12u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let mut ptr_rdata = Vec::new();
        write_name(&mut ptr_rdata, "Pixel._nectada._tcp.local");
        pkt.extend_from_slice(&(ptr_rdata.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&ptr_rdata);
        // SRV
        write_name(&mut pkt, "Pixel._nectada._tcp.local");
        pkt.extend_from_slice(&33u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let mut srv_rdata = vec![0, 0, 0, 0];
        srv_rdata.extend_from_slice(&49200u16.to_be_bytes());
        write_name(&mut srv_rdata, "pixel.local");
        pkt.extend_from_slice(&(srv_rdata.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&srv_rdata);
        // A
        write_name(&mut pkt, "pixel.local");
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[192, 168, 1, 77]);

        let dev = parse_mdns_response(&pkt, std::net::IpAddr::V4(Ipv4Addr::new(192, 168, 1, 77)))
            .expect("should parse device");
        assert_eq!(dev.name, "Pixel");
        assert_eq!(dev.host, "192.168.1.77");
        assert_eq!(dev.port, 49200);
        assert_eq!(dev.link_kind, LinkKind::Wifi);

        // Spoofed A-record mismatching sender_ip must be rejected (M-04)
        assert!(parse_mdns_response(
            &pkt,
            std::net::IpAddr::V4(Ipv4Addr::new(192, 168, 1, 99))
        )
        .is_none());

        // Public IP sender must be rejected (M-04)
        assert!(parse_mdns_response(&pkt, std::net::IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))).is_none());
    }

    #[test]
    fn validates_adb_serial_and_lan_ips() {
        assert!(validate_adb_serial("153867056F000869").is_ok());
        assert!(validate_adb_serial("emulator-5554").is_ok());
        assert!(validate_adb_serial("-P").is_err());
        assert!(validate_adb_serial("abc;whoami").is_err());
        assert!(validate_adb_serial("").is_err());

        assert!(is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50))));
        assert!(is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
        assert!(is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(!is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
    }
}
