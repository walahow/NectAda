//! Device discovery for Local-Only USB Tethering (`Remote NDIS` / `UsbNcm`).

use std::net::IpAddr;

use anyhow::Result;
use nectada_proto::CONTROL_PORT;

use crate::{DiscoveredDevice, LinkKind};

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

/// Discover attached Android phones over Local-Only USB Tethering (`Remote NDIS` / `UsbNcm`).
pub fn discover_usb_tether() -> Vec<DiscoveredDevice> {
    crate::usb_tether::detect_usb_tether_adapters()
        .into_iter()
        .filter_map(|adapter| {
            let phone_ip = adapter.phone_ip?;
            Some(DiscoveredDevice {
                name: format!("USB Tether ({})", adapter.description),
                host: phone_ip,
                port: CONTROL_PORT,
                link_kind: LinkKind::UsbTether,
                serial: None,
                local_bind_ip: Some(adapter.pc_ip),
                local_only: Some(!adapter.has_default_gateway),
            })
        })
        .collect()
}

/// Discover attached Android phones (instant Local-Only USB Tethering adapter lookup).
pub async fn discover_all() -> Result<Vec<DiscoveredDevice>> {
    Ok(discover_usb_tether())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn validates_lan_ips() {
        assert!(is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50))));
        assert!(is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
        assert!(is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(!is_allowed_lan_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
    }
}
