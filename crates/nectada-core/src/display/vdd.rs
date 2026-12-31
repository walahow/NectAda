//! Parsec Virtual Display Driver (Parsec VDD) detection, monitor enumeration,
//! hot-plug lifecycle (`VDD_IOCTL_ADD` / `VDD_IOCTL_UPDATE` / `VDD_IOCTL_REMOVE`),
//! and UAC install/uninstall launchers.

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[cfg(windows)]
const EMBEDDED_INSTALL_VDD_SCRIPT: &str =
    include_str!("../../../../scripts/install_vdd_admin.ps1");

#[cfg(windows)]
const EMBEDDED_UNINSTALL_VDD_SCRIPT: &str =
    include_str!("../../../../scripts/uninstall_vdd_admin.ps1");

/// Metadata describing an attached Windows desktop monitor (physical or virtual).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayMonitorInfo {
    pub device_name: String,
    pub friendly_name: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub is_primary: bool,
    pub is_virtual: bool,
}

/// Aggregated Parsec Virtual Display Driver installation state and live monitor topology.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VddStatus {
    pub installed: bool,
    pub adapter_name: Option<String>,
    pub monitors: Vec<DisplayMonitorInfo>,
}

/// Returns `true` if the Parsec Virtual Display Driver interface is present and ready.
pub fn is_parsec_vdd_installed() -> bool {
    #[cfg(windows)]
    {
        win32::find_vdd_device_path().is_some()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Return current Parsec VDD installation state and all active Windows desktop monitors.
pub fn get_vdd_status() -> VddStatus {
    let monitors = list_display_monitors();
    #[cfg(windows)]
    {
        let installed = win32::find_vdd_device_path().is_some();
        let adapter_name = if installed {
            win32::find_vdd_adapter_name().or_else(|| Some("Parsec Virtual Display Adapter".to_string()))
        } else {
            None
        };
        VddStatus {
            installed,
            adapter_name,
            monitors,
        }
    }
    #[cfg(not(windows))]
    {
        VddStatus {
            installed: false,
            adapter_name: None,
            monitors,
        }
    }
}

/// Enumerate all active Windows desktop monitors via DXGI + Win32 GDI.
pub fn list_display_monitors() -> Vec<DisplayMonitorInfo> {
    #[cfg(windows)]
    {
        win32::list_display_monitors_windows()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Launch `install_vdd_admin.ps1` elevated via UAC (`ShellExecuteExW` `"runas"`),
/// wait for completion, and return the refreshed [`VddStatus`].
pub fn launch_install_vdd_uac() -> Result<VddStatus> {
    #[cfg(windows)]
    {
        win32::run_admin_script_uac(
            "install_vdd_admin.ps1",
            EMBEDDED_INSTALL_VDD_SCRIPT,
            "nectada_install_vdd",
            "installer",
        )?;
        Ok(get_vdd_status())
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("Parsec Virtual Display Driver is only supported on Windows")
    }
}

/// Launch `uninstall_vdd_admin.ps1` elevated via UAC (`ShellExecuteExW` `"runas"`),
/// wait for completion, and return the refreshed [`VddStatus`].
pub fn launch_uninstall_vdd_uac() -> Result<VddStatus> {
    #[cfg(windows)]
    {
        win32::run_admin_script_uac(
            "uninstall_vdd_admin.ps1",
            EMBEDDED_UNINSTALL_VDD_SCRIPT,
            "nectada_uninstall_vdd",
            "uninstaller",
        )?;
        Ok(get_vdd_status())
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("Parsec Virtual Display Driver is only supported on Windows")
    }
}

/// RAII handle owning a hot-plugged Parsec Virtual Display monitor.
///
/// While alive, a lightweight 100 ms heartbeat thread sends `VDD_IOCTL_UPDATE` so Parsec VDD
/// keeps the virtual display attached. Dropping this handle stops the heartbeat thread,
/// sends `VDD_IOCTL_REMOVE`, and closes the kernel device handle so Monitor 2 unplugs cleanly.
pub struct VirtualDisplayHandle {
    #[cfg(windows)]
    inner: Option<win32::VirtualDisplayInner>,
    device_name: Option<String>,
}

impl VirtualDisplayHandle {
    /// Hot-plug a new Parsec virtual display monitor, configure it to `(width, height, fps)`
    /// positioned to the right of the primary monitor, and return an RAII handle.
    pub fn attach(width: u32, height: u32, fps: u32) -> Result<Self> {
        #[cfg(windows)]
        {
            let (inner, device_name) = win32::attach_virtual_display(width, height, fps)?;
            Ok(Self {
                inner: Some(inner),
                device_name,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (width, height, fps);
            anyhow::bail!("Virtual display attach is only supported on Windows")
        }
    }

    /// Windows GDI/DXGI display device name (e.g. `\\.\DISPLAY2`) assigned to this virtual display.
    pub fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }
}

impl Drop for VirtualDisplayHandle {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(inner) = self.inner.take() {
            inner.detach();
        }
    }
}

#[cfg(windows)]
mod win32 {
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use anyhow::{bail, Context, Result};
    use tracing::{info, warn};
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND,
        POINTL, WAIT_OBJECT_0,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ERROR_NOT_FOUND, DXGI_OUTPUT_DESC,
    };
    use windows::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplayDevicesW, EnumDisplaySettingsW, CDS_NORESET, CDS_TYPE,
        CDS_UPDATEREGISTRY, DEVMODEW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
        DISPLAY_DEVICE_PRIMARY_DEVICE, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT,
        DM_PELSWIDTH, DM_POSITION, ENUM_CURRENT_SETTINGS,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_NO_BUFFERING, FILE_FLAG_OVERLAPPED,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::{DeviceIoControl, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{
        CreateEventW, GetExitCodeProcess, WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

    use super::DisplayMonitorInfo;

    /// Parsec Virtual Display Adapter device interface GUID `{00b41627-04c4-429e-a26e-0265cf50c8fa}`.
    const VDD_ADAPTER_GUID: GUID = GUID::from_u128(0x00b41627_04c4_429e_a26e_0265cf50c8fa);
    const VDD_IOCTL_ADD: u32 = 0x0022e004;
    const VDD_IOCTL_REMOVE: u32 = 0x0022a008;
    const VDD_IOCTL_UPDATE: u32 = 0x0022a00c;

    pub(super) struct VirtualDisplayInner {
        handle_raw: usize,
        display_index: u32,
        stop_flag: Arc<AtomicBool>,
        heartbeat_thread: Option<JoinHandle<()>>,
    }

    impl VirtualDisplayInner {
        pub(super) fn detach(mut self) {
            self.stop_flag.store(true, Ordering::Release);
            if let Some(t) = self.heartbeat_thread.take() {
                let _ = t.join();
            }
            let handle = HANDLE(self.handle_raw as *mut c_void);
            if !handle.is_invalid() {
                let mut remove_in = [0u8; 32];
                // Parsec VDD expects the 16-bit display index in big-endian at bytes [0..2].
                remove_in[0] = ((self.display_index >> 8) & 0xFF) as u8;
                remove_in[1] = (self.display_index & 0xFF) as u8;
                if let Err(err) = unsafe { send_vdd_ioctl(handle, VDD_IOCTL_REMOVE, &remove_in, None) } {
                    warn!("VDD_IOCTL_REMOVE(index={}) failed: {err:#}", self.display_index);
                } else {
                    info!("Unplugged Parsec virtual display index={}", self.display_index);
                }
                unsafe {
                    let _ = CloseHandle(handle);
                }
            }
        }
    }

    fn utf16_array_to_string(buf: &[u16]) -> String {
        let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..nul]).trim().to_string()
    }

    fn is_virtual_adapter_string(s: &str) -> bool {
        let lower = s.to_ascii_lowercase();
        lower.contains("parsec")
            || lower.contains("virtual display")
            || lower.contains("indirect display")
            || lower.contains("idd")
    }

    pub(super) fn find_vdd_device_path() -> Option<Vec<u16>> {
        unsafe {
            let dev_info = SetupDiGetClassDevsW(
                Some(&VDD_ADAPTER_GUID),
                PCWSTR::null(),
                HWND::default(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
            .ok()?;
            if dev_info.is_invalid() {
                return None;
            }

            let mut found_path: Option<Vec<u16>> = None;
            let mut iface_data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };

            if SetupDiEnumDeviceInterfaces(
                dev_info,
                None,
                &VDD_ADAPTER_GUID,
                0,
                &mut iface_data,
            )
            .is_ok()
            {
                let mut required_size = 0u32;
                let _ = SetupDiGetDeviceInterfaceDetailW(
                    dev_info,
                    &iface_data,
                    None,
                    0,
                    Some(&mut required_size),
                    None,
                );
                if required_size as usize >= std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>()
                {
                    let mut buf = vec![0u8; required_size as usize];
                    let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                    (*detail).cbSize =
                        std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                    if SetupDiGetDeviceInterfaceDetailW(
                        dev_info,
                        &iface_data,
                        Some(detail),
                        required_size,
                        None,
                        None,
                    )
                    .is_ok()
                    {
                        let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
                        let max_units = (required_size as usize - 4) / 2;
                        let raw_slice = std::slice::from_raw_parts(path_ptr, max_units);
                        let nul = raw_slice.iter().position(|&c| c == 0).unwrap_or(raw_slice.len());
                        if nul > 0 {
                            let mut wide = Vec::with_capacity(nul + 1);
                            wide.extend_from_slice(&raw_slice[..nul]);
                            wide.push(0);
                            found_path = Some(wide);
                        }
                    }
                }
            }

            let _ = SetupDiDestroyDeviceInfoList(dev_info);
            found_path
        }
    }

    pub(super) fn find_vdd_adapter_name() -> Option<String> {
        unsafe {
            let mut idx = 0u32;
            loop {
                let mut dd = DISPLAY_DEVICEW {
                    cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                    ..Default::default()
                };
                if !EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0).as_bool() {
                    break;
                }
                let dev_str = utf16_array_to_string(&dd.DeviceString);
                if dev_str.to_ascii_lowercase().contains("parsec") {
                    return Some(dev_str);
                }
                idx += 1;
            }
        }
        None
    }

    unsafe fn send_vdd_ioctl(
        handle: HANDLE,
        ioctl: u32,
        input: &[u8],
        mut output: Option<&mut [u8]>,
    ) -> Result<u32> {
        let event = CreateEventW(None, true, false, None).context("CreateEventW failed")?;
        let mut overlapped = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut bytes_returned = 0u32;
        let (out_ptr, out_len) = match output.as_deref_mut() {
            Some(buf) => (Some(buf.as_mut_ptr() as *mut c_void), buf.len() as u32),
            None => (None, 0),
        };

        let res = DeviceIoControl(
            handle,
            ioctl,
            if input.is_empty() {
                None
            } else {
                Some(input.as_ptr() as *const c_void)
            },
            input.len() as u32,
            out_ptr,
            out_len,
            Some(&mut bytes_returned),
            Some(&mut overlapped),
        );

        let final_res = if res.is_ok() {
            Ok(bytes_returned)
        } else if GetLastError() == ERROR_IO_PENDING {
            let mut transferred = 0u32;
            GetOverlappedResult(handle, &overlapped, &mut transferred, true)
                .map(|()| transferred)
                .context("GetOverlappedResult failed for Parsec VDD IOCTL")
        } else {
            res.map(|()| bytes_returned)
                .with_context(|| format!("DeviceIoControl(0x{ioctl:08x}) failed"))
        };

        let _ = CloseHandle(event);
        final_res
    }

    pub(super) fn list_display_monitors_windows() -> Vec<DisplayMonitorInfo> {
        // 1. Collect GDI display device metadata keyed by uppercase `\\.\DISPLAYn`.
        let mut gdi_info: HashMap<String, (String, bool, bool)> = HashMap::new();
        unsafe {
            let mut idx = 0u32;
            loop {
                let mut dd = DISPLAY_DEVICEW {
                    cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                    ..Default::default()
                };
                if !EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0).as_bool() {
                    break;
                }
                let dev_name = utf16_array_to_string(&dd.DeviceName);
                let adapter_str = utf16_array_to_string(&dd.DeviceString);
                let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;
                let is_attached = (dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) != 0;
                let is_virtual = is_virtual_adapter_string(&adapter_str);

                if !dev_name.is_empty() && is_attached {
                    // Query monitor friendly string (e.g. "Generic PnP Monitor" or panel name).
                    let dev_name_w: Vec<u16> =
                        dev_name.encode_utf16().chain(std::iter::once(0)).collect();
                    let mut mon_dd = DISPLAY_DEVICEW {
                        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                        ..Default::default()
                    };
                    let friendly = if EnumDisplayDevicesW(
                        PCWSTR(dev_name_w.as_ptr()),
                        0,
                        &mut mon_dd,
                        0,
                    )
                    .as_bool()
                    {
                        let mon_str = utf16_array_to_string(&mon_dd.DeviceString);
                        if is_virtual {
                            format!("{adapter_str} ({dev_name})")
                        } else if !mon_str.is_empty()
                            && !mon_str.eq_ignore_ascii_case("Generic PnP Monitor")
                        {
                            mon_str
                        } else if !adapter_str.is_empty() {
                            format!("{adapter_str} ({dev_name})")
                        } else {
                            dev_name.clone()
                        }
                    } else if !adapter_str.is_empty() {
                        format!("{adapter_str} ({dev_name})")
                    } else {
                        dev_name.clone()
                    };
                    gdi_info.insert(dev_name.to_ascii_uppercase(), (friendly, is_primary, is_virtual));
                }
                idx += 1;
            }
        }

        // 2. Enumerate active desktop outputs via DXGI and enrich with EnumDisplaySettingsW refresh rate.
        let mut monitors = Vec::new();
        let mut seen = HashSet::new();

        unsafe {
            if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
                let mut adapter_idx = 0u32;
                loop {
                    let adapter = match factory.EnumAdapters1(adapter_idx) {
                        Ok(a) => a,
                        Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                        Err(_) => break,
                    };
                    let adapter_desc_str = adapter
                        .GetDesc1()
                        .map(|d| utf16_array_to_string(&d.Description))
                        .unwrap_or_default();

                    let mut out_idx = 0u32;
                    loop {
                        let output = match adapter.EnumOutputs(out_idx) {
                            Ok(o) => o,
                            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                            Err(_) => break,
                        };
                        if let Ok(desc) = output.GetDesc() {
                            if desc.AttachedToDesktop.as_bool() {
                                let dev_name = utf16_array_to_string(&desc.DeviceName);
                                let key = dev_name.to_ascii_uppercase();
                                if !dev_name.is_empty() && seen.insert(key.clone()) {
                                    monitors.push(build_monitor_info(
                                        &dev_name,
                                        &desc,
                                        &adapter_desc_str,
                                        gdi_info.get(&key),
                                    ));
                                }
                            }
                        }
                        out_idx += 1;
                    }
                    adapter_idx += 1;
                }
            }
        }

        // 3. Fallback: include any GDI-attached monitor that DXGI missed (e.g. during driver transition).
        for (key, (friendly, is_primary, is_virtual)) in &gdi_info {
            if seen.contains(key) {
                continue;
            }
            if let Some((left, top, width, height, hz)) = query_current_devmode(key) {
                monitors.push(DisplayMonitorInfo {
                    device_name: key.clone(),
                    friendly_name: friendly.clone(),
                    left,
                    top,
                    width,
                    height,
                    refresh_hz: hz,
                    is_primary: *is_primary,
                    is_virtual: *is_virtual,
                });
            }
        }

        // Sort primary first, then by device name for deterministic ordering.
        monitors.sort_by(|a, b| {
            b.is_primary
                .cmp(&a.is_primary)
                .then_with(|| a.device_name.cmp(&b.device_name))
        });
        monitors
    }

    fn build_monitor_info(
        dev_name: &str,
        desc: &DXGI_OUTPUT_DESC,
        adapter_desc_str: &str,
        gdi: Option<&(String, bool, bool)>,
    ) -> DisplayMonitorInfo {
        let rc = desc.DesktopCoordinates;
        let dxgi_w = (rc.right - rc.left).max(0) as u32;
        let dxgi_h = (rc.bottom - rc.top).max(0) as u32;

        let (left, top, width, height, refresh_hz) =
            if let Some((l, t, w, h, hz)) = query_current_devmode(dev_name) {
                (
                    l,
                    t,
                    if w > 0 { w } else { dxgi_w },
                    if h > 0 { h } else { dxgi_h },
                    hz,
                )
            } else {
                (rc.left, rc.top, dxgi_w, dxgi_h, 60)
            };

        let (friendly_name, is_primary, is_virtual) = match gdi {
            Some((f, prim, virt)) => (
                f.clone(),
                *prim || (left == 0 && top == 0),
                *virt || is_virtual_adapter_string(adapter_desc_str),
            ),
            None => (
                if adapter_desc_str.is_empty() {
                    dev_name.to_string()
                } else {
                    format!("{adapter_desc_str} ({dev_name})")
                },
                left == 0 && top == 0,
                is_virtual_adapter_string(adapter_desc_str),
            ),
        };

        DisplayMonitorInfo {
            device_name: dev_name.to_string(),
            friendly_name,
            left,
            top,
            width,
            height,
            refresh_hz,
            is_primary,
            is_virtual,
        }
    }

    fn query_current_devmode(device_name: &str) -> Option<(i32, i32, u32, u32, u32)> {
        let wide: Vec<u16> = device_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let ok = unsafe {
            EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool()
        };
        if !ok {
            return None;
        }
        let pos = unsafe { dm.Anonymous1.Anonymous2.dmPosition };
        Some((
            pos.x,
            pos.y,
            dm.dmPelsWidth,
            dm.dmPelsHeight,
            dm.dmDisplayFrequency.max(1),
        ))
    }

    fn apply_virtual_display_mode(
        device_name: &str,
        width: u32,
        height: u32,
        fps: u32,
        pos_x: i32,
        pos_y: i32,
    ) -> bool {
        let wide: Vec<u16> = device_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let try_apply = |include_hz: bool, include_size: bool| -> bool {
            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            unsafe {
                let _ = EnumDisplaySettingsW(
                    PCWSTR(wide.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut dm,
                );
            }
            let mut fields = DM_POSITION;
            dm.Anonymous1.Anonymous2.dmPosition = POINTL { x: pos_x, y: pos_y };
            if include_size {
                dm.dmPelsWidth = width;
                dm.dmPelsHeight = height;
                fields |= DM_PELSWIDTH | DM_PELSHEIGHT;
            }
            if include_hz {
                dm.dmDisplayFrequency = fps;
                fields |= DM_DISPLAYFREQUENCY;
            }
            dm.dmFields = fields;

            let stage = unsafe {
                ChangeDisplaySettingsExW(
                    PCWSTR(wide.as_ptr()),
                    Some(&dm),
                    HWND::default(),
                    CDS_UPDATEREGISTRY | CDS_NORESET,
                    None,
                )
            };
            if stage != DISP_CHANGE_SUCCESSFUL {
                return false;
            }
            let commit = unsafe {
                ChangeDisplaySettingsExW(
                    PCWSTR::null(),
                    None,
                    HWND::default(),
                    CDS_TYPE(0),
                    None,
                )
            };
            commit == DISP_CHANGE_SUCCESSFUL
        };

        if try_apply(true, true) {
            return true;
        }
        if try_apply(false, true) {
            return true;
        }
        try_apply(false, false)
    }

    pub(super) fn attach_virtual_display(
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<(VirtualDisplayInner, Option<String>)> {
        let path_w = find_vdd_device_path().context(
            "Parsec Virtual Display Driver is not installed or disabled. Install Parsec VDD first.",
        )?;

        let existing_monitors = list_display_monitors_windows();
        let existing_names: HashSet<String> = existing_monitors
            .iter()
            .map(|m| m.device_name.to_ascii_uppercase())
            .collect();
        let primary_right = existing_monitors
            .iter()
            .find(|m| m.is_primary)
            .map(|m| (m.left + m.width as i32, m.top))
            .unwrap_or((1920, 0));

        let handle = unsafe {
            CreateFileW(
                PCWSTR(path_w.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED | FILE_FLAG_NO_BUFFERING,
                None,
            )
            .context("Failed to open Parsec Virtual Display Adapter device handle")?
        };
        if handle.is_invalid() {
            bail!("CreateFileW returned invalid handle for Parsec Virtual Display Adapter");
        }

        let add_in = [0u8; 32];
        let mut add_out = [0u8; 4];
        let add_res = unsafe { send_vdd_ioctl(handle, VDD_IOCTL_ADD, &add_in, Some(&mut add_out)) };
        if let Err(err) = add_res {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(err).context("Parsec VDD_IOCTL_ADD failed");
        }
        let display_index = i32::from_le_bytes(add_out).max(0) as u32;
        info!("Hot-plugged Parsec virtual display index={display_index}");

        // Send an immediate update and spawn 100 ms heartbeat thread so Parsec VDD keeps the display attached.
        let update_in = [0u8; 32];
        let _ = unsafe { send_vdd_ioctl(handle, VDD_IOCTL_UPDATE, &update_in, None) };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let hb_stop = Arc::clone(&stop_flag);
        let handle_raw = handle.0 as usize;
        let heartbeat_thread = std::thread::Builder::new()
            .name("nectada-vdd-heartbeat".to_string())
            .spawn(move || {
                let h = HANDLE(handle_raw as *mut c_void);
                let payload = [0u8; 32];
                while !hb_stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(100));
                    if hb_stop.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = unsafe { send_vdd_ioctl(h, VDD_IOCTL_UPDATE, &payload, None) };
                }
            })
            .context("failed to spawn Parsec VDD heartbeat thread")?;

        let inner = VirtualDisplayInner {
            handle_raw,
            display_index,
            stop_flag,
            heartbeat_thread: Some(heartbeat_thread),
        };

        // Poll up to 2.5 s for Windows to attach the new virtual display output.
        let deadline = Instant::now() + Duration::from_millis(2500);
        let mut new_device: Option<String> = None;
        while Instant::now() < deadline {
            let current = list_display_monitors_windows();
            if let Some(mon) = current
                .iter()
                .find(|m| !existing_names.contains(&m.device_name.to_ascii_uppercase()) && m.is_virtual)
                .or_else(|| {
                    current
                        .iter()
                        .find(|m| !existing_names.contains(&m.device_name.to_ascii_uppercase()))
                })
            {
                new_device = Some(mon.device_name.clone());
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        if let Some(ref dev_name) = new_device {
            if apply_virtual_display_mode(
                dev_name,
                width,
                height,
                fps,
                primary_right.0,
                primary_right.1,
            ) {
                info!(
                    "Configured virtual display {dev_name} to {width}x{height}@{fps}Hz at ({}, {})",
                    primary_right.0, primary_right.1
                );
            } else {
                warn!(
                    "Could not apply exact mode {width}x{height}@{fps}Hz on {dev_name}; keeping Windows default virtual mode"
                );
            }
            // Brief settle time so DXGI reflects the new desktop coordinates.
            std::thread::sleep(Duration::from_millis(120));
        } else {
            warn!("Timed out waiting for newly hot-plugged Parsec virtual display to appear in DXGI");
        }

        Ok((inner, new_device))
    }

    fn resolve_or_extract_admin_script(
        script_filename: &str,
        embedded_src: &str,
        tmp_prefix: &str,
    ) -> Result<(PathBuf, bool)> {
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

        let tmp_path = std::env::temp_dir().join(format!(
            "{tmp_prefix}_{}.ps1",
            std::process::id()
        ));
        std::fs::write(&tmp_path, embedded_src)
            .with_context(|| format!("failed to stage VDD script at {}", tmp_path.display()))?;
        Ok((tmp_path, true))
    }

    pub(super) fn run_admin_script_uac(
        script_filename: &str,
        embedded_src: &str,
        tmp_prefix: &str,
        label: &str,
    ) -> Result<()> {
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
            let wait = unsafe { WaitForSingleObject(sei.hProcess, 180_000) };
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
            bail!("Timed out waiting for Parsec VDD {label} to complete");
        }
        if wait_res.1 && exit_code != 0 {
            bail!("Parsec VDD {label} exited with code {exit_code}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_display_monitors_and_vdd_status_smoke_test() {
        let status = get_vdd_status();
        assert_eq!(status.installed, is_parsec_vdd_installed());
        for mon in &status.monitors {
            assert!(!mon.device_name.is_empty());
            assert!(mon.width > 0 && mon.height > 0);
        }
    }
}
