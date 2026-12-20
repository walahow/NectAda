//! Cross-session file-backed shared-memory triple-buffer video sink
//! (`C:\ProgramData\NectAda\video_frame.shm`) matching the exact binary contract read by
//! `crates/nectada-vcam` (`NectAda Camera`), cross-session Win32 frame event signaling,
//! `VcamConsumerState` (`C:\ProgramData\NectAda\vcam_state.shm`) reader, and an HKLM registry
//! check for whether the virtual camera COM CLSID is visible to Windows 11 `FrameServer`.

use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use anyhow::Result;

use super::VideoSink;

pub const SHM_DIR: &str = r"C:\ProgramData\NectAda";
pub const SHM_FILE_PATH: &str = r"C:\ProgramData\NectAda\video_frame.shm";
pub const SHM_NAME: &str = SHM_FILE_PATH;
pub const SHM_MAGIC: [u8; 4] = *b"NAVF";
pub const SHM_VERSION: u32 = 1;
pub const MAX_WIDTH: usize = 1920;
pub const MAX_HEIGHT: usize = 1080;
pub const MAX_NV12_FRAME_SIZE: usize = MAX_WIDTH * MAX_HEIGHT * 3 / 2;
pub const SLOT_COUNT: usize = 3;

pub const VCAM_STATE_FILE_PATH: &str = r"C:\ProgramData\NectAda\vcam_state.shm";
pub const VCAM_STATE_MAGIC: [u8; 4] = *b"NACS";
pub const VCAM_STATE_VERSION: u32 = 1;

pub const FRAME_EVENT_GLOBAL: &str = r"Global\NectAdaFrameEvent";
pub const FRAME_EVENT_LOCAL: &str = r"Local\NectAdaFrameEvent";

/// Must match `nectada_vcam::VCAM_CLSID_STR`.
pub const VCAM_CLSID_STR: &str = "{9E7CADA0-1080-430F-9F01-4E4543544144}";

/// Per-slot metadata protecting concurrent readers from torn frame dimensions.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlotHeader {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub payload_len: u32,
    pub timestamp_us: u64,
    pub seq: u64,
}

/// Global header at offset 0 of `C:\ProgramData\NectAda\video_frame.shm` (144 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ShmHeader {
    pub magic: [u8; 4],
    pub version: u32,
    pub seq: u64,
    pub active_slot: u32,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub timestamp_us: u64,
    pub slot_count: u32,
    pub slot_capacity: u32,
    pub slots: [SlotHeader; SLOT_COUNT],
}

/// Separate 64-byte consumer-state SHM (`C:\ProgramData\NectAda\vcam_state.shm`) written by
/// `nectada-vcam` (`LOCAL SERVICE` inside Windows 11 `FrameServer`) and read by `nectada-core`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VcamConsumerState {
    pub magic: [u8; 4],
    pub version: u32,
    pub active_consumers: u32,
    pub _pad: u32,
    pub last_request_epoch_ms: u64,
    pub _reserved: [u64; 5],
}

pub const VCAM_STATE_SIZE: usize = std::mem::size_of::<VcamConsumerState>();
pub const SHM_HEADER_SIZE: usize = std::mem::size_of::<ShmHeader>();

pub const fn shm_total_size() -> usize {
    SHM_HEADER_SIZE + SLOT_COUNT * MAX_NV12_FRAME_SIZE
}

pub const SHM_TOTAL_BYTES: usize = shm_total_size();

pub const fn slot_offset(slot_idx: usize) -> usize {
    SHM_HEADER_SIZE + slot_idx * MAX_NV12_FRAME_SIZE
}

pub fn validate_header(hdr: &ShmHeader) -> bool {
    hdr.magic == SHM_MAGIC
        && hdr.version == SHM_VERSION
        && hdr.slot_count as usize == SLOT_COUNT
        && hdr.slot_capacity as usize == MAX_NV12_FRAME_SIZE
}

pub fn validate_vcam_state(state: &VcamConsumerState) -> bool {
    state.magic == VCAM_STATE_MAGIC && state.version == VCAM_STATE_VERSION
}

/// Initialize a freshly mapped `VcamConsumerState` block.
///
/// # Safety
/// `base` must point to a writable, 8-byte aligned region of at least `VCAM_STATE_SIZE` bytes.
pub unsafe fn init_vcam_state_raw(base: *mut u8) {
    let state = VcamConsumerState {
        magic: VCAM_STATE_MAGIC,
        version: VCAM_STATE_VERSION,
        active_consumers: 0,
        _pad: 0,
        last_request_epoch_ms: 0,
        _reserved: [0; 5],
    };
    ptr::write(base as *mut VcamConsumerState, state);
}

