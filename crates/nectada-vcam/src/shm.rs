//! Shared-memory triple-buffer contract for NV12 video frames between
//! `nectada-core` (writer) and `nectada-vcam` (reader).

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
    let hdr_ptr = base as *const ShmHeader;
    let header_snapshot = ptr::read_volatile(hdr_ptr);
    if !validate_header(&header_snapshot) {
        return None;
    }

    let seq_atom = &*(ptr::addr_of!((*hdr_ptr).seq) as *const AtomicU64);
    let active_atom = &*(ptr::addr_of!((*hdr_ptr).active_slot) as *const AtomicU32);

    for _attempt in 0..3 {
        let seq_before = seq_atom.load(Ordering::Acquire);
        if seq_before == 0 || seq_before == last_seq {
            return None;
        }
        let slot_idx = (active_atom.load(Ordering::Acquire) as usize) % SLOT_COUNT;
        let slot_hdr = ptr::read_volatile(ptr::addr_of!((*hdr_ptr).slots[slot_idx]));
        let payload_len = slot_hdr.payload_len as usize;
        if payload_len == 0 || payload_len > MAX_NV12_FRAME_SIZE {
            return None;
        }

        out.resize(payload_len, 0);
        let src = base.add(slot_offset(slot_idx));
        ptr::copy_nonoverlapping(src, out.as_mut_ptr(), payload_len);

        // Confirm writer didn't lap this slot during the copy (3-slot ring allows 2 writes safely).
        let seq_after = seq_atom.load(Ordering::Acquire);
        if seq_after.wrapping_sub(seq_before) < (SLOT_COUNT as u64 - 1)
            && slot_hdr.seq == seq_before
        {
            return Some(FrameMeta {
                width: slot_hdr.width,
                height: slot_hdr.height,
                stride: slot_hdr.stride,
                timestamp_us: slot_hdr.timestamp_us,
                seq: slot_hdr.seq,
            });
        }
    }
    None
}

#[cfg(windows)]
mod win_shm {
    use super::*;
    use anyhow::{Context, Result};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        CreateDirectoryW, CreateFileW, GetFileSizeEx, SetEndOfFile, SetFilePointerEx,
        FILE_ATTRIBUTE_NORMAL, FILE_BEGIN, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_ALWAYS, OPEN_EXISTING,
    };
    use windows::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS, FILE_MAP_READ,
        MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY, PAGE_READWRITE,
    };

    const SHM_DIR_W: PCWSTR = w!(r"C:\ProgramData\NectAda");
    const SHM_FILE_PATH_W: PCWSTR = w!(r"C:\ProgramData\NectAda\video_frame.shm");
    // Grant SYSTEM, Administrators, and Owner full access; grant LOCAL SERVICE (Session 0 FrameServer),
    // Users, and All Application Packages read/traverse access.
    const DIR_SDDL_W: PCWSTR =
        w!("D:(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)(A;OICI;FRFX;;;LS)(A;OICI;FRFX;;;BU)(A;OICI;FRFX;;;AC)");
    const FILE_SDDL_W: PCWSTR =
        w!("D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;OW)(A;;FR;;;LS)(A;;FR;;;BU)(A;;FR;;;AC)");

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
            }
        }

        fn open_file(&mut self) -> bool {
            if !self.view.Value.is_null() {
                return true;
            }
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
            let Ok(file_handle) = (unsafe {
                CreateFileW(
                    SHM_FILE_PATH_W,
                    GENERIC_READ.0,
                    share,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            }) else {
                return false;
            };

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
pub use win_shm::{ShmFrameReader, ShmFrameWriter};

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
    fn shm_in_memory_triple_buffer_roundtrip() {
        let words = shm_total_size().div_ceil(8);
        let mut backing = vec![0u64; words];
        let base = backing.as_mut_ptr() as *mut u8;

        unsafe {
            init_mapping(base);
            let frame1 = vec![0x42u8; 64 * 64 * 3 / 2];
            let seq1 = write_frame_raw(base, 64, 64, 64, 1_000, &frame1).unwrap();
            assert_eq!(seq1, 1);

            let mut out = Vec::new();
            let meta1 = read_frame_raw(base, 0, &mut out).unwrap();
            assert_eq!(meta1.width, 64);
            assert_eq!(meta1.height, 64);
            assert_eq!(meta1.stride, 64);
            assert_eq!(meta1.timestamp_us, 1_000);
            assert_eq!(meta1.seq, 1);
            assert_eq!(out, frame1);

            // Re-reading same seq returns None
            assert!(read_frame_raw(base, seq1, &mut out).is_none());

            // Write 3 more frames to exercise wrap-around across all 3 slots
            for i in 2..=4u64 {
                let f = vec![(i * 17) as u8; 128 * 72 * 3 / 2];
                let s = write_frame_raw(base, 128, 72, 128, i * 33_333, &f).unwrap();
                assert_eq!(s, i);
            }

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
    fn windows_file_shm_writer_and_reader() {
        let mut writer = ShmFrameWriter::create_or_open().unwrap();
        assert!(std::path::Path::new(SHM_FILE_PATH).exists());
        assert_eq!(
            std::fs::metadata(SHM_FILE_PATH).unwrap().len(),
            SHM_TOTAL_BYTES as u64
        );
        let mut reader = ShmFrameReader::new();
        // Always write a valid 1920x1080 NV12 frame so cargo test never leaves a mismatched
        // frame size in the live ProgramData SHM file read by Windows FrameServer.
        let y_len = 1920 * 1080;
        let mut payload = vec![0x18u8; y_len + y_len / 2];
        payload[y_len..].fill(0x80);
        let seq = writer.write_frame(1920, 1080, 1920, 55_555, &payload).unwrap();
        let mut out = Vec::new();
        let meta = reader.read_latest(&mut out).unwrap();
        assert_eq!(meta.seq, seq);
        assert_eq!(meta.width, 1920);
        assert_eq!(meta.height, 1080);
        assert_eq!(out.len(), payload.len());
    }
}
