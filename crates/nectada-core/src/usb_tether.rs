//! Native Windows Android USB Tethering adapter detection, live route-table verification
//! (`0.0.0.0/0` & `::/0` local-only truth), pause flag management, and UAC guard installer.

use std::net::Ipv4Addr;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Installed path of the Admin-owned Local-Only USB Tethering Guard script.
pub const GUARD_SCRIPT_PATH: &str = r"C:\Program Files\NectAda\nectada_tether_guard.ps1";

/// Pause flag file checked by `nectada_tether_guard.ps1` (existence check only).
pub const GUARD_PAUSED_FLAG_PATH: &str = r"C:\ProgramData\NectAda\tether_guard_paused.flag";

#[cfg(windows)]
const EMBEDDED_INSTALL_SCRIPT: &str =
    include_str!("../../../scripts/install_tether_guard_admin.ps1");

#[cfg(windows)]
const EMBEDDED_UNINSTALL_SCRIPT: &str =
    include_str!("../../../scripts/uninstall_tether_guard_admin.ps1");

/// Active Windows Android USB Tethering network adapter with live routing-table status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbTetherAdapter {
    pub interface_index: u32,
    pub friendly_name: String,
    pub description: String,
    pub pc_ip: String,
    pub prefix_len: u8,
    pub phone_ip: Option<String>,
    pub has_default_gateway: bool,
    pub interface_metric: u32,
}

/// Aggregated USB Tethering Guard & live adapter state returned to the desktop UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbTetherStatus {
    pub guard_installed: bool,
    pub guard_paused: bool,
    pub adapters: Vec<UsbTetherAdapter>,
}

/// Driver/PnP metadata read from Windows NIC class & Enum registry keys
/// (zero subprocesses, zero Admin privileges) to identify Android USB Tethering
/// adapters even when an OEM INF hides `Remote NDIS` from `InterfaceDescription`
/// (e.g., MediaTek/Infinix `USB\VID_0E8D&PID_2004` with Developer Mode OFF).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NicDriverMetadata {
    pub driver_desc: Option<String>,
    pub device_instance_id: Option<String>,
    pub component_id: Option<String>,
    pub matching_device_id: Option<String>,
    pub inf_section: Option<String>,
    pub service: Option<String>,
    pub compatible_ids: Vec<String>,
}

const EXCLUDED_ADAPTER_TOKENS: &[&str] = &[
    "wi-fi",
    "wifi",
    "wireless",
    "realtek",
    "intel",
    "asix",
    "tp-link",
    "tplink",
    "virtual",
    "hyper-v",
    "wsl",
    "vmware",
    "tailscale",
    "wireguard",
    "zerotier",
    "bluetooth",
    "loopback",
    "tap-windows",
    "wintun",
    "nordlynx",
    "openvpn",
    "vbox",
];

fn has_excluded_adapter_token(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    !lower.is_empty() && EXCLUDED_ADAPTER_TOKENS.iter().any(|bad| lower.contains(bad))
}

/// Strictly match Windows network adapter descriptions belonging to Android USB Tethering
/// (`Remote NDIS`, `UsbNcm`, `USB NCM`, `CDC NCM`, or `RNDIS` + `USB`/`Android`/`Sharing`),
/// while explicitly rejecting Ethernet, Wi-Fi, VPN, WSL, Hyper-V, Bluetooth, and USB-GbE adapters.
pub fn is_android_usb_tether_description(desc: &str) -> bool {
    let trimmed = desc.trim();
    if trimmed.is_empty() || has_excluded_adapter_token(trimmed) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();

    if lower.contains("remote ndis")
        || lower.contains("usbncm")
        || lower.contains("usb ncm")
        || lower.contains("cdc ncm")
    {
        return true;
    }

    lower.contains("rndis")
        && (lower.contains("usb") || lower.contains("android") || lower.contains("sharing"))
}