/// Evaluate whether `VcamConsumerState` indicates an active virtual camera consumer.
///
/// # Safety
/// `base` must point to a valid readable mapping of at least `VCAM_STATE_SIZE` bytes.
pub unsafe fn has_active_vcam_consumers_raw(base: *const u8, now_epoch_ms: u64) -> bool {
    let st_ptr = base as *const VcamConsumerState;
    let snapshot = ptr::read_volatile(st_ptr);
    if !validate_vcam_state(&snapshot) {
        return false;
    }
    let count_atom = &*(ptr::addr_of!((*st_ptr).active_consumers) as *const AtomicU32);
    let ts_atom = &*(ptr::addr_of!((*st_ptr).last_request_epoch_ms) as *const AtomicU64);
    let active = count_atom.load(Ordering::Acquire);
    let last_req = ts_atom.load(Ordering::Acquire);

    let active_fresh = active > 0
        && (last_req == 0 || now_epoch_ms.saturating_sub(last_req) <= 10_000);
    let recent_request = last_req != 0 && now_epoch_ms.saturating_sub(last_req) <= 3_000;
    active_fresh || recent_request
}

/// Initialize a freshly mapped shared-memory buffer.
///
/// # Safety
/// `base` must point to a writable, 8-byte aligned region of at least `shm_total_size()` bytes.
pub unsafe fn init_mapping(base: *mut u8) {
    let hdr = ShmHeader {
        magic: SHM_MAGIC,
        version: SHM_VERSION,
        seq: 0,
        active_slot: 0,
        width: 0,
        height: 0,
        stride: 0,
        timestamp_us: 0,
        slot_count: SLOT_COUNT as u32,
        slot_capacity: MAX_NV12_FRAME_SIZE as u32,
        slots: [SlotHeader::default(); SLOT_COUNT],
    };
    ptr::write(base as *mut ShmHeader, hdr);
}

/// Zero-copy write into the next triple-buffer slot: acquires `slot[next_slot][..payload_len]`,
/// invokes `writer`, writes per-slot and global metadata, and publishes `active_slot`/`seq`
/// atomically with `Ordering::Release`. If `writer` returns `Err`, nothing is published.
///
/// # Safety
/// `base` must point to an initialized writable mapping of at least `shm_total_size()` bytes.
pub unsafe fn write_frame_with_raw<F>(
    base: *mut u8,
    width: u32,
    height: u32,
    stride: u32,
    timestamp_us: u64,
    payload_len: usize,
    writer: F,
) -> Result<u64>
where
    F: FnOnce(&mut [u8]) -> Result<()>,
{
    if payload_len > MAX_NV12_FRAME_SIZE {
        anyhow::bail!(
            "NV12 frame size {} exceeds SHM slot capacity {}",
            payload_len,
            MAX_NV12_FRAME_SIZE
        );
    }

    let hdr_ptr = base as *mut ShmHeader;
    let active_atom = &*(ptr::addr_of!((*hdr_ptr).active_slot) as *const AtomicU32);
    let seq_atom = &*(ptr::addr_of!((*hdr_ptr).seq) as *const AtomicU64);

    let prev_slot = active_atom.load(Ordering::Relaxed) as usize % SLOT_COUNT;
    let next_slot = (prev_slot + 1) % SLOT_COUNT;
    let next_seq = seq_atom.load(Ordering::Relaxed).wrapping_add(1).max(1);

    let dst_slice = std::slice::from_raw_parts_mut(base.add(slot_offset(next_slot)), payload_len);
    writer(dst_slice)?;

    let slot_hdr = SlotHeader {
        width,
        height,
        stride,
        payload_len: payload_len as u32,
        timestamp_us,
        seq: next_seq,
    };
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).slots[next_slot]), slot_hdr);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).width), width);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).height), height);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).stride), stride);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).timestamp_us), timestamp_us);

    active_atom.store(next_slot as u32, Ordering::Release);
    seq_atom.store(next_seq, Ordering::Release);
    Ok(next_seq)
}

/// Write an NV12 frame into the next triple-buffer slot and publish atomically.
///
/// # Safety
/// `base` must point to an initialized writable mapping of at least `shm_total_size()` bytes.
pub unsafe fn write_frame_raw(
    base: *mut u8,
    width: u32,
    height: u32,
    stride: u32,
    timestamp_us: u64,
    nv12: &[u8],
) -> Result<u64> {
    write_frame_with_raw(
        base,
        width,
        height,
        stride,
        timestamp_us,
        nv12.len(),
        |slot| {
            slot.copy_from_slice(nv12);
            Ok(())
        },
    )
}

