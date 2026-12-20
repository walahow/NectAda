//! Cross-session file-backed shared-memory triple-buffer video sink
//! (`C:\ProgramData\NectAda\video_frame.shm`) matching the exact binary contract read by
//! `crates/nectada-vcam` (`NectAda Camera`), plus an HKLM registry check for whether the
//! virtual camera COM CLSID is visible to Windows 11 `FrameServer`.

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
struct WinShmWriter {
    file_handle: windows::Win32::Foundation::HANDLE,
    map_handle: windows::Win32::Foundation::HANDLE,
    view: windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
}

#[cfg(windows)]
// SAFETY: Owned exclusively via `&mut self` until Drop unmaps and closes handles.
unsafe impl Send for WinShmWriter {}
#[cfg(windows)]
unsafe impl Sync for WinShmWriter {}

#[cfg(windows)]
impl WinShmWriter {
    fn open() -> Result<Self> {
        use anyhow::Context;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{
            CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HLOCAL,
        };
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
        use windows::Win32::Storage::FileSystem::{
            CreateDirectoryW, CreateFileW, GetFileSizeEx, SetEndOfFile, SetFilePointerEx,
            FILE_ATTRIBUTE_NORMAL, FILE_BEGIN, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_ALWAYS,
        };
        use windows::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE,
        };

        const SHM_DIR_W: PCWSTR = w!(r"C:\ProgramData\NectAda");
        const SHM_FILE_PATH_W: PCWSTR = w!(r"C:\ProgramData\NectAda\video_frame.shm");
        // Grant SYSTEM, Administrators, and Owner full access; grant LOCAL SERVICE (Session 0 FrameServer),
        // Users, and All Application Packages read/traverse access.
        const DIR_SDDL_W: PCWSTR = w!(
            "D:(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;OICI;FRFX;;;LS)(A;OICI;FRFX;;;BU)(A;OICI;FRFX;;;AC)"
        );
        const FILE_SDDL_W: PCWSTR =
            w!("D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)(A;;FR;;;LS)(A;;FR;;;BU)(A;;FR;;;AC)");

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

        if !std::path::Path::new(SHM_DIR).is_dir() {
            let dir_sd = OwnedSd::from_sddl(DIR_SDDL_W);
            let dir_sa = dir_sd.as_ref().map(|s| s.as_attrs());
            let dir_sa_ptr = dir_sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
            match unsafe { CreateDirectoryW(SHM_DIR_W, dir_sa_ptr) } {
                Ok(()) => {}
                Err(err) if err.code() == ERROR_ALREADY_EXISTS.to_hresult() => {}
                Err(_) => {
                    std::fs::create_dir_all(SHM_DIR)
                        .with_context(|| format!("failed to create SHM directory {SHM_DIR}"))?;
                }
            }
        }

        let file_sd = OwnedSd::from_sddl(FILE_SDDL_W);
        let file_sa = file_sd.as_ref().map(|s| s.as_attrs());
        let file_sa_ptr = file_sa.as_ref().map(|a| a as *const SECURITY_ATTRIBUTES);
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

        let file_handle = unsafe {
            CreateFileW(
                SHM_FILE_PATH_W,
                GENERIC_READ.0 | GENERIC_WRITE.0,
                share,
                file_sa_ptr,
                OPEN_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .with_context(|| format!("CreateFileW failed for {SHM_FILE_PATH}"))?;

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
        Ok(Self {
            file_handle,
            map_handle,
            view,
        })
    }

    fn write_frame(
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

#[cfg(windows)]
impl Drop for WinShmWriter {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Memory::UnmapViewOfFile;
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

/// Writes decoded NV12 frames into the triple-buffered cross-session file mapping
/// (`C:\ProgramData\NectAda\video_frame.shm`) read by the `NectAda Camera` Win11
/// virtual camera COM source inside `FrameServer`.
pub struct SharedMemoryVideoSink {
    #[cfg(windows)]
    writer: WinShmWriter,
    #[cfg(not(windows))]
    seq: u64,
}

impl SharedMemoryVideoSink {
    pub fn open() -> Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self {
                writer: WinShmWriter::open()?,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self { seq: 0 })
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
            self.seq = self.seq.wrapping_add(1);
            Ok(self.seq)
        }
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
        }
    }
}
