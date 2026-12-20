//! Shared-memory triple-buffer contract for NV12 video frames between
//! `nectada-core` (writer) and `nectada-vcam` (reader), cross-session Win32 frame
//! notification event, and `VcamConsumerState` heartbeat SHM.

use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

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

/// Global header at offset 0 of `C:\ProgramData\NectAda\video_frame.shm`.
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
/// `nectada-vcam` (Session 0 `FrameServer` / `LOCAL SERVICE`) and read by `nectada-core`.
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

/// Total byte size of the triple-buffered shared memory mapping.
pub const fn shm_total_size() -> usize {
    SHM_HEADER_SIZE + SLOT_COUNT * MAX_NV12_FRAME_SIZE
}

pub const SHM_TOTAL_BYTES: usize = shm_total_size();

/// Byte offset of a triple-buffer slot payload within the mapping.
pub const fn slot_offset(slot_idx: usize) -> usize {
    SHM_HEADER_SIZE + slot_idx * MAX_NV12_FRAME_SIZE
}

/// Snapshot metadata returned when a frame is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMeta {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub timestamp_us: u64,
    pub seq: u64,
}

/// Validate that a mapped header matches the NectAda SHM contract.
pub fn validate_header(hdr: &ShmHeader) -> bool {
    hdr.magic == SHM_MAGIC
        && hdr.version == SHM_VERSION
        && hdr.slot_count as usize == SLOT_COUNT
        && hdr.slot_capacity as usize == MAX_NV12_FRAME_SIZE
}

/// Validate that a mapped consumer-state block matches the NectAda `NACS` v1 contract.
pub fn validate_vcam_state(state: &VcamConsumerState) -> bool {
    state.magic == VCAM_STATE_MAGIC && state.version == VCAM_STATE_VERSION
}

/// Initialize a freshly allocated `VcamConsumerState` buffer.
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

/// Increment active consumer count and refresh `last_request_epoch_ms`.
///
/// # Safety
/// `base` must point to a valid, initialized `VcamConsumerState` mapping.
pub unsafe fn vcam_state_inc_raw(base: *mut u8, now_epoch_ms: u64) -> u32 {
    let st = base as *mut VcamConsumerState;
    let count_atom = &*(ptr::addr_of!((*st).active_consumers) as *const AtomicU32);
    let ts_atom = &*(ptr::addr_of!((*st).last_request_epoch_ms) as *const AtomicU64);
    ts_atom.store(now_epoch_ms, Ordering::Release);
    count_atom.fetch_add(1, Ordering::AcqRel).saturating_add(1)
}

/// Saturating decrement of active consumer count. Clears `last_request_epoch_ms` when count hits 0.
///
/// # Safety
/// `base` must point to a valid, initialized `VcamConsumerState` mapping.
pub unsafe fn vcam_state_dec_raw(base: *mut u8) -> u32 {
    let st = base as *mut VcamConsumerState;
    let count_atom = &*(ptr::addr_of!((*st).active_consumers) as *const AtomicU32);
    let ts_atom = &*(ptr::addr_of!((*st).last_request_epoch_ms) as *const AtomicU64);
    let mut cur = count_atom.load(Ordering::Acquire);
    let new_val = loop {
        let next = cur.saturating_sub(1);
        match count_atom.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => break next,
            Err(observed) => cur = observed,
        }
    };
    if new_val == 0 {
        ts_atom.store(0, Ordering::Release);
    }
    new_val
}

/// Update `last_request_epoch_ms` inside `RequestSample`.
///
/// # Safety
/// `base` must point to a valid, initialized `VcamConsumerState` mapping.
pub unsafe fn vcam_state_touch_raw(base: *mut u8, now_epoch_ms: u64) {
    let st = base as *mut VcamConsumerState;
    let ts_atom = &*(ptr::addr_of!((*st).last_request_epoch_ms) as *const AtomicU64);
    ts_atom.store(now_epoch_ms, Ordering::Release);
}