/// Match an Android USB Tethering adapter using either its display description OR
/// its underlying Windows USB driver metadata (service, INF section, USB class ID).
/// Requires a `USB\` `DeviceInstanceID` for all metadata-based matches so PCIe/virtual/VPN
/// adapters can never match.
pub fn is_android_usb_tether_adapter(desc: &str, meta: Option<&NicDriverMetadata>) -> bool {
    if is_android_usb_tether_description(desc) {
        return true;
    }
    if has_excluded_adapter_token(desc) {
        return false;
    }
    let Some(meta) = meta else {
        return false;
    };

    if let Some(driver_desc) = meta.driver_desc.as_deref() {
        if has_excluded_adapter_token(driver_desc) {
            return false;
        }
        if is_android_usb_tether_description(driver_desc) {
            // Only accept driver_desc fallback when backed by a USB device (or unknown instance id).
            if meta
                .device_instance_id
                .as_deref()
                .map_or(true, |id| id.trim().to_ascii_lowercase().starts_with(r"usb\"))
            {
                return true;
            }
        }
    }

    // All driver/registry matches strictly require a physical USB device instance ID.
    let Some(instance_id) = meta.device_instance_id.as_deref() else {
        return false;
    };
    if !instance_id.trim().to_ascii_lowercase().starts_with(r"usb\") {
        return false;
    }

    if let Some(service) = meta.service.as_deref() {
        let s = service.trim().to_ascii_lowercase();
        const TETHER_SERVICES: &[&str] = &[
            "usbrndis6",
            "usb_rndis",
            "usbrndis",
            "rndismp",
            "rndismp6",
            "rndis",
            "usbncm",
            "cdcncm",
            "cdc_ncm",
        ];
        if TETHER_SERVICES.iter().any(|&svc| s == svc) {
            return true;
        }
    }

    if let Some(inf_section) = meta.inf_section.as_deref() {
        let sec = inf_section.trim().to_ascii_lowercase();
        if sec.contains("rndis")
            || sec.contains("usbncm")
            || sec.contains("cdcncm")
            || sec.contains("cdc_ncm")
        {
            return true;
        }
    }

    let is_tether_usb_class = |id: &str| {
        let lower = id.trim().to_ascii_lowercase();
        lower.contains("class_e0&subclass_01&prot_03") // USB RNDIS
            || lower.contains("class_02&subclass_0d&prot_00") // USB CDC NCM
            || lower.contains("class_ef&subclass_04&prot_01") // USB Misc RNDIS
    };

    if meta
        .component_id
        .as_deref()
        .is_some_and(is_tether_usb_class)
        || meta
            .matching_device_id
            .as_deref()
            .is_some_and(is_tether_usb_class)
        || meta
            .compatible_ids
            .iter()
            .any(|id| is_tether_usb_class(id))
    {
        return true;
    }

    false
}

/// Returns `true` if IPv4 addresses `a` and `b` share the same network prefix of length `prefix_len`.
pub fn is_same_ipv4_subnet(a: Ipv4Addr, prefix_len: u8, b: Ipv4Addr) -> bool {
    let mask = ipv4_prefix_mask(prefix_len);
    (u32::from(a) & mask) == (u32::from(b) & mask)
}

fn ipv4_prefix_mask(prefix_len: u8) -> u32 {
    if prefix_len == 0 {
        0
    } else if prefix_len >= 32 {
        u32::MAX
    } else {
        u32::MAX << (32 - prefix_len)
    }
}

/// Returns `true` if `candidate` is a valid peer IPv4 (phone) on the same private subnet as `pc_ip`.
pub(crate) fn is_valid_tether_peer_ipv4(
    pc_ip: Ipv4Addr,
    prefix_len: u8,
    candidate: Ipv4Addr,
) -> bool {
    if candidate == pc_ip
        || !candidate.is_private()
        || candidate.is_unspecified()
        || candidate.is_broadcast()
        || candidate.is_multicast()
        || candidate.is_loopback()
    {
        return false;
    }
    if !is_same_ipv4_subnet(pc_ip, prefix_len, candidate) {
        return false;
    }
    if prefix_len > 0 && prefix_len < 31 {
        let mask = ipv4_prefix_mask(prefix_len);
        let net = u32::from(pc_ip) & mask;
        let bcast = net | !mask;
        let c = u32::from(candidate);
        if c == net || c == bcast {
            return false;
        }
    }
    true
}

/// Return current guard installation state, pause state, and all active Android USB Tethering adapters.
pub fn get_usb_tether_status() -> UsbTetherStatus {
    #[cfg(windows)]
    let guard_installed = std::path::Path::new(GUARD_SCRIPT_PATH).is_file();
    #[cfg(not(windows))]
    let guard_installed = false;

    #[cfg(windows)]
    let guard_paused = std::path::Path::new(GUARD_PAUSED_FLAG_PATH).exists();
    #[cfg(not(windows))]
    let guard_paused = false;

    UsbTetherStatus {
        guard_installed,
        guard_paused,
        adapters: detect_usb_tether_adapters(),
    }
}

/// Pause or resume the Local-Only USB Tether Guard via `C:\ProgramData\NectAda\tether_guard_paused.flag`.
pub fn set_tether_guard_paused(paused: bool) -> Result<UsbTetherStatus> {
    #[cfg(windows)]
    {
        use anyhow::Context;
        let flag = std::path::Path::new(GUARD_PAUSED_FLAG_PATH);
        if paused {
            if let Some(parent) = flag.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
            }
            std::fs::write(flag, b"paused\n")
                .with_context(|| format!("failed to write {}", flag.display()))?;
        } else if let Err(err) = std::fs::remove_file(flag) {
            if err.kind() != std::io::ErrorKind::NotFound {
                return Err(err).with_context(|| format!("failed to remove {}", flag.display()));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = paused;

    Ok(get_usb_tether_status())
}

/// Launch `install_tether_guard_admin.ps1` elevated via UAC (`ShellExecuteExW` `"runas"`),
/// wait for completion, and return the refreshed [`UsbTetherStatus`].
pub fn launch_install_tether_guard_uac() -> Result<UsbTetherStatus> {
    #[cfg(windows)]
    {
        run_admin_script_uac_windows(
            "install_tether_guard_admin.ps1",
            EMBEDDED_INSTALL_SCRIPT,
            "nectada_install_tether_guard",
            "installer",
        )?;
        Ok(get_usb_tether_status())
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("Local-Only USB Tether Guard is only supported on Windows")
    }
}

/// Launch `uninstall_tether_guard_admin.ps1` elevated via UAC (`ShellExecuteExW` `"runas"`),
/// wait for completion, and return the refreshed [`UsbTetherStatus`].
pub fn launch_uninstall_tether_guard_uac() -> Result<UsbTetherStatus> {
    #[cfg(windows)]
    {
        run_admin_script_uac_windows(
            "uninstall_tether_guard_admin.ps1",
            EMBEDDED_UNINSTALL_SCRIPT,
            "nectada_uninstall_tether_guard",
            "uninstaller",
        )?;
        Ok(get_usb_tether_status())
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("Local-Only USB Tether Guard is only supported on Windows")
    }
}

/// Detect all active (`Up`) Android USB Tethering adapters using native Win32 IP Helper APIs.
/// Requires zero Administrator privilege and spawns zero subprocesses.
pub fn detect_usb_tether_adapters() -> Vec<UsbTetherAdapter> {
    #[cfg(windows)]
    {
        detect_usb_tether_adapters_windows()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn resolve_or_extract_admin_script(
    script_filename: &str,
    embedded_src: &str,
    tmp_prefix: &str,
) -> Result<(std::path::PathBuf, bool)> {
    use anyhow::Context;
    use std::path::PathBuf;

    // 1. Check relative to executable and up to 4 parent directories (dev / repo builds).
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..=4 {
            if let Some(dir) = cur {
                let candidate = dir.join("scripts").join(script_filename);
                if candidate.is_file() {
                    return Ok((candidate, false));
                }
                cur = dir.parent();
            } else {
                break;
            }
        }
    }

    // 2. Fallback: write the compile-time embedded script to a temporary file so standalone
    // installed builds (`%LOCALAPPDATA%\Programs\NectAda\NectAda.exe`) always work cleanly.
    let tmp_path: PathBuf = std::env::temp_dir().join(format!(
        "{tmp_prefix}_{}.ps1",
        std::process::id()
    ));
    std::fs::write(&tmp_path, embedded_src)
        .with_context(|| format!("failed to stage guard script at {}", tmp_path.display()))?;
    Ok((tmp_path, true))
}

#[cfg(windows)]
fn run_admin_script_uac_windows(
    script_filename: &str,
    embedded_src: &str,
    tmp_prefix: &str,
    label: &str,
) -> Result<()> {
    use anyhow::{bail, Context};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

    let (script_path, cleanup_temp) =
        resolve_or_extract_admin_script(script_filename, embedded_src, tmp_prefix)?;
    let verb_w: Vec<u16> = "runas\0".encode_utf16().collect();
    let file_w: Vec<u16> = "powershell.exe\0".encode_utf16().collect();
    let params = format!(
        "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",
        script_path.display()
    );
    let params_w: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb_w.as_ptr()),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        nShow: 0, // SW_HIDE
        ..Default::default()
    };

    let exec_res = unsafe { ShellExecuteExW(&mut sei) };
    if let Err(err) = exec_res {
        if cleanup_temp {
            let _ = std::fs::remove_file(&script_path);
        }
        return Err(err).context("Administrator permission was cancelled or failed to launch");
    }

    let mut exit_code = 0u32;
    let wait_res = if !sei.hProcess.is_invalid() {
        let wait = unsafe { WaitForSingleObject(sei.hProcess, 60_000) };
        let got_exit = unsafe { GetExitCodeProcess(sei.hProcess, &mut exit_code) }.is_ok();
        unsafe {
            let _ = CloseHandle(sei.hProcess);
        }
        (wait == WAIT_OBJECT_0, got_exit)
    } else {
        (true, true)
    };

    if cleanup_temp {
        let _ = std::fs::remove_file(&script_path);
    }

    if !wait_res.0 {
        bail!("Timed out waiting for USB Tether Guard {label} to complete");
    }
    if wait_res.1 && exit_code != 0 {
        bail!("USB Tether Guard {label} exited with code {exit_code}");
    }
    Ok(())
}

#[cfg(windows)]
fn detect_usb_tether_adapters_windows() -> Vec<UsbTetherAdapter> {
    use std::collections::{HashMap, HashSet};
    use std::net::Ipv6Addr;

    use windows::Win32::Foundation::{
        ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, NO_ERROR, WIN32_ERROR,
    };
    use windows::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetAdaptersAddresses, GetAdaptersInfo, GetIpForwardTable2, GetIpNetTable2,
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_INCLUDE_PREFIX, IF_TYPE_SOFTWARE_LOOPBACK,
        IP_ADAPTER_ADDRESSES_LH, IP_ADAPTER_INFO, MIB_IPFORWARD_TABLE2, MIB_IPNET_TABLE2,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::WinSock::{
        NlnsDelay, NlnsPermanent, NlnsProbe, NlnsReachable, NlnsStale, AF_INET, AF_INET6,
        AF_UNSPEC, SOCKADDR_IN,
    };

    // 1. Collect DhcpServer per InterfaceIndex via GetAdaptersInfo (survives 0.0.0.0/0 removal!).
    let dhcp_by_if: HashMap<u32, Ipv4Addr> = unsafe {
        let mut map = HashMap::new();
        let mut buf_len = 0u32;
        let first = GetAdaptersInfo(None, &mut buf_len);
        if (first == ERROR_BUFFER_OVERFLOW.0 || first == ERROR_SUCCESS.0) && buf_len > 0 {
            let mut buf = vec![0u8; buf_len as usize];
            if GetAdaptersInfo(Some(buf.as_mut_ptr() as *mut IP_ADAPTER_INFO), &mut buf_len)
                == ERROR_SUCCESS.0
            {
                let mut cur = buf.as_ptr() as *const IP_ADAPTER_INFO;
                while !cur.is_null() {
                    let info = &*cur;
                    let raw = &info.DhcpServer.IpAddress.String;
                    let nul = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                    let raw_bytes = std::slice::from_raw_parts(raw.as_ptr() as *const u8, nul);
                    let s = String::from_utf8_lossy(raw_bytes);
                    if let Ok(ip) = s.trim().parse::<Ipv4Addr>() {
                        if !ip.is_unspecified() && !ip.is_broadcast() {
                            map.insert(info.Index, ip);
                        }
                    }
                    cur = info.Next;
                }
            }
        }
        map
    };

    // 2. Collect interfaces with active default gateways (IPv4 0.0.0.0/0 OR IPv6 ::/0) via GetIpForwardTable2.
    let default_gw_ifs: HashSet<u32> = unsafe {
        let mut set = HashSet::new();
        let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
        if GetIpForwardTable2(AF_UNSPEC, &mut table) == NO_ERROR && !table.is_null() {
            let count = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
            for row in rows {
                if row.DestinationPrefix.PrefixLength != 0 {
                    continue;
                }
                let fam = row.DestinationPrefix.Prefix.si_family;
                if fam == AF_INET {
                    let ip = Ipv4Addr::from(
                        row.DestinationPrefix
                            .Prefix
                            .Ipv4
                            .sin_addr
                            .S_un
                            .S_addr
                            .to_ne_bytes(),
                    );
                    if ip.is_unspecified() {
                        set.insert(row.InterfaceIndex);
                    }
                } else if fam == AF_INET6 {
                    let ip = Ipv6Addr::from(row.DestinationPrefix.Prefix.Ipv6.sin6_addr.u.Byte);
                    if ip.is_unspecified() {
                        set.insert(row.InterfaceIndex);
                    }
                }
            }
            FreeMibTable(table as *const _);
        }
        set
    };

    // 3. Enumerate adapters via GetAdaptersAddresses.
    let mut raw_adapters: Vec<(u32, String, String, String, Ipv4Addr, u8, Option<Ipv4Addr>, u32)> =
        Vec::new();
    unsafe {
        let flags = GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS;
        let mut buf_len = 16 * 1024u32;
        let mut buf = vec![0u8; buf_len as usize];
        let mut status = GetAdaptersAddresses(
            AF_UNSPEC.0 as u32,
            flags,
            None,
            Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
            &mut buf_len,
        );
        if status == ERROR_BUFFER_OVERFLOW.0 && buf_len > 0 {
            buf.resize(buf_len as usize, 0);
            status = GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                flags,
                None,
                Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH),
                &mut buf_len,
            );
        }
        if status != ERROR_SUCCESS.0 {
            return Vec::new();
        }

        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let ad = &*cur;
            cur = ad.Next;

            if ad.OperStatus != IfOperStatusUp || ad.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                continue;
            }

            let description = ad.Description.to_string().unwrap_or_default();
            let adapter_guid = ad.AdapterName.to_string().unwrap_or_default();
            let matched = if is_android_usb_tether_description(&description) {
                true
            } else if has_excluded_adapter_token(&description) || adapter_guid.is_empty() {
                false
            } else {
                let meta = read_nic_driver_metadata(&adapter_guid);
                is_android_usb_tether_adapter(&description, meta.as_ref())
            };
            if !matched {
                continue;
            }

            let friendly_name = ad.FriendlyName.to_string().unwrap_or_default();
            let if_index = ad.Anonymous1.Anonymous.IfIndex;
            let metric = ad.Ipv4Metric;

            // Find private RFC-1918 IPv4 address + prefix length.
            let mut pc_ipv4: Option<(Ipv4Addr, u8)> = None;
            let mut ua = ad.FirstUnicastAddress;
            while !ua.is_null() {
                let u = &*ua;
                ua = u.Next;
                if !u.Address.lpSockaddr.is_null()
                    && (*u.Address.lpSockaddr).sa_family == AF_INET
                {
                    let sin = &*(u.Address.lpSockaddr as *const SOCKADDR_IN);
                    let ip = Ipv4Addr::from(sin.sin_addr.S_un.S_addr.to_ne_bytes());
                    if ip.is_private() {
                        pc_ipv4 = Some((ip, u.OnLinkPrefixLength));
                        break;
                    }
                }
            }
            let Some((pc_ip, prefix_len)) = pc_ipv4 else {
                continue;
            };

            // Resolve phone IP: (1) DhcpServer from GetAdaptersInfo, (2) Registry DhcpServer, (3) FirstGatewayAddress.
            let mut phone_ip = dhcp_by_if
                .get(&if_index)
                .copied()
                .filter(|&ip| is_valid_tether_peer_ipv4(pc_ip, prefix_len, ip));

            if phone_ip.is_none() && !adapter_guid.is_empty() {
                phone_ip = read_registry_dhcp_server(&adapter_guid)
                    .filter(|&ip| is_valid_tether_peer_ipv4(pc_ip, prefix_len, ip));
            }

            if phone_ip.is_none() {
                let mut gw = ad.FirstGatewayAddress;
                while !gw.is_null() {
                    let g = &*gw;
                    gw = g.Next;
                    if !g.Address.lpSockaddr.is_null()
                        && (*g.Address.lpSockaddr).sa_family == AF_INET
                    {
                        let sin = &*(g.Address.lpSockaddr as *const SOCKADDR_IN);
                        let ip = Ipv4Addr::from(sin.sin_addr.S_un.S_addr.to_ne_bytes());
                        if is_valid_tether_peer_ipv4(pc_ip, prefix_len, ip) {
                            phone_ip = Some(ip);
                            break;
                        }
                    }
                }
            }

            raw_adapters.push((
                if_index,
                friendly_name,
                description,
                adapter_guid,
                pc_ip,
                prefix_len,
                phone_ip,
                metric,
            ));
        }
    }

    // 4. ARP neighbor fallback via GetIpNetTable2 if any matched adapter still has phone_ip == None.
    if raw_adapters.iter().any(|entry| entry.6.is_none()) {
        unsafe {
            let mut net_table: *mut MIB_IPNET_TABLE2 = std::ptr::null_mut();
            let err: WIN32_ERROR = GetIpNetTable2(AF_INET, &mut net_table);
            if err == NO_ERROR && !net_table.is_null() {
                let count = (*net_table).NumEntries as usize;
                let rows = std::slice::from_raw_parts((*net_table).Table.as_ptr(), count);
                for entry in &mut raw_adapters {
                    if entry.6.is_some() {
                        continue;
                    }
                    let (if_index, pc_ip, prefix_len) = (entry.0, entry.4, entry.5);
                    let mut best: Option<(u8, Ipv4Addr)> = None;
                    for row in rows {
                        if row.InterfaceIndex != if_index || row.Address.si_family != AF_INET {
                            continue;
                        }
                        let ip = Ipv4Addr::from(
                            row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
                        );
                        if !is_valid_tether_peer_ipv4(pc_ip, prefix_len, ip) {
                            continue;
                        }
                        let priority = if row.State == NlnsReachable || row.State == NlnsPermanent {
                            3u8
                        } else if row.State == NlnsStale
                            || row.State == NlnsDelay
                            || row.State == NlnsProbe
                        {
                            2u8
                        } else {
                            0u8
                        };
                        if priority > 0 && best.map_or(true, |(p, _)| priority > p) {
                            best = Some((priority, ip));
                        }
                    }
                    entry.6 = best.map(|(_, ip)| ip);
                }
                FreeMibTable(net_table as *const _);
            }
        }
    }

    raw_adapters
        .into_iter()
        .map(
            |(if_index, friendly_name, description, _guid, pc_ip, prefix_len, phone_ip, metric)| {
                UsbTetherAdapter {
                    interface_index: if_index,
                    friendly_name,
                    description,
                    pc_ip: pc_ip.to_string(),
                    prefix_len,
                    phone_ip: phone_ip.map(|ip| ip.to_string()),
                    has_default_gateway: default_gw_ifs.contains(&if_index),
                    interface_metric: metric,
                }
            },
        )
        .collect()
}