/// Zero all 3 triple-buffer frame slots and reset header `seq = 0` so raw webcam frames
/// do not linger on disk or in FrameServer after camera stop or disconnect (H-02).
///
/// # Safety
/// `base` must point to an initialized writable mapping of at least `shm_total_size()` bytes.
pub unsafe fn clear_frames_raw(base: *mut u8) {
    let hdr_ptr = base as *mut ShmHeader;
    let seq_atom = &*(ptr::addr_of!((*hdr_ptr).seq) as *const AtomicU64);
    seq_atom.store(0, Ordering::Release);
    for slot in 0..SLOT_COUNT {
        ptr::write_bytes(base.add(slot_offset(slot)), 0, MAX_NV12_FRAME_SIZE);
        ptr::write(ptr::addr_of_mut!((*hdr_ptr).slots[slot]), SlotHeader::default());
    }
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).width), 0);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).height), 0);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).stride), 0);
    ptr::write(ptr::addr_of_mut!((*hdr_ptr).timestamp_us), 0);
}

/// Check whether the NectAda COM virtual camera CLSID is registered in `HKLM`
/// (required for Windows 11 `FrameServer` running in Session 0 under `LOCAL SERVICE`).
#[cfg(windows)]
pub fn is_vcam_registered() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    };

    let subkey: Vec<u16> = format!("SOFTWARE\\Classes\\CLSID\\{VCAM_CLSID_STR}\\InprocServer32")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
    };
    if status == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return true;
    }
    false
}