/// Current Unix epoch time in milliseconds.
pub fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Initialize a freshly allocated shared-memory buffer.
///
/// # Safety
/// `base` must point to a writable region of at least `shm_total_size()` bytes,
/// properly aligned for `ShmHeader` (8-byte aligned).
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
) -> anyhow::Result<u64> {
    if nv12.len() > MAX_NV12_FRAME_SIZE {
        anyhow::bail!(
            "NV12 frame size {} exceeds SHM slot capacity {}",
            nv12.len(),
            MAX_NV12_FRAME_SIZE
        );
    }

    let hdr_ptr = base as *mut ShmHeader;
    let active_atom = &*(ptr::addr_of!((*hdr_ptr).active_slot) as *const AtomicU32);
    let seq_atom = &*(ptr::addr_of!((*hdr_ptr).seq) as *const AtomicU64);

    let prev_slot = active_atom.load(Ordering::Relaxed) as usize % SLOT_COUNT;
    let next_slot = (prev_slot + 1) % SLOT_COUNT;
    let next_seq = seq_atom.load(Ordering::Relaxed).wrapping_add(1).max(1);

    let dst = base.add(slot_offset(next_slot));
    ptr::copy_nonoverlapping(nv12.as_ptr(), dst, nv12.len());

    let slot_hdr = SlotHeader {
        width,
        height,
        stride,
        payload_len: nv12.len() as u32,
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

/// Peek the current published sequence number without copying any frame bytes.
///
/// # Safety
/// `base` must point to a valid mapping of at least `shm_total_size()` bytes.
pub unsafe fn peek_seq_raw(base: *const u8) -> u64 {
    let hdr_ptr = base as *const ShmHeader;
    let header_snapshot = ptr::read_volatile(hdr_ptr);
    if !validate_header(&header_snapshot) {
        return 0;
    }
    let seq_atom = &*(ptr::addr_of!((*hdr_ptr).seq) as *const AtomicU64);
    seq_atom.load(Ordering::Acquire)
}

/// Zero-copy seqlock read: passes `&[u8]` of the active triple-buffer slot directly to `f`
/// and validates that the writer did not lap the slot during the callback.
///
/// If `only_if_newer_than` is `Some(last_seq)`, returns `None` when `seq == last_seq`.
///
/// # Safety
/// `base` must point to a valid mapping of at least `shm_total_size()` bytes.
pub unsafe fn read_frame_with_raw<R, F>(
    base: *const u8,
    only_if_newer_than: Option<u64>,
    mut f: F,
) -> Option<(FrameMeta, R)>
where
    F: FnMut(&[u8], FrameMeta) -> R,
{
    let hdr_ptr = base as *const ShmHeader;
    let header_snapshot = ptr::read_volatile(hdr_ptr);
    if !validate_header(&header_snapshot) {
        return None;
    }

    let seq_atom = &*(ptr::addr_of!((*hdr_ptr).seq) as *const AtomicU64);
    let active_atom = &*(ptr::addr_of!((*hdr_ptr).active_slot) as *const AtomicU32);

    for _attempt in 0..3 {
        let seq_before = seq_atom.load(Ordering::Acquire);
        if seq_before == 0 {
            return None;
        }
        if let Some(last_seq) = only_if_newer_than {
            if seq_before == last_seq {
                return None;
            }
        }
        let slot_idx = (active_atom.load(Ordering::Acquire) as usize) % SLOT_COUNT;
        let slot_hdr = ptr::read_volatile(ptr::addr_of!((*hdr_ptr).slots[slot_idx]));
        let payload_len = slot_hdr.payload_len as usize;
        if payload_len == 0 || payload_len > MAX_NV12_FRAME_SIZE {
            return None;
        }

        let meta = FrameMeta {
            width: slot_hdr.width,
            height: slot_hdr.height,
            stride: slot_hdr.stride,
            timestamp_us: slot_hdr.timestamp_us,
            seq: slot_hdr.seq,
        };
        let src = std::slice::from_raw_parts(base.add(slot_offset(slot_idx)), payload_len);
        let value = f(src, meta);

        // Confirm writer didn't lap this slot during the copy (3-slot ring allows 2 writes safely).
        let seq_after = seq_atom.load(Ordering::Acquire);
        if seq_after.wrapping_sub(seq_before) < (SLOT_COUNT as u64 - 1)
            && slot_hdr.seq == seq_before
        {
            return Some((meta, value));
        }
    }
    None
}

/// Read the latest published NV12 frame directly into a pre-allocated slice `dst` without
/// allocating or zero-filling a `Vec`. Returns `Some(FrameMeta)` if a newer frame fit in `dst`.
///
/// # Safety
/// `base` must point to a valid mapping of at least `shm_total_size()` bytes.
pub unsafe fn read_frame_into_slice_raw(
    base: *const u8,
    last_seq: u64,
    dst: &mut [u8],
) -> Option<FrameMeta> {
    let (meta, fit) = read_frame_with_raw(base, Some(last_seq), |src, _meta| {
        if src.len() <= dst.len() {
            dst[..src.len()].copy_from_slice(src);
            true
        } else {
            false
        }
    })?;
    if fit {
        Some(meta)
    } else {
        None
    }
}

/// Read the latest published NV12 frame into `out` if its sequence number differs from `last_seq`.
/// Returns `Some(FrameMeta)` if a newer consistent frame was copied.
///
/// # Safety
/// `base` must point to a valid mapping of at least `shm_total_size()` bytes.
pub unsafe fn read_frame_raw(
    base: *const u8,
    last_seq: u64,
    out: &mut Vec<u8>,
) -> Option<FrameMeta> {
    let (meta, ()) = read_frame_with_raw(base, Some(last_seq), |src, _meta| {
        out.clear();
        out.extend_from_slice(src);
    })?;
    Some(meta)
}

#[cfg(windows)]
mod win_shm {
    use super::*;
    use std::sync::Arc;

    use anyhow::{Context, Result};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
        WAIT_OBJECT_0,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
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
    use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

    const SHM_DIR_W: PCWSTR = w!(r"C:\ProgramData\NectAda");
    const SHM_FILE_PATH_W: PCWSTR = w!(r"C:\ProgramData\NectAda\video_frame.shm");
    const VCAM_STATE_FILE_PATH_W: PCWSTR = w!(r"C:\ProgramData\NectAda\vcam_state.shm");
    const FRAME_EVENT_GLOBAL_W: PCWSTR = w!(r"Global\NectAdaFrameEvent");
    const FRAME_EVENT_LOCAL_W: PCWSTR = w!(r"Local\NectAdaFrameEvent");

    // Security (H-02): Protected DACL granting access ONLY to SYSTEM, Administrators, Owner, and
    // LOCAL SERVICE (Session 0 FrameServer). Excludes BUILTIN\Users (BU) and ALL APPLICATION PACKAGES (AC).
    const DIR_SDDL_W: PCWSTR =
        w!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;OICI;FRFX;;;LS)");
    const FILE_SDDL_W: PCWSTR =
        w!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)(A;;FR;;;LS)");
    // Separate 64-byte consumer-state SHM grants LOCAL SERVICE read+write (FRFW).
    const STATE_FILE_SDDL_W: PCWSTR =
        w!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)(A;;FRFW;;;LS)");
    // Cross-session auto-reset Win32 Event: SY/BA/LS full access, Interactive User (IU) SYNCHRONIZE | EVENT_MODIFY_STATE.
    const EVENT_SDDL_W: PCWSTR =
        w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;LS)(A;;0x00100002;;;IU)");

    struct OwnedSecurityDescriptor(PSECURITY_DESCRIPTOR);

    impl OwnedSecurityDescriptor {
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

        fn as_attributes(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.0 .0,
                bInheritHandle: false.into(),
            }
        }
    }

    impl Drop for OwnedSecurityDescriptor {
        fn drop(&mut self) {
            if !self.0 .0.is_null() {
                unsafe {
                    let _ = LocalFree(HLOCAL(self.0 .0));
                }
            }
        }
    }

    fn ensure_shm_dir() -> Result<()> {
        if std::path::Path::new(SHM_DIR).is_dir() {
            return Ok(());
        }
        let sd = OwnedSecurityDescriptor::from_sddl(DIR_SDDL_W);
        let sa = sd.as_ref().map(|s| s.as_attributes());
        let sa_ptr = sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
        match unsafe { CreateDirectoryW(SHM_DIR_W, sa_ptr) } {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERROR_ALREADY_EXISTS.to_hresult() => Ok(()),
            Err(_) => std::fs::create_dir_all(SHM_DIR)
                .with_context(|| format!("failed to create SHM directory {SHM_DIR}")),
        }
    }

    /// Ref-counted Win32 auto-reset frame event handle (`Global\NectAdaFrameEvent`, fallback
    /// `Local\NectAdaFrameEvent`) so `RequestSample` can wait without holding stream state locks.
    pub struct FrameEvent {
        handle: HANDLE,
    }

    // SAFETY: Win32 Event HANDLEs are thread-safe kernel objects.
    unsafe impl Send for FrameEvent {}
    unsafe impl Sync for FrameEvent {}

    impl FrameEvent {
        pub fn create_or_open() -> Option<Arc<Self>> {
            let sd = OwnedSecurityDescriptor::from_sddl(EVENT_SDDL_W);
            let sa = sd.as_ref().map(|s| s.as_attributes());
            let sa_ptr = sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);

            let handle = unsafe {
                CreateEventW(sa_ptr, false, false, FRAME_EVENT_GLOBAL_W)
                    .or_else(|_| CreateEventW(sa_ptr, false, false, FRAME_EVENT_LOCAL_W))
                    .or_else(|_| CreateEventW(None, false, false, FRAME_EVENT_LOCAL_W))
            }
            .ok()?;

            if handle.is_invalid() {
                return None;
            }
            Some(Arc::new(Self { handle }))
        }

        /// Wait up to `timeout_ms` for the writer to signal a new frame.
        /// Returns `true` if signaled (`WAIT_OBJECT_0`), `false` on timeout.
        pub fn wait(&self, timeout_ms: u32) -> bool {
            let status = unsafe { WaitForSingleObject(self.handle, timeout_ms) };
            status == WAIT_OBJECT_0
        }

        /// Signal the event (useful for tests and local wakeups).
        pub fn signal(&self) {
            unsafe {
                let _ = SetEvent(self.handle);
            }
        }
    }

    impl Drop for FrameEvent {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }

    /// Read-write mapping to `C:\ProgramData\NectAda\vcam_state.shm` (64 bytes) used by
    /// `nectada-vcam` inside Windows 11 `FrameServer` (`LOCAL SERVICE`) to publish active
    /// consumer counts and `RequestSample` heartbeats.
    pub struct VcamStateShm {
        file_handle: HANDLE,
        map_handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
    }

    // SAFETY: Mapped view lives until Drop; fields are mutated exclusively via atomic operations.
    unsafe impl Send for VcamStateShm {}
    unsafe impl Sync for VcamStateShm {}

    impl VcamStateShm {
        pub fn open() -> Option<Self> {
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            let sd = OwnedSecurityDescriptor::from_sddl(STATE_FILE_SDDL_W);
            let sa = sd.as_ref().map(|s| s.as_attributes());
            let sa_ptr = sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);

            // Prefer opening the existing file prepared by nectada-core (works for LOCAL SERVICE
            // even when SHM_DIR only grants FRFX); fall back to OPEN_ALWAYS if we have dir write.
            let file_handle = unsafe {
                CreateFileW(
                    VCAM_STATE_FILE_PATH_W,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    share,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )
                .or_else(|_| {
                    let _ = ensure_shm_dir();
                    CreateFileW(
                        VCAM_STATE_FILE_PATH_W,
                        GENERIC_READ.0 | GENERIC_WRITE.0,
                        share,
                        sa_ptr,
                        OPEN_ALWAYS,
                        FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                        None,
                    )
                })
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
            let size_ok = unsafe { GetFileSizeEx(file_handle, &mut file_size) }.is_ok();
            if !size_ok || file_size < VCAM_STATE_SIZE as i64 {
                if unsafe {
                    SetFilePointerEx(file_handle, VCAM_STATE_SIZE as i64, None, FILE_BEGIN)
                        .and_then(|_| SetEndOfFile(file_handle))
                }
                .is_err()
                {
                    unsafe {
                        let _ = CloseHandle(file_handle);
                    }
                    return None;
                }
            }

            let Ok(map_handle) = (unsafe {
                CreateFileMappingW(
                    file_handle,
                    None,
                    PAGE_READWRITE,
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

            let view = unsafe {
                MapViewOfFile(map_handle, FILE_MAP_ALL_ACCESS, 0, 0, VCAM_STATE_SIZE)
            };
            if view.Value.is_null() {
                unsafe {
                    let _ = CloseHandle(map_handle);
                    let _ = CloseHandle(file_handle);
                }
                return None;
            }

            unsafe {
                let st = &*(view.Value as *const VcamConsumerState);
                if !validate_vcam_state(st) {
                    init_vcam_state_raw(view.Value as *mut u8);
                }
            }

            Some(Self {
                file_handle,
                map_handle,
                view,
            })
        }

        pub fn increment_consumer(&self) -> u32 {
            unsafe { vcam_state_inc_raw(self.view.Value as *mut u8, now_epoch_ms()) }
        }

        pub fn decrement_consumer(&self) -> u32 {
            unsafe { vcam_state_dec_raw(self.view.Value as *mut u8) }
        }

        pub fn touch_request(&self) {
            unsafe { vcam_state_touch_raw(self.view.Value as *mut u8, now_epoch_ms()) }
        }
    }

    impl Drop for VcamStateShm {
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

    pub struct ShmFrameWriter {
        file_handle: HANDLE,
        map_handle: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
    }

    // SAFETY: The mapped view is valid until Drop; exclusive access is enforced via `&mut self`.
    unsafe impl Send for ShmFrameWriter {}
    unsafe impl Sync for ShmFrameWriter {}

    impl ShmFrameWriter {
        pub fn create_or_open() -> Result<Self> {
            ensure_shm_dir()?;

            let sd = OwnedSecurityDescriptor::from_sddl(FILE_SDDL_W);
            let sa = sd.as_ref().map(|s| s.as_attributes());
            let sa_ptr = sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

            let file_handle = unsafe {
                CreateFileW(
                    SHM_FILE_PATH_W,
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    share,
                    sa_ptr,
                    OPEN_ALWAYS,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )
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
                    return Err(err).with_context(|| {
                        format!("CreateFileMappingW failed for {SHM_FILE_PATH}")
                    });
                }
            };

            let view =
                unsafe { MapViewOfFile(map_handle, FILE_MAP_ALL_ACCESS, 0, 0, SHM_TOTAL_BYTES) };
            if view.Value.is_null() {
                unsafe {
                    let _ = CloseHandle(map_handle);
                    let _ = CloseHandle(file_handle);
                }
                anyhow::bail!("MapViewOfFile failed for ShmFrameWriter ({SHM_FILE_PATH})");
            }

            unsafe {
                let hdr = &*(view.Value as *const ShmHeader);
                if !validate_header(hdr) {
                    init_mapping(view.Value as *mut u8);
                }
            }

            Ok(Self {
                file_handle,
                map_handle,
                view,
            })
        }

        pub fn write_frame(
            &mut self,
            width: u32,
            height: u32,
            stride: u32,
            timestamp_us: u64,
            nv12: &[u8],
        ) -> Result<u64> {
            unsafe {
                write_frame_raw(
                    self.view.Value as *mut u8,
                    width,
                    height,
                    stride,
                    timestamp_us,
                    nv12,
                )
            }
        }
    }

    impl Drop for ShmFrameWriter {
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

    pub struct ShmFrameReader {
        file_handle: Option<HANDLE>,
        map_handle: Option<HANDLE>,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
        last_seq: u64,
        frame_event: Option<Arc<FrameEvent>>,
    }

    // SAFETY: The mapped view is read-only and valid until Drop.
    unsafe impl Send for ShmFrameReader {}
    unsafe impl Sync for ShmFrameReader {}

    impl Default for ShmFrameReader {
        fn default() -> Self {
            Self::new()
        }
    }

    impl ShmFrameReader {
        pub fn new() -> Self {
            Self {
                file_handle: None,
                map_handle: None,
                view: MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: ptr::null_mut(),
                },
                last_seq: 0,
                frame_event: FrameEvent::create_or_open(),
            }
        }

        fn open_file(&mut self) -> bool {
            if !self.view.Value.is_null() {
                return true;
            }
            if self.frame_event.is_none() {
                self.frame_event = FrameEvent::create_or_open();
            }
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            let Ok(file_handle) = (unsafe {
                CreateFileW(
                    SHM_FILE_PATH_W,
                    GENERIC_READ.0,
                    share,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_OPEN_REPARSE_POINT,
                    None,
                )
            }) else {
                return false;
            };

            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file_handle, &mut info) }.is_err()
                || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
            {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return false;
            }

            let mut file_size = 0i64;
            if unsafe { GetFileSizeEx(file_handle, &mut file_size) }.is_err()
                || file_size < SHM_TOTAL_BYTES as i64
            {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return false;
            }

            let size_high = (SHM_TOTAL_BYTES >> 32) as u32;
            let size_low = (SHM_TOTAL_BYTES & 0xFFFF_FFFF) as u32;
            let Ok(map_handle) = (unsafe {
                CreateFileMappingW(file_handle, None, PAGE_READONLY, size_high, size_low, None)
            }) else {
                unsafe {
                    let _ = CloseHandle(file_handle);
                }
                return false;
            };

            let view =
                unsafe { MapViewOfFile(map_handle, FILE_MAP_READ, 0, 0, SHM_TOTAL_BYTES) };
            if view.Value.is_null() {
                unsafe {
                    let _ = CloseHandle(map_handle);
                    let _ = CloseHandle(file_handle);
                }
                return false;
            }

            self.file_handle = Some(file_handle);
            self.map_handle = Some(map_handle);
            self.view = view;
            true
        }

        /// Wait up to `timeout_ms` on the cross-session Win32 frame event (`Global\NectAdaFrameEvent`,
        /// fallback `Local\NectAdaFrameEvent`). Returns `true` if signaled, `false` on timeout.
        pub fn wait_for_frame(&self, timeout_ms: u32) -> bool {
            if let Some(ev) = &self.frame_event {
                ev.wait(timeout_ms)
            } else {
                std::thread::sleep(std::time::Duration::from_millis(timeout_ms.min(4) as u64));
                false
            }
        }

        /// Clone the event handle so callers can wait without holding a mutex on `ShmFrameReader`.
        pub fn frame_event(&self) -> Option<Arc<FrameEvent>> {
            self.frame_event.clone()
        }

        /// Check whether a frame newer than `self.last_seq` is available in SHM.
        pub fn has_new_frame(&mut self) -> bool {
            if !self.open_file() {
                return false;
            }
            let seq = unsafe { peek_seq_raw(self.view.Value as *const u8) };
            seq != 0 && seq != self.last_seq
        }

        /// Zero-copy read of the latest frame if `seq != self.last_seq`.
        pub fn read_frame_with<R, F>(&mut self, f: F) -> Option<(FrameMeta, R)>
        where
            F: FnMut(&[u8], FrameMeta) -> R,
        {
            if !self.open_file() {
                return None;
            }
            let (meta, val) = unsafe {
                read_frame_with_raw(self.view.Value as *const u8, Some(self.last_seq), f)
            }?;
            self.last_seq = meta.seq;
            Some((meta, val))
        }

        /// Zero-copy read of the currently active slot (even if `seq == self.last_seq`),
        /// avoiding any cached duplicate 3.11 MB frame buffer when repeating the last live frame.
        pub fn read_current_with<R, F>(&mut self, f: F) -> Option<(FrameMeta, R)>
        where
            F: FnMut(&[u8], FrameMeta) -> R,
        {
            if !self.open_file() {
                return None;
            }
            let (meta, val) =
                unsafe { read_frame_with_raw(self.view.Value as *const u8, None, f) }?;
            self.last_seq = meta.seq;
            Some((meta, val))
        }

        /// Zero-alloc read of the latest published frame directly into `dst`.
        pub fn read_frame_into_slice(&mut self, last_seq: u64, dst: &mut [u8]) -> Option<FrameMeta> {
            if !self.open_file() {
                return None;
            }
            let meta = unsafe {
                read_frame_into_slice_raw(self.view.Value as *const u8, last_seq, dst)
            }?;
            self.last_seq = meta.seq;
            Some(meta)
        }

        pub fn read_latest(&mut self, out: &mut Vec<u8>) -> Option<FrameMeta> {
            if !self.open_file() {
                return None;
            }
            let meta = unsafe {
                read_frame_raw(self.view.Value as *const u8, self.last_seq, out)
            }?;
            self.last_seq = meta.seq;
            Some(meta)
        }

        pub fn last_seq(&self) -> u64 {
            self.last_seq
        }
    }

    impl Drop for ShmFrameReader {
        fn drop(&mut self) {
            unsafe {
                if !self.view.Value.is_null() {
                    let _ = UnmapViewOfFile(self.view);
                }
                if let Some(h) = self.map_handle.take() {
                    if !h.is_invalid() {
                        let _ = CloseHandle(h);
                    }
                }
                if let Some(h) = self.file_handle.take() {
                    if !h.is_invalid() {
                        let _ = CloseHandle(h);
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
pub use win_shm::{FrameEvent, ShmFrameReader, ShmFrameWriter, VcamStateShm};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shm_header_layout_is_exact_and_aligned() {
        assert_eq!(std::mem::size_of::<SlotHeader>(), 32);
        assert_eq!(std::mem::align_of::<SlotHeader>(), 8);
        assert_eq!(SHM_HEADER_SIZE, 48 + SLOT_COUNT * 32);
        assert_eq!(SHM_HEADER_SIZE, 144);
        assert_eq!(std::mem::align_of::<ShmHeader>(), 8);
        assert_eq!(MAX_NV12_FRAME_SIZE, 1920 * 1080 * 3 / 2);
        assert_eq!(slot_offset(0), 144);
        assert_eq!(slot_offset(1), 144 + MAX_NV12_FRAME_SIZE);
        assert_eq!(slot_offset(2), 144 + 2 * MAX_NV12_FRAME_SIZE);
        assert_eq!(shm_total_size(), 144 + 3 * MAX_NV12_FRAME_SIZE);
    }

    #[test]
    fn vcam_consumer_state_layout_and_atomics() {
        assert_eq!(VCAM_STATE_SIZE, 64);
        assert_eq!(std::mem::align_of::<VcamConsumerState>(), 8);

        let mut backing = [0u64; 8];
        let base = backing.as_mut_ptr() as *mut u8;
        unsafe {
            init_vcam_state_raw(base);
            let st = &*(base as *const VcamConsumerState);
            assert!(validate_vcam_state(st));
            assert_eq!(st.active_consumers, 0);
            assert_eq!(st.last_request_epoch_ms, 0);

            assert_eq!(vcam_state_inc_raw(base, 1_000), 1);
            assert_eq!(st.active_consumers, 1);
            assert_eq!(st.last_request_epoch_ms, 1_000);

            vcam_state_touch_raw(base, 2_500);
            assert_eq!(st.last_request_epoch_ms, 2_500);

            assert_eq!(vcam_state_inc_raw(base, 3_000), 2);
            assert_eq!(vcam_state_dec_raw(base), 1);
            assert_eq!(st.last_request_epoch_ms, 3_000);

            // Last consumer leaving clears last_request_epoch_ms and saturates at 0.
            assert_eq!(vcam_state_dec_raw(base), 0);
            assert_eq!(st.active_consumers, 0);
            assert_eq!(st.last_request_epoch_ms, 0);
            assert_eq!(vcam_state_dec_raw(base), 0);
        }
    }

    #[test]
    fn shm_in_memory_triple_buffer_roundtrip_and_into_slice() {
        let words = shm_total_size().div_ceil(8);
        let mut backing = vec![0u64; words];
        let base = backing.as_mut_ptr() as *mut u8;

        unsafe {
            init_mapping(base);
            let frame1 = vec![0x42u8; 64 * 64 * 3 / 2];
            let seq1 = write_frame_raw(base, 64, 64, 64, 1_000, &frame1).unwrap();
            assert_eq!(seq1, 1);

            // Zero-alloc read_frame_into_slice_raw
            let mut dst = vec![0u8; frame1.len()];
            let meta1 = read_frame_into_slice_raw(base, 0, &mut dst).unwrap();
            assert_eq!(meta1.width, 64);
            assert_eq!(meta1.height, 64);
            assert_eq!(meta1.stride, 64);
            assert_eq!(meta1.timestamp_us, 1_000);
            assert_eq!(meta1.seq, 1);
            assert_eq!(dst, frame1);

            // Re-reading same seq returns None
            assert!(read_frame_into_slice_raw(base, seq1, &mut dst).is_none());

            // Undersized slice returns None safely
            let mut tiny = [0u8; 16];
            assert!(read_frame_into_slice_raw(base, 0, &mut tiny).is_none());

            // Write 3 more frames to exercise wrap-around across all 3 slots
            for i in 2..=4u64 {
                let f = vec![(i * 17) as u8; 128 * 72 * 3 / 2];
                let s = write_frame_raw(base, 128, 72, 128, i * 33_333, &f).unwrap();
                assert_eq!(s, i);
            }

            let mut out = Vec::new();
            let meta4 = read_frame_raw(base, seq1, &mut out).unwrap();
            assert_eq!(meta4.seq, 4);
            assert_eq!(meta4.width, 128);
            assert_eq!(meta4.height, 72);
            assert_eq!(out.len(), 128 * 72 * 3 / 2);
            assert!(out.iter().all(|&b| b == 68));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_file_shm_writer_and_reader_into_slice_and_event() {
        let mut writer = ShmFrameWriter::create_or_open().unwrap();
        assert!(std::path::Path::new(SHM_FILE_PATH).exists());
        assert_eq!(
            std::fs::metadata(SHM_FILE_PATH).unwrap().len(),
            SHM_TOTAL_BYTES as u64
        );
        let mut reader = ShmFrameReader::new();
        // Verify event wait wakes immediately when signaled.
        if let Some(ev) = reader.frame_event() {
            ev.signal();
            assert!(reader.wait_for_frame(16));
        }

        // Always write a valid 1920x1080 NV12 frame so cargo test never leaves a mismatched
        // frame size in the live ProgramData SHM file read by Windows FrameServer.
        let y_len = 1920 * 1080;
        let mut payload = vec![0x18u8; y_len + y_len / 2];
        payload[y_len..].fill(0x80);
        let seq = writer.write_frame(1920, 1080, 1920, 55_555, &payload).unwrap();

        let mut dst = vec![0u8; payload.len()];
        let meta = reader.read_frame_into_slice(0, &mut dst).unwrap();
        assert_eq!(meta.seq, seq);
        assert_eq!(meta.width, 1920);
        assert_eq!(meta.height, 1080);
        assert_eq!(dst.len(), payload.len());
        assert_eq!(dst[0], 0x18);
        assert_eq!(dst[y_len], 0x80);
    }
}