#[cfg(windows)]
fn read_reg_sz_value(subkey: &str, value_name: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut byte_len = 0u32;
    let first = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut byte_len),
        )
    };
    if first != ERROR_SUCCESS || byte_len < 2 || byte_len > 2048 {
        return None;
    }
    let mut wide_buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    let second = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(wide_buf.as_mut_ptr() as *mut _),
            Some(&mut byte_len),
        )
    };
    if second != ERROR_SUCCESS {
        return None;
    }
    let nul = wide_buf.iter().position(|&c| c == 0).unwrap_or(wide_buf.len());
    let s = String::from_utf16_lossy(&wide_buf[..nul]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(windows)]
fn read_reg_multi_sz_value(subkey: &str, value_name: &str) -> Vec<String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ};

    let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut byte_len = 0u32;
    let first = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_MULTI_SZ,
            None,
            None,
            Some(&mut byte_len),
        )
    };
    if first != ERROR_SUCCESS || byte_len < 4 || byte_len > 8192 {
        return Vec::new();
    }
    let mut wide_buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    let second = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(wide_buf.as_mut_ptr() as *mut _),
            Some(&mut byte_len),
        )
    };
    if second != ERROR_SUCCESS {
        return Vec::new();
    }
    let count = (byte_len as usize) / 2;
    wide_buf[..count.min(wide_buf.len())]
        .split(|&c| c == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf16_lossy(part).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(windows)]