#[cfg(not(windows))]
pub fn is_vcam_registered() -> bool {
    false
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use anyhow::Context;
    use parking_lot::Mutex;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SetSecurityInfo, SDDL_REVISION_1,
        SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateDirectoryW, CreateFileW, GetFileInformationByHandle, GetFileSizeEx, SetEndOfFile,
        SetFileAttributesW, SetFilePointerEx, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TEMPORARY, FILE_BEGIN,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_ALWAYS, OPEN_EXISTING,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS, FILE_MAP_READ,
        MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY, PAGE_READWRITE,
    };
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};

    const WRITE_DAC_ACCESS: u32 = 0x0004_0000;
    const SHM_DIR_W: PCWSTR = w!(r"C:\ProgramData\NectAda");
    const SHM_FILE_PATH_W: PCWSTR = w!(r"C:\ProgramData\NectAda\video_frame.shm");
    const VCAM_STATE_FILE_PATH_W: PCWSTR = w!(r"C:\ProgramData\NectAda\vcam_state.shm");
    const FRAME_EVENT_GLOBAL_W: PCWSTR = w!(r"Global\NectAdaFrameEvent");
    const FRAME_EVENT_LOCAL_W: PCWSTR = w!(r"Local\NectAdaFrameEvent");

    struct OwnedSd(PSECURITY_DESCRIPTOR);

    impl OwnedSd {
        fn from_sddl(sddl: PCWSTR) -> Option<Self> {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            let res = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl,
                    SDDL_REVISION_1,
                    &mut sd,
                    None,
                )
            };
            if res.is_ok() && !sd.0.is_null() {
                Some(Self(sd))
            } else {
                None
            }
        }

        fn as_attrs(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.0 .0,
                bInheritHandle: false.into(),
            }
        }

        fn apply_to_handle(&self, handle: HANDLE) {
            let mut present = windows::Win32::Foundation::BOOL(0);
            let mut defaulted = windows::Win32::Foundation::BOOL(0);
            let mut dacl: *mut ACL = std::ptr::null_mut();
            unsafe {
                if GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted)
                    .is_ok()
                    && present.as_bool()
                {
                    let _ = SetSecurityInfo(
                        handle,
                        SE_FILE_OBJECT,
                        DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                        None,
                        None,
                        Some(dacl),
                        None,
                    );
                }
            }
        }
    }

    impl Drop for OwnedSd {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                unsafe {
                    let _ = LocalFree(HLOCAL(self.0 .0));
                }
            }
        }
    }

    fn ensure_shm_dir(user_sid: Option<&str>) -> Result<()> {
        if std::path::Path::new(SHM_DIR).is_dir() {
            return Ok(());
        }
        let dir_sddl_str = match user_sid {
            Some(sid) => format!(
                "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})(A;OICI;FRFX;;;LS)"
            ),
            None => "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;OICI;FRFX;;;LS)"
                .to_string(),
        };
        let dir_sddl_w: Vec<u16> = dir_sddl_str.encode_utf16().chain(std::iter::once(0)).collect();
        let dir_sd = OwnedSd::from_sddl(PCWSTR(dir_sddl_w.as_ptr()));
        let dir_sa = dir_sd.as_ref().map(|s| s.as_attrs());
        let dir_sa_ptr = dir_sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
        match unsafe { CreateDirectoryW(SHM_DIR_W, dir_sa_ptr) } {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERROR_ALREADY_EXISTS.to_hresult() => Ok(()),
            Err(_) => std::fs::create_dir_all(SHM_DIR)
                .with_context(|| format!("failed to create SHM directory {SHM_DIR}")),
        }
    }

    /// Ensure `C:\ProgramData\NectAda\vcam_state.shm` exists (64 bytes, `FILE_ATTRIBUTE_TEMPORARY`,
    /// protected DACL granting `SY/BA/CurrentUser: FA` and `LOCAL SERVICE: FRFW`) so Windows 11
    /// `FrameServer` can always open and update consumer counts/heartbeats without weakening
    /// `video_frame.shm`'s read-only `FR` DACL.
    pub(crate) fn ensure_vcam_state_file() -> Result<()> {
        let user_sid = crate::trust::current_user_sid_string();
        ensure_shm_dir(user_sid.as_deref())?;

        let state_sddl_str = match &user_sid {
            Some(sid) => format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{sid})(A;;FRFW;;;LS)"),
            None => "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)(A;;FRFW;;;LS)".to_string(),
        };
        let state_sddl_w: Vec<u16> = state_sddl_str
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let state_sd = OwnedSd::from_sddl(PCWSTR(state_sddl_w.as_ptr()));
        let state_sa = state_sd.as_ref().map(|s| s.as_attrs());
        let state_sa_ptr = state_sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

        let file_handle = unsafe {
            CreateFileW(
                VCAM_STATE_FILE_PATH_W,
                GENERIC_READ.0 | GENERIC_WRITE.0 | WRITE_DAC_ACCESS,
                share,
                state_sa_ptr,
                OPEN_ALWAYS,
                FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                None,
            )
            .or_else(|_| {
                CreateFileW(
                    VCAM_STATE_FILE_PATH_W,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    share,
                    state_sa_ptr,
                    OPEN_ALWAYS,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )
            })
        }
        .with_context(|| format!("CreateFileW failed for {VCAM_STATE_FILE_PATH}"))?;

        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file_handle, &mut info) }.is_ok() {
            if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                anyhow::bail!(
                    "Refusing to open VCam state SHM: {VCAM_STATE_FILE_PATH} is a reparse point/symlink"
                );
            }
            if (info.dwFileAttributes & FILE_ATTRIBUTE_TEMPORARY.0) == 0 {
                unsafe {
                    let _ = SetFileAttributesW(VCAM_STATE_FILE_PATH_W, FILE_ATTRIBUTE_TEMPORARY);
                }
            }
        }
        if let Some(sd) = &state_sd {
            sd.apply_to_handle(file_handle);
        }

        let mut file_size = 0i64;
        let size_ok = unsafe { GetFileSizeEx(file_handle, &mut file_size) }.is_ok();
        if !size_ok || file_size != VCAM_STATE_SIZE as i64 {
            if let Err(err) = unsafe {
                SetFilePointerEx(file_handle, VCAM_STATE_SIZE as i64, None, FILE_BEGIN)
                    .and_then(|_| SetEndOfFile(file_handle))
            } {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return Err(err).with_context(|| {
                    format!("failed to size {VCAM_STATE_FILE_PATH} to {VCAM_STATE_SIZE} bytes")
                });
            }
        }

        if let Ok(map_handle) = unsafe {
            CreateFileMappingW(
                file_handle,
                None,
                PAGE_READWRITE,
                0,
                VCAM_STATE_SIZE as u32,
                None,
            )
        } {
            let view =
                unsafe { MapViewOfFile(map_handle, FILE_MAP_ALL_ACCESS, 0, 0, VCAM_STATE_SIZE) };
            if !view.Value.is_null() {
                unsafe {
                    let st = &*(view.Value as *const VcamConsumerState);
                    if !validate_vcam_state(st) {
                        init_vcam_state_raw(view.Value as *mut u8);
                    }
                    let _ = UnmapViewOfFile(view);
                }
            }
            unsafe {
                let _ = CloseHandle(map_handle);
            }
        }

        unsafe {
            let _ = CloseHandle(file_handle);
        }
        Ok(())
    }

    struct WinVcamStateReader {
        file_handle: HANDLE,
        map_handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
    }

    // SAFETY: Read-only mapping valid until Drop; accessed via atomic loads.
    unsafe impl Send for WinVcamStateReader {}
    unsafe impl Sync for WinVcamStateReader {}

    impl WinVcamStateReader {
        fn open() -> Option<Self> {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            let file_handle = unsafe {
                CreateFileW(
                    VCAM_STATE_FILE_PATH_W,
                    GENERIC_READ.0,
                    share,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )
            }
            .ok()?;

            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file_handle, &mut info) }.is_err()
                || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
            {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return None;
            }

            let mut file_size = 0i64;
            if unsafe { GetFileSizeEx(file_handle, &mut file_size) }.is_err()
                || file_size < VCAM_STATE_SIZE as i64
            {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return None;
            }

            let Ok(map_handle) = (unsafe {
                CreateFileMappingW(
                    file_handle,
                    None,
                    PAGE_READONLY,
                    0,
                    VCAM_STATE_SIZE as u32,
                    None,
                )
            }) else {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return None;
            };

            let view = unsafe { MapViewOfFile(map_handle, FILE_MAP_READ, 0, 0, VCAM_STATE_SIZE) };
            if view.Value.is_null() {
                unsafe {
                    let _ = CloseHandle(map_handle);
                    let _ = CloseHandle(file_handle);
                }
                return None;
            }

            Some(Self {
                file_handle,
                map_handle,
                view,
            })
        }

        fn has_active_consumers(&self) -> bool {
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64);
            unsafe { has_active_vcam_consumers_raw(self.view.Value as *const u8, now_ms) }
        }
    }

    impl Drop for WinVcamStateReader {
        fn drop(&mut self) {
            unsafe {
                if !self.view.Value.is_null() {
                    let _ = UnmapViewOfFile(self.view);
                }
                if !self.map_handle.is_invalid() {
                    let _ = CloseHandle(self.map_handle);
                }
                if !self.file_handle.is_invalid() {
                    let _ = CloseHandle(self.file_handle);
                }
            }
        }
    }

    pub(crate) fn has_active_vcam_consumers() -> bool {
        static STATE_READER: OnceLock<Mutex<Option<WinVcamStateReader>>> = OnceLock::new();
        let lock = STATE_READER.get_or_init(|| Mutex::new(WinVcamStateReader::open()));
        let mut guard = lock.lock();
        if guard.is_none() {
            *guard = WinVcamStateReader::open();
        }
        guard.as_ref().map_or(false, |r| r.has_active_consumers())
    }

    pub(crate) struct WinShmWriter {
        file_handle: HANDLE,
        map_handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        frame_event: Option<HANDLE>,
        last_event_retry: Option<Instant>,
    }

    // SAFETY: Owned exclusively via `&mut self` until Drop unmaps and closes handles.
    unsafe impl Send for WinShmWriter {}
    unsafe impl Sync for WinShmWriter {}

    impl WinShmWriter {
        pub(crate) fn open() -> Result<Self> {
            // Security (H-02): Protected DACL (`D:P`) granting access ONLY to:
            // - SYSTEM (SY) and Administrators (BA): Full Access
            // - Current user's explicit SID: Full Access (not BUILTIN\Users or OWNER RIGHTS)
            // - LOCAL SERVICE (LS): Read only (Windows 11 FrameServer brokers frames via Camera Privacy!)
            // Explicitly EXCLUDES BUILTIN\Users (BU) and ALL APPLICATION PACKAGES (AC) so other local
            // users and sandboxed UWP/browser apps cannot bypass Windows Camera Privacy controls.
            let user_sid = crate::trust::current_user_sid_string();
            ensure_shm_dir(user_sid.as_deref())?;

            // Ensure separate 64-byte consumer-state SHM exists with LS read+write DACL so
            // FrameServer can publish active consumer counts without touching video_frame.shm ACL.
            let _ = ensure_vcam_state_file();

            let file_sddl_str = match &user_sid {
                Some(sid) => format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{sid})(A;;FR;;;LS)"),
                None => "D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)(A;;FR;;;LS)".to_string(),
            };
            let file_sddl_w: Vec<u16> = file_sddl_str
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            let file_sd = OwnedSd::from_sddl(PCWSTR(file_sddl_w.as_ptr()));
            let file_sa = file_sd.as_ref().map(|s| s.as_attrs());
            let file_sa_ptr = file_sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

            // Open with FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT so Windows Cache
            // Manager keeps the 93.3 MB/s NV12 triple-buffer RAM-resident instead of flushing raw
            // frames to SSD, while rejecting symlinks/junctions and tightening legacy ACLs.
            let file_handle = unsafe {
                CreateFileW(
                    SHM_FILE_PATH_W,
                    GENERIC_READ.0 | GENERIC_WRITE.0 | WRITE_DAC_ACCESS,
                    share,
                    file_sa_ptr,
                    OPEN_ALWAYS,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )
                .or_else(|_| {
                    CreateFileW(
                        SHM_FILE_PATH_W,
                        GENERIC_READ.0 | GENERIC_WRITE.0,
                        share,
                        file_sa_ptr,
                        OPEN_ALWAYS,
                        FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                        None,
                    )
                })
            }
            .with_context(|| format!("CreateFileW failed for {SHM_FILE_PATH}"))?;

            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file_handle, &mut info) }.is_ok() {
                if (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
                    unsafe {
                        let _ = CloseHandle(file_handle);
                    }
                    anyhow::bail!(
                        "Refusing to open SHM file: {SHM_FILE_PATH} is a reparse point/symlink"
                    );
                }
                if (info.dwFileAttributes & FILE_ATTRIBUTE_TEMPORARY.0) == 0 {
                    unsafe {
                        let _ = SetFileAttributesW(SHM_FILE_PATH_W, FILE_ATTRIBUTE_TEMPORARY);
                    }
                }
            }
            if let Some(sd) = &file_sd {
                sd.apply_to_handle(file_handle);
            }

            let mut file_size = 0i64;
            let size_ok = unsafe { GetFileSizeEx(file_handle, &mut file_size) }.is_ok();
            if !size_ok || file_size != SHM_TOTAL_BYTES as i64 {
                if let Err(err) = unsafe {
                    SetFilePointerEx(file_handle, SHM_TOTAL_BYTES as i64, None, FILE_BEGIN)
                        .and_then(|_| SetEndOfFile(file_handle))
                } {
                    unsafe {
                        let _ = CloseHandle(file_handle);
                    }
                    return Err(err).with_context(|| {
                        format!("failed to size {SHM_FILE_PATH} to {SHM_TOTAL_BYTES} bytes")
                    });
                }
            }

            let size_high = (SHM_TOTAL_BYTES >> 32) as u32;
            let size_low = (SHM_TOTAL_BYTES & 0xFFFF_FFFF) as u32;
            let map_handle = match unsafe {
                CreateFileMappingW(file_handle, None, PAGE_READWRITE, size_high, size_low, None)
            } {
                Ok(h) => h,
                Err(err) => {
                    unsafe {
                        let _ = CloseHandle(file_handle);
                    }
                    return Err(err)
                        .with_context(|| format!("CreateFileMappingW failed for {SHM_FILE_PATH}"));
                }
            };

            let view =
                unsafe { MapViewOfFile(map_handle, FILE_MAP_ALL_ACCESS, 0, 0, SHM_TOTAL_BYTES) };
            if view.Value.is_null() {
                unsafe {
                    let _ = CloseHandle(map_handle);
                    let _ = CloseHandle(file_handle);
                }
                anyhow::bail!("MapViewOfFile failed for SharedMemoryVideoSink ({SHM_FILE_PATH})");
            }

            unsafe {
                let hdr = &*(view.Value as *const ShmHeader);
                if !validate_header(hdr) {
                    init_mapping(view.Value as *mut u8);
                }
            }
            let mut this = Self {
                file_handle,
                map_handle,
                view,
                frame_event: None,
                last_event_retry: None,
            };
            this.try_open_event();
            Ok(this)
        }

        fn try_open_event(&mut self) {
            self.last_event_retry = Some(Instant::now());
            let opened = unsafe {
                OpenEventW(EVENT_MODIFY_STATE, false, FRAME_EVENT_GLOBAL_W)
                    .or_else(|_| OpenEventW(EVENT_MODIFY_STATE, false, FRAME_EVENT_LOCAL_W))
            };
            if let Ok(h) = opened {
                if !h.is_invalid() {
                    self.frame_event = Some(h);
                }
            }
        }

        fn signal_frame_event(&mut self) {
            if self.frame_event.is_none() {
                let should_retry = self
                    .last_event_retry
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(1));
                if should_retry {
                    self.try_open_event();
                }
            }
            if let Some(h) = self.frame_event {
                if unsafe { SetEvent(h) }.is_err() {
                    unsafe {
                        let _ = CloseHandle(h);
                    }
                    self.frame_event = None;
                }
            }
        }

        pub(crate) fn write_frame_in_place<F>(
            &mut self,
            width: u32,
            height: u32,
            stride: u32,
            timestamp_us: u64,
            payload_len: usize,
            writer: F,
        ) -> Result<u64>
        where
            F: FnOnce(&mut [u8]) -> Result<()>,
        {
            let seq = unsafe {
                write_frame_with_raw(
                    self.view.Value as *mut u8,
                    width,
                    height,
                    stride,
                    timestamp_us,
                    payload_len,
                    writer,
                )
            }?;
            self.signal_frame_event();
            Ok(seq)
        }

        pub(crate) fn write_frame(
            &mut self,
            width: u32,
            height: u32,
            stride: u32,
            timestamp_us: u64,
            nv12: &[u8],
        ) -> Result<u64> {
            self.write_frame_in_place(width, height, stride, timestamp_us, nv12.len(), |slot| {
                slot.copy_from_slice(nv12);
                Ok(())
            })
        }

        pub(crate) fn clear_frames(&mut self) {
            if !self.view.Value.is_null() {
                unsafe {
                    clear_frames_raw(self.view.Value as *mut u8);
                }
            }
        }
    }

    impl Drop for WinShmWriter {
        fn drop(&mut self) {
            unsafe {
                if let Some(h) = self.frame_event.take() {
                    if !h.is_invalid() {
                        let _ = CloseHandle(h);
                    }
                }
                if !self.view.Value.is_null() {
                    // Zero out residual raw webcam frames on disk before unmapping (H-02).
                    clear_frames_raw(self.view.Value as *mut u8);
                    let _ = UnmapViewOfFile(self.view);
                }
                if !self.map_handle.is_invalid() {
                    let _ = CloseHandle(self.map_handle);
                }
                if !self.file_handle.is_invalid() {
                    let _ = CloseHandle(self.file_handle);
                }
            }
        }
    }
}