fn read_nic_driver_metadata(adapter_guid: &str) -> Option<NicDriverMetadata> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };

    const NIC_CLASS_KEY: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}";

    let class_key_w: Vec<u16> = NIC_CLASS_KEY
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(class_key_w.as_ptr()), 0, KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return None;
    }

    let mut matched_subkey = None;
    let mut idx = 0u32;
    let mut name_buf = [0u16; 128];
    loop {
        let mut name_len = name_buf.len() as u32;
        let err = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                Some(&mut FILETIME::default()),
            )
        };
        if err != ERROR_SUCCESS {
            break;
        }
        idx += 1;
        let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        // NIC class entries are numeric keys like "0000", "0011", etc.
        if !sub_name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let full_sub = format!(r"{NIC_CLASS_KEY}\{sub_name}");
        if let Some(cfg_id) = read_reg_sz_value(&full_sub, "NetCfgInstanceId") {
            if cfg_id.eq_ignore_ascii_case(adapter_guid) {
                matched_subkey = Some(full_sub);
                break;
            }
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    let nic_sub = matched_subkey?;
    let device_instance_id = read_reg_sz_value(&nic_sub, "DeviceInstanceID");
    let (service, compatible_ids) = if let Some(ref inst_id) = device_instance_id {
        let enum_sub = format!(r"SYSTEM\CurrentControlSet\Enum\{inst_id}");
        (
            read_reg_sz_value(&enum_sub, "Service"),
            read_reg_multi_sz_value(&enum_sub, "CompatibleIDs"),
        )
    } else {
        (None, Vec::new())
    };

    Some(NicDriverMetadata {
        driver_desc: read_reg_sz_value(&nic_sub, "DriverDesc"),
        device_instance_id,
        component_id: read_reg_sz_value(&nic_sub, "ComponentId"),
        matching_device_id: read_reg_sz_value(&nic_sub, "MatchingDeviceId"),
        inf_section: read_reg_sz_value(&nic_sub, "InfSection"),
        service,
        compatible_ids,
    })
}

#[cfg(windows)]
fn read_registry_dhcp_server(adapter_guid: &str) -> Option<Ipv4Addr> {
    let subkey = format!(
        r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{adapter_guid}"
    );
    read_reg_sz_value(&subkey, "DhcpServer")?
        .parse::<Ipv4Addr>()
        .ok()
        .filter(|ip| !ip.is_unspecified() && !ip.is_broadcast())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_android_usb_tether_descriptions_strictly() {
        // Must accept genuine Android USB Tethering drivers
        assert!(is_android_usb_tether_description(
            "Remote NDIS based Internet Sharing Device"
        ));
        assert!(is_android_usb_tether_description(
            "Remote NDIS Compatible Device"
        ));
        assert!(is_android_usb_tether_description("UsbNcm Host Device"));
        assert!(is_android_usb_tether_description("USB NCM Host Device #2"));
        assert!(is_android_usb_tether_description("CDC NCM"));
        assert!(is_android_usb_tether_description(
            "Android USB RNDIS Adapter"
        ));

        // Must reject real Ethernet, Wi-Fi, USB-to-Ethernet dongles, VPNs, and virtual NICs
        assert!(!is_android_usb_tether_description(
            "Realtek PCIe GbE Family Controller"
        ));
        assert!(!is_android_usb_tether_description(
            "Realtek USB GbE Family Controller"
        ));
        assert!(!is_android_usb_tether_description(
            "Intel(R) Wi-Fi 6E AX210 160MHz"
        ));
        assert!(!is_android_usb_tether_description(
            "ASIX AX88179 USB 3.0 to Gigabit Ethernet Adapter"
        ));
        assert!(!is_android_usb_tether_description(
            "TP-Link UE300 USB Ethernet Adapter"
        ));
        assert!(!is_android_usb_tether_description("Tailscale Tunnel"));
        assert!(!is_android_usb_tether_description("WireGuard Tunnel"));
        assert!(!is_android_usb_tether_description("ZeroTier One Virtual Port"));
        assert!(!is_android_usb_tether_description(
            "Hyper-V Virtual Ethernet Adapter"
        ));
        assert!(!is_android_usb_tether_description("vEthernet (WSL)"));
        assert!(!is_android_usb_tether_description(
            "VMware Virtual Ethernet Adapter for VMnet8"
        ));
        assert!(!is_android_usb_tether_description(
            "Bluetooth Device (Personal Area Network)"
        ));
        assert!(!is_android_usb_tether_description(
            "Software Loopback Interface 1"
        ));
        assert!(!is_android_usb_tether_description(""));
    }

    #[test]
    fn ipv4_subnet_and_peer_validation() {
        let pc = Ipv4Addr::new(192, 168, 42, 100);
        assert!(is_same_ipv4_subnet(pc, 24, Ipv4Addr::new(192, 168, 42, 129)));
        assert!(!is_same_ipv4_subnet(pc, 24, Ipv4Addr::new(192, 168, 43, 129)));

        assert!(is_same_ipv4_subnet(
            Ipv4Addr::new(172, 20, 10, 2),
            28,
            Ipv4Addr::new(172, 20, 10, 1)
        ));
        assert!(!is_same_ipv4_subnet(
            Ipv4Addr::new(172, 20, 10, 2),
            28,
            Ipv4Addr::new(172, 20, 10, 17)
        ));
        assert!(is_same_ipv4_subnet(pc, 0, Ipv4Addr::new(10, 0, 0, 1)));
        assert!(is_same_ipv4_subnet(pc, 32, pc));
        assert!(!is_same_ipv4_subnet(pc, 32, Ipv4Addr::new(192, 168, 42, 101)));

        assert!(is_valid_tether_peer_ipv4(
            pc,
            24,
            Ipv4Addr::new(192, 168, 42, 129)
        ));
        // Reject self, network address, broadcast address, and different subnet
        assert!(!is_valid_tether_peer_ipv4(pc, 24, pc));
        assert!(!is_valid_tether_peer_ipv4(
            pc,
            24,
            Ipv4Addr::new(192, 168, 42, 0)
        ));
        assert!(!is_valid_tether_peer_ipv4(
            pc,
            24,
            Ipv4Addr::new(192, 168, 42, 255)
        ));
        assert!(!is_valid_tether_peer_ipv4(
            pc,
            24,
            Ipv4Addr::new(192, 168, 1, 1)
        ));
    }

    #[test]
    fn matches_android_usb_tether_by_driver_metadata_when_dev_mode_off() {
        // Real Infinix HOT 60 Pro+ (Dev Mode OFF) registry values observed on Windows 11:
        // InterfaceDescription = "Infinix HOT 60 Pro+", DriverDesc = "",
        // DeviceInstanceID = "USB\VID_0E8D&PID_2004\153867056F000869",
        // InfSection = "RNDIS.NT.5.1", Service = "USB_RNDIS"
        let infinix_meta = NicDriverMetadata {
            driver_desc: None,
            device_instance_id: Some(r"USB\VID_0E8D&PID_2004\153867056F000869".to_string()),
            component_id: Some(r"USB\VID_0E8D&PID_2004".to_string()),
            matching_device_id: Some(r"USB\VID_0E8D&PID_2004".to_string()),
            inf_section: Some("RNDIS.NT.5.1".to_string()),
            service: Some("USB_RNDIS".to_string()),
            compatible_ids: vec![r"USB\COMPOSITE".to_string()],
        };
        assert!(!is_android_usb_tether_description("Infinix HOT 60 Pro+"));
        assert!(is_android_usb_tether_adapter(
            "Infinix HOT 60 Pro+",
            Some(&infinix_meta)
        ));

        // UsbNcm / CDC NCM generic phone matching by USB class ID
        let ncm_meta = NicDriverMetadata {
            device_instance_id: Some(r"USB\VID_18D1&PID_4EEC\ABC123".to_string()),
            compatible_ids: vec![r"USB\Class_02&SubClass_0d&Prot_00".to_string()],
            ..Default::default()
        };
        assert!(is_android_usb_tether_adapter("Pixel 9 Pro", Some(&ncm_meta)));

        // Windows inbox RNDIS service
        let inbox_rndis = NicDriverMetadata {
            device_instance_id: Some(r"USB\VID_0E8D&PID_2005&MI_00\7&2B15E2D&0&0000".to_string()),
            service: Some("usbrndis6".to_string()),
            ..Default::default()
        };
        assert!(is_android_usb_tether_adapter(
            "Generic Phone",
            Some(&inbox_rndis)
        ));

        // Must reject non-USB devices even if metadata looks RNDIS-like
        let non_usb = NicDriverMetadata {
            device_instance_id: Some(r"PCI\VEN_10EC&DEV_8168\0100".to_string()),
            service: Some("USB_RNDIS".to_string()),
            inf_section: Some("RNDIS.NT.5.1".to_string()),
            ..Default::default()
        };
        assert!(!is_android_usb_tether_adapter("Some Adapter", Some(&non_usb)));

        // Must reject excluded USB-Ethernet dongles even with metadata
        let realtek_usb = NicDriverMetadata {
            device_instance_id: Some(r"USB\VID_0BDA&PID_8153\0001".to_string()),
            service: Some("rtu53cx22x64".to_string()),
            inf_section: Some("RTL8153.ndi.NT".to_string()),
            ..Default::default()
        };
        assert!(!is_android_usb_tether_adapter(
            "Realtek USB GbE Family Controller",
            Some(&realtek_usb)
        ));
        assert!(!is_android_usb_tether_adapter(
            "USB Ethernet Dongle",
            Some(&realtek_usb)
        ));
    }

    #[test]
    fn live_detect_usb_tether_adapters_smoke_test() {
        let status = get_usb_tether_status();
        // Must never panic and must never misclassify real PCIe Ethernet / Wi-Fi adapters
        for ad in &status.adapters {
            assert!(!has_excluded_adapter_token(&ad.description));
            assert!(ad.pc_ip.parse::<Ipv4Addr>().is_ok());
            assert!(
                !ad.description.to_ascii_lowercase().contains("realtek"),
                "must never match Realtek NIC: {}",
                ad.description
            );
        }
    }
}