/// Ensure `C:\ProgramData\NectAda\vcam_state.shm` exists with the protected `LOCAL SERVICE: FRFW`
/// DACL so Windows 11 `FrameServer` can publish active consumer counts immediately.
#[cfg(windows)]
pub(crate) fn ensure_vcam_state_file() -> Result<()> {
    win_impl::ensure_vcam_state_file()
}

/// Returns `true` if Windows 11 `FrameServer` reports at least one active virtual camera consumer
/// (with fresh heartbeat) or a `RequestSample` within the last 3,000 ms; returns `false` if
/// `vcam_state.shm` does not exist or no consumers are active.
pub fn has_active_vcam_consumers() -> bool {
    #[cfg(windows)]
    {
        win_impl::has_active_vcam_consumers()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Writes decoded NV12 frames into the triple-buffered cross-session file mapping
/// (`C:\ProgramData\NectAda\video_frame.shm`) read by the `NectAda Camera` Win11
/// virtual camera COM source inside `FrameServer`.
pub struct SharedMemoryVideoSink {
    #[cfg(windows)]
    writer: win_impl::WinShmWriter,
    #[cfg(not(windows))]
    seq: u64,
}

/// Convenience alias matching Phase 2 naming.
pub type ShmVideoSink = SharedMemoryVideoSink;

impl SharedMemoryVideoSink {
    pub fn open() -> Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self {
                writer: win_impl::WinShmWriter::open()?,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self { seq: 0 })
        }
    }

    /// Zero-copy slot write directly into the mapped triple-buffer slot, followed by atomic
    /// publish and Win32 frame-event wakeup (`Global\NectAdaFrameEvent`).
    pub fn write_frame_in_place<F>(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        timestamp_us: u64,
        payload_len: usize,
        writer: F,
    ) -> Result<u64>
    where
        F: FnOnce(&mut [u8]) -> Result<()>,
    {
        #[cfg(windows)]
        {
            self.writer.write_frame_in_place(
                width,
                height,
                stride,
                timestamp_us,
                payload_len,
                writer,
            )
        }
        #[cfg(not(windows))]
        {
            let _ = (width, height, stride, timestamp_us);
            let mut scratch = vec![0u8; payload_len];
            writer(&mut scratch)?;
            self.seq = self.seq.wrapping_add(1).max(1);
            Ok(self.seq)
        }
    }

    pub fn clear_frames(&mut self) {
        #[cfg(windows)]
        {
            self.writer.clear_frames();
        }
    }
}

impl VideoSink for SharedMemoryVideoSink {
    fn write_nv12(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        timestamp_us: u64,
        nv12: &[u8],
    ) -> Result<u64> {
        #[cfg(windows)]
        {
            self.writer
                .write_frame(width, height, stride, timestamp_us, nv12)
        }
        #[cfg(not(windows))]
        {
            let _ = (width, height, stride, timestamp_us, nv12);
            self.seq = self.seq.wrapping_add(1).max(1);
            Ok(self.seq)
        }
    }

    fn write_nv12_in_place(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        timestamp_us: u64,
        payload_len: usize,
        writer: &mut dyn FnMut(&mut [u8]) -> Result<()>,
    ) -> Result<u64> {
        self.write_frame_in_place(width, height, stride, timestamp_us, payload_len, |slot| {
            writer(slot)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shm_header_matches_vcam_contract_layout() {
        assert_eq!(std::mem::size_of::<SlotHeader>(), 32);
        assert_eq!(std::mem::align_of::<SlotHeader>(), 8);
        assert_eq!(SHM_HEADER_SIZE, 144);
        assert_eq!(std::mem::align_of::<ShmHeader>(), 8);
        assert_eq!(slot_offset(0), 144);
        assert_eq!(slot_offset(1), 144 + MAX_NV12_FRAME_SIZE);
        assert_eq!(slot_offset(2), 144 + 2 * MAX_NV12_FRAME_SIZE);
        assert_eq!(shm_total_size(), 144 + 3 * MAX_NV12_FRAME_SIZE);
        assert_eq!(VCAM_STATE_SIZE, 64);
        assert_eq!(std::mem::align_of::<VcamConsumerState>(), 8);
    }

    #[test]
    fn shm_writer_publishes_monotonic_seq_and_wraps_slots() {
        let words = shm_total_size().div_ceil(8);
        let mut backing = vec![0u64; words];
        let base = backing.as_mut_ptr() as *mut u8;

        unsafe {
            init_mapping(base);
            let frame = vec![0x5Au8; 64 * 64 * 3 / 2];
            for i in 1..=5u64 {
                let seq = write_frame_raw(base, 64, 64, 64, i * 33_333, &frame).unwrap();
                assert_eq!(seq, i);
                let hdr = &*(base as *const ShmHeader);
                assert!(validate_header(hdr));
                assert_eq!(hdr.seq, i);
                assert_eq!(hdr.active_slot as usize, (i as usize) % SLOT_COUNT);
                assert_eq!(hdr.slots[hdr.active_slot as usize].seq, i);
            }
            clear_frames_raw(base);
            let hdr = &*(base as *const ShmHeader);
            assert_eq!(hdr.seq, 0);
            assert_eq!(hdr.slots[0].payload_len, 0);
        }
    }

    #[test]
    fn write_frame_with_raw_writes_in_place_and_rolls_back_on_error() {
        let words = shm_total_size().div_ceil(8);
        let mut backing = vec![0u64; words];
        let base = backing.as_mut_ptr() as *mut u8;

        unsafe {
            init_mapping(base);
            let len = 32 * 32 * 3 / 2;
            let seq = write_frame_with_raw(base, 32, 32, 32, 9_999, len, |slot| {
                assert_eq!(slot.len(), len);
                slot.fill(0xAB);
                Ok(())
            })
            .unwrap();
            assert_eq!(seq, 1);

            let hdr = &*(base as *const ShmHeader);
            assert_eq!(hdr.seq, 1);
            assert_eq!(hdr.active_slot, 1);
            let slot_bytes = std::slice::from_raw_parts(base.add(slot_offset(1)), len);
            assert!(slot_bytes.iter().all(|&b| b == 0xAB));

            // Failing writer must NOT advance seq or active_slot.
            let err = write_frame_with_raw(base, 32, 32, 32, 10_000, len, |_| {
                anyhow::bail!("simulated encode failure")
            });
            assert!(err.is_err());
            assert_eq!(hdr.seq, 1);
            assert_eq!(hdr.active_slot, 1);
        }
    }

    #[test]
    fn vcam_consumer_state_liveness_rules() {
        let mut backing = [0u64; 8];
        let base = backing.as_mut_ptr() as *mut u8;

        unsafe {
            // Uninitialized magic -> false
            assert!(!has_active_vcam_consumers_raw(base, 50_000));

            init_vcam_state_raw(base);
            let st = &mut *(base as *mut VcamConsumerState);
            assert!(validate_vcam_state(st));
            // 0 consumers, ts=0 -> false
            assert!(!has_active_vcam_consumers_raw(base, 50_000));

            // 1 consumer, ts=0 -> true (just started, before first RequestSample)
            st.active_consumers = 1;
            st.last_request_epoch_ms = 0;
            assert!(has_active_vcam_consumers_raw(base, 50_000));

            // 1 consumer, fresh within 10s -> true
            st.last_request_epoch_ms = 42_000;
            assert!(has_active_vcam_consumers_raw(base, 50_000));

            // 1 consumer, stale >10s (crashed FrameServer) -> false
            st.last_request_epoch_ms = 39_000;
            assert!(!has_active_vcam_consumers_raw(base, 50_000));

            // 0 consumers, recent RequestSample within 3s -> true
            st.active_consumers = 0;
            st.last_request_epoch_ms = 48_000;
            assert!(has_active_vcam_consumers_raw(base, 50_000));

            // 0 consumers, stale >3s -> false
            st.last_request_epoch_ms = 46_000;
            assert!(!has_active_vcam_consumers_raw(base, 50_000));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_shm_open_tightens_acl_and_clears_on_drop() {
        {
            let mut sink = SharedMemoryVideoSink::open().expect("open SHM sink");
            let frame_len = 64 * 64 * 3 / 2;
            let seq = sink
                .write_frame_in_place(64, 64, 64, 1234, frame_len, |slot| {
                    slot.fill(0x22);
                    Ok(())
                })
                .unwrap();
            assert!(seq >= 1);
            // vcam_state.shm must also be initialized on open()
            assert!(std::path::Path::new(VCAM_STATE_FILE_PATH).exists());
            assert_eq!(
                std::fs::metadata(VCAM_STATE_FILE_PATH).unwrap().len(),
                VCAM_STATE_SIZE as u64
            );
        }
        // After Drop, header seq and frame bytes on disk must be zeroed (H-02)
        let bytes = std::fs::read(SHM_FILE_PATH).expect("read SHM file");
        assert_eq!(bytes.len(), SHM_TOTAL_BYTES);
        let hdr = unsafe { &*(bytes.as_ptr() as *const ShmHeader) };
        assert_eq!(hdr.seq, 0);
        assert!(bytes[slot_offset(0)..slot_offset(0) + 64].iter().all(|&b| b == 0));
    }
}
