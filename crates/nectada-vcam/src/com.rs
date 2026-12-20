//! Windows 11 `MFCreateVirtualCamera` COM media source DLL and registration helpers.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use parking_lot::Mutex;
use windows::core::{
    implement, AsImpl, Error, IUnknown, Interface, GUID, HRESULT, PCWSTR, PROPVARIANT, PWSTR,
};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, ERROR_ACCESS_DENIED,
    ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, E_ACCESSDENIED, E_FAIL, E_INVALIDARG, E_POINTER, HMODULE,
    S_FALSE, S_OK, WIN32_ERROR,
};
use windows::Win32::Media::KernelStreaming::{IKsControl, IKsControl_Impl, KSIDENTIFIER, PINNAME_VIDEO_CAPTURE};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFActivate, IMFActivate_Impl, IMFAsyncCallback, IMFAsyncResult, IMFAttributes,
    IMFAttributes_Impl, IMFGetService, IMFGetService_Impl, IMFMediaBuffer, IMFMediaEvent,
    IMFMediaEventGenerator, IMFMediaEventGenerator_Impl, IMFMediaEventQueue, IMFMediaSource,
    IMFMediaSourceEx, IMFMediaSourceEx_Impl, IMFMediaSource_Impl, IMFMediaStream, IMFMediaStream2,
    IMFMediaStream2_Impl, IMFMediaStream_Impl, IMFMediaType, IMFPresentationDescriptor, IMFSample,
    IMFStreamDescriptor, IMFVirtualCamera, MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS, MEMediaSample,
    MENewStream, MESourcePaused, MESourceStarted, MESourceStopped, MEStreamPaused, MEStreamStarted,
    MEStreamStopped, MEUpdatedStream, MFCreate2DMediaBuffer, MFCreateAttributes, MFCreateEventQueue,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreatePresentationDescriptor, MFCreateSample,
    MFCreateStreamDescriptor, MFCreateVirtualCamera, MFGetSystemTime, MFMEDIASOURCE_IS_LIVE,
    MFMediaType_Video, MFSampleExtension_CleanPoint, MFSampleExtension_Token, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, MFVirtualCameraAccess_CurrentUser,
    MFVirtualCameraLifetime_Session, MFVirtualCameraType_SoftwareCameraSource,
    MF_ATTRIBUTES_MATCH_TYPE, MF_ATTRIBUTE_TYPE, MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
    MF_DEVICESTREAM_FRAMESERVER_SHARED, MF_DEVICESTREAM_STREAM_CATEGORY, MF_DEVICESTREAM_STREAM_ID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_E_INVALIDSTREAMNUMBER, MF_E_SHUTDOWN, MF_E_UNSUPPORTED_SERVICE,
    MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SAMPLE_SIZE,
    MF_MT_SUBTYPE, MF_STREAM_STATE, MF_STREAM_STATE_PAUSED, MF_STREAM_STATE_RUNNING,
    MF_STREAM_STATE_STOPPED, MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

use crate::shm::{ShmFrameReader, VcamStateShm};
use crate::{VCAM_CLSID, VCAM_CLSID_STR, VCAM_FRIENDLY_NAME};

const DEFAULT_WIDTH: u32 = 1920;
const DEFAULT_HEIGHT: u32 = 1080;
const DEFAULT_NV12_BYTES: usize = (DEFAULT_WIDTH as usize) * (DEFAULT_HEIGHT as usize) * 3 / 2;
const DEFAULT_FPS: u32 = 30;
const FRAME_DURATION_100NS: i64 = 10_000_000 / DEFAULT_FPS as i64;
const FRAME_INTERVAL: Duration = Duration::from_nanos(33_333_333);
const FRAME_EVENT_WAIT_MS: u32 = 16;
const MFFRAMESOURCETYPES_COLOR: u32 = 1;
/// `HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND)` (`0x80070490`).
const HR_ERROR_SET_NOT_FOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

static DLL_MODULE: AtomicIsize = AtomicIsize::new(0);
static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);
static SERVER_LOCKS: AtomicU32 = AtomicU32::new(0);

fn pack_u32_pair(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_key_path() -> String {
    format!("SOFTWARE\\Classes\\CLSID\\{VCAM_CLSID_STR}")
}

fn reg_inproc_path() -> String {
    format!("SOFTWARE\\Classes\\CLSID\\{VCAM_CLSID_STR}\\InprocServer32")
}

/// Check whether the NectAda COM virtual camera CLSID is registered in `HKLM`
/// (required for Windows 11 `FrameServer` running in Session 0 under `LOCAL SERVICE`).
pub fn is_vcam_registered() -> bool {
    let subkey = to_wide_null(&reg_inproc_path());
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

fn write_reg_sz(hkey: HKEY, name: Option<&str>, value: &str) -> std::result::Result<(), WIN32_ERROR> {
    let name_w = name.map(to_wide_null);
    let name_ptr = name_w
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let val_w = to_wide_null(value);
    let byte_len = val_w.len() * std::mem::size_of::<u16>();
    let status = unsafe {
        RegSetValueExW(
            hkey,
            name_ptr,
            0,
            REG_SZ,
            Some(std::slice::from_raw_parts(
                val_w.as_ptr() as *const u8,
                byte_len,
            )),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    Ok(())
}

fn register_clsid_at(root: HKEY, dll_path: &str) -> std::result::Result<(), WIN32_ERROR> {
    let clsid_key = to_wide_null(&reg_key_path());
    let mut hclsid = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(clsid_key.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hclsid,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let res = write_reg_sz(hclsid, None, VCAM_FRIENDLY_NAME);
    unsafe {
        let _ = RegCloseKey(hclsid);
    }
    res?;

    let inproc_key = to_wide_null(&reg_inproc_path());
    let mut hinproc = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(inproc_key.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hinproc,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    let r1 = write_reg_sz(hinproc, None, dll_path);
    let r2 = write_reg_sz(hinproc, Some("ThreadingModel"), "Both");
    unsafe {
        let _ = RegCloseKey(hinproc);
    }
    r1?;
    r2?;
    Ok(())
}

fn unregister_clsid_at(root: HKEY) -> std::result::Result<(), WIN32_ERROR> {
    let clsid_key = to_wide_null(&reg_key_path());
    let status = unsafe { RegDeleteTreeW(root, PCWSTR(clsid_key.as_ptr())) };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    Ok(())
}

fn resolve_vcam_dll_path() -> Result<PathBuf> {
    let mod_ptr = DLL_MODULE.load(Ordering::Acquire);
    if mod_ptr != 0 {
        let mut buf = vec![0u16; 1024];
        let len = unsafe { GetModuleFileNameW(HMODULE(mod_ptr as *mut c_void), &mut buf) } as usize;
        if len > 0 {
            let s = String::from_utf16_lossy(&buf[..len]);
            let path = PathBuf::from(s);
            if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("dll"))
                == Some(true)
            {
                return Ok(path);
            }
        }
    }
    let exe = std::env::current_exe().context("cannot determine current_exe path")?;
    let dir = exe.parent().unwrap_or_else(|| std::path::Path::new("."));
    Ok(dir.join("nectada_vcam.dll"))
}

/// Register `nectada_vcam.dll` in `HKLM\SOFTWARE\Classes\CLSID\...` so Windows 11
/// `FrameServer` (Session 0, `LOCAL SERVICE`) can load it. Requires administrator elevation.
pub fn register_virtual_camera_hklm() -> Result<()> {
    let dll_path = resolve_vcam_dll_path()?;
    let dll_str = dll_path.to_string_lossy();
    register_clsid_at(HKEY_LOCAL_MACHINE, &dll_str).map_err(|err| {
        if err == ERROR_ACCESS_DENIED {
            anyhow::anyhow!(
                "access denied writing HKLM registration for {dll_str}; run elevated (Administrator)"
            )
        } else {
            anyhow::anyhow!(
                "failed to register NectAda virtual camera in HKLM at {dll_str} (win32 error {})",
                err.0
            )
        }
    })
}

/// Register `nectada_vcam.dll` in `HKLM` (required for FrameServer visibility).
pub fn register_virtual_camera() -> Result<()> {
    register_virtual_camera_hklm()
}

/// Remove the `HKLM` (and any legacy `HKCU`) registration for the NectAda virtual camera CLSID.
pub fn unregister_virtual_camera() -> Result<()> {
    let hklm = unregister_clsid_at(HKEY_LOCAL_MACHINE);
    let _ = unregister_clsid_at(HKEY_CURRENT_USER);
    match hklm {
        Ok(()) | Err(ERROR_FILE_NOT_FOUND) => Ok(()),
        Err(ERROR_ACCESS_DENIED) => {
            anyhow::bail!("access denied removing HKLM registration; run elevated (Administrator)")
        }
        Err(err) => anyhow::bail!("RegDeleteTreeW HKLM failed with win32 error {}", err.0),
    }
}

/// Live session handle returned by `MFCreateVirtualCamera` on Windows 11.
pub struct VirtualCameraHandle {
    inner: Option<IMFVirtualCamera>,
}

// SAFETY: IMFVirtualCamera is an agile WinRT/COM interface managed by MF FrameServer.
unsafe impl Send for VirtualCameraHandle {}
unsafe impl Sync for VirtualCameraHandle {}

impl VirtualCameraHandle {
    /// Create and start a per-user session virtual camera backed by `VCAM_CLSID`.
    pub fn start() -> Result<Self> {
        let friendly = to_wide_null(VCAM_FRIENDLY_NAME);
        let clsid_str = to_wide_null(VCAM_CLSID_STR);
        let vcam = unsafe {
            MFCreateVirtualCamera(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                PCWSTR(friendly.as_ptr()),
                PCWSTR(clsid_str.as_ptr()),
                None,
            )
        }
        .context("MFCreateVirtualCamera failed (requires Windows 11 and HKLM-registered CLSID)")?;

        unsafe {
            vcam.Start(None).context("IMFVirtualCamera::Start failed")?;
        }
        Ok(Self { inner: Some(vcam) })
    }

    pub fn stop(&mut self) {
        if let Some(vcam) = self.inner.take() {
            unsafe {
                let _ = vcam.Stop();
                let _ = vcam.Remove();
            }
        }
    }
}

impl Drop for VirtualCameraHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn create_nv12_media_type(width: u32, height: u32, fps: u32) -> windows::core::Result<IMFMediaType> {
    unsafe {
        let mt = MFCreateMediaType()?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))?;
        mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))?;
        mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
        mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        mt.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        mt.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
        let sample_size = width * height * 3 / 2;
        mt.SetUINT32(&MF_MT_SAMPLE_SIZE, sample_size)?;
        Ok(mt)
    }
}

fn apply_mandatory_stream_attributes(attrs: &IMFAttributes) -> windows::core::Result<()> {
    unsafe {
        attrs.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        attrs.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
        attrs.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
        attrs.SetUINT32(
            &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
            MFFRAMESOURCETYPES_COLOR,
        )?;
    }
    Ok(())
}

fn create_source_attributes() -> windows::core::Result<IMFAttributes> {
    let mut attrs: Option<IMFAttributes> = None;
    unsafe {
        MFCreateAttributes(&mut attrs, 4)?;
        let attrs = attrs.ok_or_else(|| Error::from(E_FAIL))?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        attrs.SetUINT32(&MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES, 1)?;
        Ok(attrs)
    }
}

fn create_stream_attributes() -> windows::core::Result<IMFAttributes> {
    let mut attrs: Option<IMFAttributes> = None;
    unsafe {
        MFCreateAttributes(&mut attrs, 4)?;
        let attrs = attrs.ok_or_else(|| Error::from(E_FAIL))?;
        apply_mandatory_stream_attributes(&attrs)?;
        Ok(attrs)
    }
}

fn fill_placeholder_nv12(buf: &mut Vec<u8>, width: u32, height: u32) {
    let y_len = (width * height) as usize;
    let total = y_len * 3 / 2;
    buf.resize(total, 0);
    // Subtle dark slate matching HYDE #18181b aesthetic in limited-range YUV.
    buf[..y_len].fill(34);
    buf[y_len..total].fill(128);
}

/// Normalize any incoming NV12 frame (exact 1080p, macroblock-padded 1920x1088, or other size)
/// into tight `dst_w × dst_h` NV12 (`dst_w * dst_h * 3 / 2` bytes) so Windows FrameServer never
/// receives a mismatched sample length (`MF_E_INVALID_STREAM_DATA`).
fn normalize_nv12_to_target(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    src_stride: u32,
    dst_w: u32,
    dst_h: u32,
    dst: &mut Vec<u8>,
) {
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let y_dst_len = dw * dh;
    let total_dst = y_dst_len * 3 / 2;

    let sw = src_w as usize;
    let sh = src_h as usize;
    let st = (src_stride as usize).max(sw);
    // Security (M-02): strictly validate even >=2 NV12 dimensions and checked buffer arithmetic
    // so corrupted/untrusted SHM headers can never panic inside Windows FrameServer (LOCAL SERVICE).
    let y_src_bytes = match st.checked_mul(sh) {
        Some(v) => v,
        None => {
            fill_placeholder_nv12(dst, dst_w, dst_h);
            return;
        }
    };
    if sw < 2 || sh < 2 || (sw & 1) != 0 || (sh & 1) != 0 || src.len() < y_src_bytes {
        fill_placeholder_nv12(dst, dst_w, dst_h);
        return;
    }

    // Fast path: exact tight 1920x1080 NV12.
    if sw == dw && sh == dh && st == dw && src.len() >= total_dst {
        dst.clear();
        dst.extend_from_slice(&src[..total_dst]);
        return;
    }

    dst.resize(total_dst, 0);
    dst[..y_dst_len].fill(16); // limited-range black
    dst[y_dst_len..total_dst].fill(128);

    let uv_src_off = y_src_bytes;
    let has_uv = st
        .checked_mul(sh / 2)
        .and_then(|uv_bytes| uv_src_off.checked_add(uv_bytes))
        .map_or(false, |needed| src.len() >= needed);

    if sw >= dw && sh >= dh {
        // Crop top-left (handles e.g. 1920x1088 H.264 macroblock padding or padded stride).
        for y in 0..dh {
            let s = y * st;
            if s + dw <= src.len() {
                dst[y * dw..(y + 1) * dw].copy_from_slice(&src[s..s + dw]);
            }
        }
        if has_uv {
            for y in 0..(dh / 2) {
                let s = uv_src_off + y * st;
                if s + dw <= src.len() {
                    dst[y_dst_len + y * dw..y_dst_len + (y + 1) * dw]
                        .copy_from_slice(&src[s..s + dw]);
                }
            }
        }
    } else {
        // Nearest-neighbor scale into exact target dimensions.
        for y in 0..dh {
            let sy = ((y * sh) / dh).min(sh - 1);
            let dst_row = y * dw;
            let src_row = sy * st;
            for x in 0..dw {
                let sx = ((x * sw) / dw).min(sw - 1);
                if let Some(&px) = src.get(src_row + sx) {
                    dst[dst_row + x] = px;
                }
            }
        }
        if has_uv {
            let dh2 = dh / 2;
            let sh2 = (sh / 2).max(1);
            let dw2 = dw / 2;
            let sw2 = (sw / 2).max(1);
            for y in 0..dh2 {
                let sy = ((y * sh2) / dh2).min(sh2 - 1);
                let dst_row = y_dst_len + y * dw;
                let src_row = uv_src_off + sy * st;
                for x in 0..dw2 {
                    let sx = (((x * sw2) / dw2).min(sw2 - 1)) * 2;
                    if src_row + sx + 1 < src.len() {
                        dst[dst_row + x * 2] = src[src_row + sx];
                        dst[dst_row + x * 2 + 1] = src[src_row + sx + 1];
                    }
                }
            }
        }
    }
}

fn ks_unsupported(bytesreturned: *mut u32) -> windows::core::Result<()> {
    if !bytesreturned.is_null() {
        unsafe {
            *bytesreturned = 0;
        }
    }
    Err(Error::from(HR_ERROR_SET_NOT_FOUND))
}

/// Copy tight `1920x1080` NV12 directly from `nv12` (either SHM mapped view or reusable fallback
/// buffer) into a Media Foundation `IMF2DBuffer` (via `Lock2D` / `ContiguousCopyFrom`) or 1D
/// `IMFMediaBuffer`, with zero intermediate heap allocations.
unsafe fn copy_tight_nv12_to_mf_buffer(
    buffer: &IMFMediaBuffer,
    nv12: &[u8],
) -> windows::core::Result<()> {
    debug_assert!(nv12.len() >= DEFAULT_NV12_BYTES);
    if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
        let mut scan0: *mut u8 = std::ptr::null_mut();
        let mut pitch: i32 = 0;
        if buf2d.Lock2D(&mut scan0, &mut pitch).is_ok() && !scan0.is_null() {
            let w = DEFAULT_WIDTH as usize;
            let h = DEFAULT_HEIGHT as usize;
            let total_rows = h + h / 2;
            if pitch == w as i32 {
                std::ptr::copy_nonoverlapping(nv12.as_ptr(), scan0, DEFAULT_NV12_BYTES);
                buf2d.Unlock2D()?;
                return Ok(());
            } else if pitch > 0 && (pitch as usize) >= w {
                let p = pitch as usize;
                for row in 0..total_rows {
                    std::ptr::copy_nonoverlapping(
                        nv12.as_ptr().add(row * w),
                        scan0.add(row * p),
                        w,
                    );
                }
                buf2d.Unlock2D()?;
                return Ok(());
            } else {
                let _ = buf2d.Unlock2D();
            }
        }
        return buf2d.ContiguousCopyFrom(&nv12[..DEFAULT_NV12_BYTES]);
    }
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut max_len = 0u32;
    buffer.Lock(&mut ptr, Some(&mut max_len), None)?;
    let copy_len = DEFAULT_NV12_BYTES.min(max_len as usize);
    std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, copy_len);
    buffer.Unlock()?;
    Ok(())
}

/// Lazy-retrying wrapper around `VcamStateShm` shared between `NectAdaMediaSource` and
/// `NectAdaMediaStream` so FrameServer publishes active consumer counts & `RequestSample` heartbeats.
struct SharedVcamState {
    inner: Mutex<(Option<VcamStateShm>, Option<Instant>)>,
}

impl SharedVcamState {
    fn new() -> Arc<Self> {
        let shm = VcamStateShm::open();
        let retry = if shm.is_none() {
            Some(Instant::now())
        } else {
            None
        };
        Arc::new(Self {
            inner: Mutex::new((shm, retry)),
        })
    }

    fn with_shm<F>(&self, f: F)
    where
        F: FnOnce(&VcamStateShm),
    {
        let mut guard = self.inner.lock();
        if guard.0.is_none() {
            let should_retry = guard
                .1
                .map_or(true, |t| t.elapsed() >= Duration::from_secs(1));
            if should_retry {
                guard.1 = Some(Instant::now());
                guard.0 = VcamStateShm::open();
            }
        }
        if let Some(shm) = &guard.0 {
            f(shm);
        }
    }

    fn increment(&self) {
        self.with_shm(|s| {
            let _ = s.increment_consumer();
        });
    }

    fn decrement(&self) {
        self.with_shm(|s| {
            let _ = s.decrement_consumer();
        });
    }

    fn touch(&self) {
        self.with_shm(|s| {
            s.touch_request();
        });
    }
}

struct StreamState {
    selected: bool,
    stream_state: MF_STREAM_STATE,
    reader: ShmFrameReader,
    /// Reusable fallback buffer ONLY for standby placeholder or mismatched-dimension frames
    /// (never allocated or cloned on the 1920x1080 tight NV12 hot path).
    fallback_buf: Vec<u8>,
    last_emit_at: Option<Instant>,
    sd: IMFStreamDescriptor,
}

#[implement(IMFMediaStream2, IMFMediaStream, IMFMediaEventGenerator, IKsControl)]
struct NectAdaMediaStream {
    shutdown: AtomicBool,
    source: Arc<Mutex<Option<IMFMediaSource>>>,
    vcam_state: Arc<SharedVcamState>,
    events: IMFMediaEventQueue,
    state: Mutex<StreamState>,
}

impl NectAdaMediaStream {
    fn new(
        sd: IMFStreamDescriptor,
        vcam_state: Arc<SharedVcamState>,
    ) -> windows::core::Result<Self> {
        let events = unsafe { MFCreateEventQueue()? };
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        Ok(Self {
            shutdown: AtomicBool::new(false),
            source: Arc::new(Mutex::new(None)),
            vcam_state,
            events,
            state: Mutex::new(StreamState {
                selected: false,
                stream_state: MF_STREAM_STATE_STOPPED,
                reader: ShmFrameReader::new(),
                fallback_buf: Vec::new(),
                last_emit_at: None,
                sd,
            }),
        })
    }

    fn set_source(&self, src: IMFMediaSource) {
        *self.source.lock() = Some(src);
    }

    fn notify_started(
        &self,
        selected: bool,
        time: *const PROPVARIANT,
    ) -> windows::core::Result<()> {
        {
            let mut st = self.state.lock();
            st.selected = selected;
            st.stream_state = MF_STREAM_STATE_RUNNING;
        }
        unsafe {
            self.events.QueueEventParamVar(
                MEStreamStarted.0 as u32,
                &GUID::zeroed(),
                S_OK,
                time,
            )
        }
    }

    fn notify_stopped(&self) -> windows::core::Result<()> {
        {
            let mut st = self.state.lock();
            st.stream_state = MF_STREAM_STATE_STOPPED;
        }
        unsafe {
            self.events.QueueEventParamVar(
                MEStreamStopped.0 as u32,
                &GUID::zeroed(),
                S_OK,
                std::ptr::null(),
            )
        }
    }

    fn notify_paused(&self) -> windows::core::Result<()> {
        {
            let mut st = self.state.lock();
            st.stream_state = MF_STREAM_STATE_PAUSED;
        }
        unsafe {
            self.events.QueueEventParamVar(
                MEStreamPaused.0 as u32,
                &GUID::zeroed(),
                S_OK,
                std::ptr::null(),
            )
        }
    }

    fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        *self.source.lock() = None;
        unsafe {
            let _ = self.events.Shutdown();
        }
    }
}

impl Drop for NectAdaMediaStream {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IMFMediaEventGenerator_Impl for NectAdaMediaStream_Impl {
    fn GetEvent(
        &self,
        dwflags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
    ) -> windows::core::Result<IMFMediaEvent> {
        unsafe { self.events.GetEvent(dwflags.0 as u32) }
    }

    fn BeginGetEvent(
        &self,
        pcallback: Option<&IMFAsyncCallback>,
        punkstate: Option<&IUnknown>,
    ) -> windows::core::Result<()> {
        unsafe { self.events.BeginGetEvent(pcallback, punkstate) }
    }

    fn EndGetEvent(&self, presult: Option<&IMFAsyncResult>) -> windows::core::Result<IMFMediaEvent> {
        unsafe { self.events.EndGetEvent(presult) }
    }

    fn QueueEvent(
        &self,
        met: u32,
        guidextendedtype: *const GUID,
        hrstatus: HRESULT,
        pvvalue: *const PROPVARIANT,
    ) -> windows::core::Result<()> {
        unsafe {
            self.events
                .QueueEventParamVar(met, guidextendedtype, hrstatus, pvvalue)
        }
    }
}

impl IMFMediaStream_Impl for NectAdaMediaStream_Impl {
    fn GetMediaSource(&self) -> windows::core::Result<IMFMediaSource> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        self.source
            .lock()
            .clone()
            .ok_or_else(|| Error::from(MF_E_SHUTDOWN))
    }

    fn GetStreamDescriptor(&self) -> windows::core::Result<IMFStreamDescriptor> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        Ok(self.state.lock().sd.clone())
    }

    fn RequestSample(&self, ptoken: Option<&IUnknown>) -> windows::core::Result<()> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err(Error::from(MF_E_SHUTDOWN));
        }

        // Update consumer heartbeat so nectada-core knows a live Windows app is consuming frames.
        self.vcam_state.touch();

        // Pace idle requests to ~30 fps without holding the mutex, waking in <0.1 ms on
        // Global\NectAdaFrameEvent (0% CPU, 16 ms timeout fallback) when a live frame arrives.
        let (has_new, deadline, frame_event) = {
            let mut st = self.state.lock();
            (
                st.reader.has_new_frame(),
                st.last_emit_at.map(|t| t + FRAME_INTERVAL),
                st.reader.frame_event(),
            )
        };

        if !has_new {
            if let Some(due) = deadline {
                loop {
                    if self.shutdown.load(Ordering::Acquire) {
                        return Err(Error::from(MF_E_SHUTDOWN));
                    }
                    let now = Instant::now();
                    if now >= due {
                        break;
                    }
                    let wait_ms = (due - now).as_millis().clamp(1, FRAME_EVENT_WAIT_MS as u128) as u32;
                    if let Some(ev) = &frame_event {
                        ev.wait(wait_ms);
                    } else {
                        std::thread::sleep(Duration::from_millis(wait_ms as u64));
                    }
                    if self.shutdown.load(Ordering::Acquire) {
                        return Err(Error::from(MF_E_SHUTDOWN));
                    }
                    if self.state.lock().reader.has_new_frame() {
                        break;
                    }
                }
            }
        }

        if self.shutdown.load(Ordering::Acquire) {
            return Err(Error::from(MF_E_SHUTDOWN));
        }

        let len = DEFAULT_NV12_BYTES as u32;
        let sample: IMFSample = unsafe { MFCreateSample()? };
        let buffer = unsafe {
            MFCreate2DMediaBuffer(
                DEFAULT_WIDTH,
                DEFAULT_HEIGHT,
                MFVideoFormat_NV12.data1,
                false,
            )
            .or_else(|_| MFCreateMemoryBuffer(len))?
        };

        // Zero-alloc direct copy from SHM active slot straight into the locked IMF2DBuffer.
        {
            let mut st = self.state.lock();
            if self.shutdown.load(Ordering::Acquire) {
                return Err(Error::from(MF_E_SHUTDOWN));
            }
            let StreamState {
                reader,
                fallback_buf,
                last_emit_at,
                ..
            } = &mut *st;

            let mut copy_from_slot = |src: &[u8], meta: crate::shm::FrameMeta| -> windows::core::Result<()> {
                if meta.width == DEFAULT_WIDTH
                    && meta.height == DEFAULT_HEIGHT
                    && meta.stride == DEFAULT_WIDTH
                    && src.len() >= DEFAULT_NV12_BYTES
                {
                    unsafe { copy_tight_nv12_to_mf_buffer(&buffer, src) }
                } else {
                    normalize_nv12_to_target(
                        src,
                        meta.width,
                        meta.height,
                        meta.stride,
                        DEFAULT_WIDTH,
                        DEFAULT_HEIGHT,
                        fallback_buf,
                    );
                    unsafe { copy_tight_nv12_to_mf_buffer(&buffer, fallback_buf) }
                }
            };

            let copied = if let Some((_meta, res)) = reader.read_frame_with(&mut copy_from_slot) {
                res?;
                true
            } else if let Some((_meta, res)) = reader.read_current_with(&mut copy_from_slot) {
                res?;
                true
            } else {
                false
            };

            if !copied {
                if fallback_buf.len() != DEFAULT_NV12_BYTES {
                    fill_placeholder_nv12(fallback_buf, DEFAULT_WIDTH, DEFAULT_HEIGHT);
                }
                unsafe {
                    copy_tight_nv12_to_mf_buffer(&buffer, fallback_buf)?;
                }
            }
            *last_emit_at = Some(Instant::now());
        }

        unsafe {
            buffer.SetCurrentLength(len)?;
            sample.AddBuffer(&buffer)?;
            // Windows 11 FrameServer / Camera App requires live MFGetSystemTime() timestamps!
            sample.SetSampleTime(MFGetSystemTime())?;
            sample.SetSampleDuration(FRAME_DURATION_100NS)?;
            sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
            if let Some(token) = ptoken {
                sample.SetUnknown(&MFSampleExtension_Token, token)?;
            }
            self.events.QueueEventParamUnk(
                MEMediaSample.0 as u32,
                &GUID::zeroed(),
                S_OK,
                &sample,
            )?;
        }
        Ok(())
    }
}

impl IMFMediaStream2_Impl for NectAdaMediaStream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> windows::core::Result<()> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        if value != MF_STREAM_STATE_STOPPED
            && value != MF_STREAM_STATE_PAUSED
            && value != MF_STREAM_STATE_RUNNING
        {
            return Err(Error::from(E_INVALIDARG));
        }

        let changed = {
            let mut st = self.state.lock();
            if st.stream_state == value {
                false
            } else {
                st.stream_state = value;
                if value == MF_STREAM_STATE_RUNNING {
                    st.selected = true;
                }
                true
            }
        };

        if changed {
            let event = match value {
                MF_STREAM_STATE_RUNNING => MEStreamStarted,
                MF_STREAM_STATE_PAUSED => MEStreamPaused,
                _ => MEStreamStopped,
            };
            unsafe {
                self.events
                    .QueueEventParamVar(event.0 as u32, &GUID::zeroed(), S_OK, std::ptr::null())?;
            }
        }
        Ok(())
    }

    fn GetStreamState(&self) -> windows::core::Result<MF_STREAM_STATE> {
        if self.shutdown.load(Ordering::Acquire) {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        Ok(self.state.lock().stream_state)
    }
}

impl IKsControl_Impl for NectAdaMediaStream_Impl {
    fn KsProperty(
        &self,
        _property: *const KSIDENTIFIER,
        _propertylength: u32,
        _propertydata: *mut c_void,
        _datalength: u32,
        bytesreturned: *mut u32,
    ) -> windows::core::Result<()> {
        ks_unsupported(bytesreturned)
    }

    fn KsMethod(
        &self,
        _method: *const KSIDENTIFIER,
        _methodlength: u32,
        _methoddata: *mut c_void,
        _datalength: u32,
        bytesreturned: *mut u32,
    ) -> windows::core::Result<()> {
        ks_unsupported(bytesreturned)
    }

    fn KsEvent(
        &self,
        _event: *const KSIDENTIFIER,
        _eventlength: u32,
        _eventdata: *mut c_void,
        _datalength: u32,
        bytesreturned: *mut u32,
    ) -> windows::core::Result<()> {
        ks_unsupported(bytesreturned)
    }
}

struct SourceState {
    shutdown: bool,
    started: bool,
    consumer_counted: bool,
    pd: IMFPresentationDescriptor,
    stream: IMFMediaStream,
    source_attrs: IMFAttributes,
    stream_attrs: IMFAttributes,
}

#[implement(
    IMFMediaSourceEx,
    IMFMediaSource,
    IMFMediaEventGenerator,
    IMFGetService,
    IKsControl
)]
struct NectAdaMediaSource {
    events: IMFMediaEventQueue,
    vcam_state: Arc<SharedVcamState>,
    state: Mutex<SourceState>,
}

impl NectAdaMediaSource {
    fn create() -> windows::core::Result<IMFMediaSource> {
        let events = unsafe { MFCreateEventQueue()? };
        let mt = create_nv12_media_type(DEFAULT_WIDTH, DEFAULT_HEIGHT, DEFAULT_FPS)?;
        let sd = unsafe { MFCreateStreamDescriptor(0, &[Some(mt.clone())])? };
        unsafe {
            let handler = sd.GetMediaTypeHandler()?;
            handler.SetCurrentMediaType(&mt)?;
        }
        let sd_attrs: IMFAttributes = sd.cast()?;
        apply_mandatory_stream_attributes(&sd_attrs)?;

        let pd = unsafe { MFCreatePresentationDescriptor(Some(&[Some(sd.clone())]))? };
        unsafe {
            pd.SelectStream(0)?;
        }

        let source_attrs = create_source_attributes()?;
        let stream_attrs = create_stream_attributes()?;

        let vcam_state = SharedVcamState::new();
        let stream_obj = NectAdaMediaStream::new(sd, Arc::clone(&vcam_state))?;
        let stream_iface: IMFMediaStream = stream_obj.into();
        let src_obj = Self {
            events,
            vcam_state,
            state: Mutex::new(SourceState {
                shutdown: false,
                started: false,
                consumer_counted: false,
                pd,
                stream: stream_iface.clone(),
                source_attrs,
                stream_attrs,
            }),
        };
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        let src_iface: IMFMediaSource = src_obj.into();
        // SAFETY: `stream_iface` was constructed directly from `NectAdaMediaStream` above.
        unsafe {
            let raw: &NectAdaMediaStream = stream_iface.as_impl();
            raw.set_source(src_iface.clone());
        }
        Ok(src_iface)
    }
}

impl Drop for NectAdaMediaSource {
    fn drop(&mut self) {
        let should_dec = {
            let mut st = self.state.lock();
            if st.consumer_counted {
                st.consumer_counted = false;
                true
            } else {
                false
            }
        };
        if should_dec {
            self.vcam_state.decrement();
        }
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IMFMediaEventGenerator_Impl for NectAdaMediaSource_Impl {
    fn GetEvent(
        &self,
        dwflags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
    ) -> windows::core::Result<IMFMediaEvent> {
        unsafe { self.events.GetEvent(dwflags.0 as u32) }
    }

    fn BeginGetEvent(
        &self,
        pcallback: Option<&IMFAsyncCallback>,
        punkstate: Option<&IUnknown>,
    ) -> windows::core::Result<()> {
        unsafe { self.events.BeginGetEvent(pcallback, punkstate) }
    }

    fn EndGetEvent(&self, presult: Option<&IMFAsyncResult>) -> windows::core::Result<IMFMediaEvent> {
        unsafe { self.events.EndGetEvent(presult) }
    }

    fn QueueEvent(
        &self,
        met: u32,
        guidextendedtype: *const GUID,
        hrstatus: HRESULT,
        pvvalue: *const PROPVARIANT,
    ) -> windows::core::Result<()> {
        unsafe {
            self.events
                .QueueEventParamVar(met, guidextendedtype, hrstatus, pvvalue)
        }
    }
}

impl IMFMediaSource_Impl for NectAdaMediaSource_Impl {
    fn GetCharacteristics(&self) -> windows::core::Result<u32> {
        if self.state.lock().shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> windows::core::Result<IMFPresentationDescriptor> {
        let st = self.state.lock();
        if st.shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        unsafe { st.pd.Clone() }
    }

    fn Start(
        &self,
        ppresentationdescriptor: Option<&IMFPresentationDescriptor>,
        _pguidtimeformat: *const GUID,
        pvarstartposition: *const PROPVARIANT,
    ) -> windows::core::Result<()> {
        let mut st = self.state.lock();
        if st.shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        let pd = ppresentationdescriptor.unwrap_or(&st.pd);
        let mut selected = BOOL(0);
        let mut _sd: Option<IMFStreamDescriptor> = None;
        unsafe {
            let _ = pd.GetStreamDescriptorByIndex(0, &mut selected, &mut _sd);
        }

        let event_type = if st.started {
            MEUpdatedStream
        } else {
            MENewStream
        };
        st.started = true;
        let should_inc = if selected.as_bool() && !st.consumer_counted {
            st.consumer_counted = true;
            true
        } else {
            false
        };
        let stream_iface = st.stream.clone();
        drop(st);

        if should_inc {
            self.vcam_state.increment();
        }

        unsafe {
            if selected.as_bool() {
                self.events.QueueEventParamUnk(
                    event_type.0 as u32,
                    &GUID::zeroed(),
                    S_OK,
                    &stream_iface,
                )?;
                let raw: &NectAdaMediaStream = stream_iface.as_impl();
                raw.notify_started(true, pvarstartposition)?;
            }
            self.events.QueueEventParamVar(
                MESourceStarted.0 as u32,
                &GUID::zeroed(),
                S_OK,
                pvarstartposition,
            )?;
        }
        Ok(())
    }

    fn Stop(&self) -> windows::core::Result<()> {
        let mut st = self.state.lock();
        if st.shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        let should_dec = if st.consumer_counted {
            st.consumer_counted = false;
            true
        } else {
            false
        };
        let stream_iface = st.stream.clone();
        drop(st);
        if should_dec {
            self.vcam_state.decrement();
        }
        unsafe {
            let raw: &NectAdaMediaStream = stream_iface.as_impl();
            let _ = raw.notify_stopped();
            self.events.QueueEventParamVar(
                MESourceStopped.0 as u32,
                &GUID::zeroed(),
                S_OK,
                std::ptr::null(),
            )?;
        }
        Ok(())
    }

    fn Pause(&self) -> windows::core::Result<()> {
        let st = self.state.lock();
        if st.shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        let stream_iface = st.stream.clone();
        drop(st);
        unsafe {
            let raw: &NectAdaMediaStream = stream_iface.as_impl();
            let _ = raw.notify_paused();
            self.events.QueueEventParamVar(
                MESourcePaused.0 as u32,
                &GUID::zeroed(),
                S_OK,
                std::ptr::null(),
            )?;
        }
        Ok(())
    }

    fn Shutdown(&self) -> windows::core::Result<()> {
        let mut st = self.state.lock();
        if !st.shutdown {
            st.shutdown = true;
            let should_dec = if st.consumer_counted {
                st.consumer_counted = false;
                true
            } else {
                false
            };
            let stream_iface = st.stream.clone();
            drop(st);
            if should_dec {
                self.vcam_state.decrement();
            }
            unsafe {
                let raw: &NectAdaMediaStream = stream_iface.as_impl();
                raw.shutdown();
                let _ = self.events.Shutdown();
            }
        }
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for NectAdaMediaSource_Impl {
    fn GetSourceAttributes(&self) -> windows::core::Result<IMFAttributes> {
        let st = self.state.lock();
        if st.shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        Ok(st.source_attrs.clone())
    }

    fn GetStreamAttributes(&self, dwstreamidentifier: u32) -> windows::core::Result<IMFAttributes> {
        let st = self.state.lock();
        if st.shutdown {
            return Err(Error::from(MF_E_SHUTDOWN));
        }
        if dwstreamidentifier != 0 {
            return Err(Error::from(MF_E_INVALIDSTREAMNUMBER));
        }
        Ok(st.stream_attrs.clone())
    }

    fn SetD3DManager(&self, _pmanager: Option<&IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
}

impl IMFGetService_Impl for NectAdaMediaSource_Impl {
    fn GetService(
        &self,
        _guidservice: *const GUID,
        _riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if !ppvobject.is_null() {
            unsafe {
                *ppvobject = std::ptr::null_mut();
            }
        }
        Err(Error::from(MF_E_UNSUPPORTED_SERVICE))
    }
}

impl IKsControl_Impl for NectAdaMediaSource_Impl {
    fn KsProperty(
        &self,
        _property: *const KSIDENTIFIER,
        _propertylength: u32,
        _propertydata: *mut c_void,
        _datalength: u32,
        bytesreturned: *mut u32,
    ) -> windows::core::Result<()> {
        ks_unsupported(bytesreturned)
    }

    fn KsMethod(
        &self,
        _method: *const KSIDENTIFIER,
        _methodlength: u32,
        _methoddata: *mut c_void,
        _datalength: u32,
        bytesreturned: *mut u32,
    ) -> windows::core::Result<()> {
        ks_unsupported(bytesreturned)
    }

    fn KsEvent(
        &self,
        _event: *const KSIDENTIFIER,
        _eventlength: u32,
        _eventdata: *mut c_void,
        _datalength: u32,
        bytesreturned: *mut u32,
    ) -> windows::core::Result<()> {
        ks_unsupported(bytesreturned)
    }
}

#[implement(IMFActivate, IMFAttributes)]
struct NectAdaActivator {
    attrs: IMFAttributes,
    source: Mutex<Option<IMFMediaSource>>,
}

impl NectAdaActivator {
    fn create() -> windows::core::Result<IMFActivate> {
        let mut attrs: Option<IMFAttributes> = None;
        unsafe {
            MFCreateAttributes(&mut attrs, 8)?;
        }
        let attrs = attrs.ok_or_else(|| Error::from(E_FAIL))?;
        ACTIVE_OBJECTS.fetch_add(1, Ordering::AcqRel);
        Ok(Self {
            attrs,
            source: Mutex::new(None),
        }
        .into())
    }
}

impl Drop for NectAdaActivator {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IMFAttributes_Impl for NectAdaActivator_Impl {
    fn GetItem(&self, guidkey: *const GUID, pvalue: *mut PROPVARIANT) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetItem)(self.attrs.as_raw(), guidkey, pvalue as *mut _)
                .ok()
        }
    }

    fn GetItemType(&self, guidkey: *const GUID) -> windows::core::Result<MF_ATTRIBUTE_TYPE> {
        let mut out = MF_ATTRIBUTE_TYPE::default();
        unsafe {
            (Interface::vtable(&self.attrs).GetItemType)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn CompareItem(
        &self,
        guidkey: *const GUID,
        value: *const PROPVARIANT,
    ) -> windows::core::Result<BOOL> {
        let mut out = BOOL(0);
        unsafe {
            (Interface::vtable(&self.attrs).CompareItem)(
                self.attrs.as_raw(),
                guidkey,
                value as *const _,
                &mut out,
            )
            .map(|| out)
        }
    }

    fn Compare(
        &self,
        ptheirs: Option<&IMFAttributes>,
        matchtype: MF_ATTRIBUTES_MATCH_TYPE,
    ) -> windows::core::Result<BOOL> {
        let mut out = BOOL(0);
        unsafe {
            (Interface::vtable(&self.attrs).Compare)(
                self.attrs.as_raw(),
                ptheirs.map_or(std::ptr::null_mut(), Interface::as_raw),
                matchtype,
                &mut out,
            )
            .map(|| out)
        }
    }

    fn GetUINT32(&self, guidkey: *const GUID) -> windows::core::Result<u32> {
        let mut out = 0u32;
        unsafe {
            (Interface::vtable(&self.attrs).GetUINT32)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn GetUINT64(&self, guidkey: *const GUID) -> windows::core::Result<u64> {
        let mut out = 0u64;
        unsafe {
            (Interface::vtable(&self.attrs).GetUINT64)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn GetDouble(&self, guidkey: *const GUID) -> windows::core::Result<f64> {
        let mut out = 0f64;
        unsafe {
            (Interface::vtable(&self.attrs).GetDouble)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn GetGUID(&self, guidkey: *const GUID) -> windows::core::Result<GUID> {
        let mut out = GUID::zeroed();
        unsafe {
            (Interface::vtable(&self.attrs).GetGUID)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn GetStringLength(&self, guidkey: *const GUID) -> windows::core::Result<u32> {
        let mut out = 0u32;
        unsafe {
            (Interface::vtable(&self.attrs).GetStringLength)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn GetString(
        &self,
        guidkey: *const GUID,
        pwszvalue: PWSTR,
        cchbufsize: u32,
        pcchlength: *mut u32,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetString)(
                self.attrs.as_raw(),
                guidkey,
                pwszvalue,
                cchbufsize,
                pcchlength,
            )
            .ok()
        }
    }

    fn GetAllocatedString(
        &self,
        guidkey: *const GUID,
        ppwszvalue: *mut PWSTR,
        pcchlength: *mut u32,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetAllocatedString)(
                self.attrs.as_raw(),
                guidkey,
                ppwszvalue,
                pcchlength,
            )
            .ok()
        }
    }

    fn GetBlobSize(&self, guidkey: *const GUID) -> windows::core::Result<u32> {
        let mut out = 0u32;
        unsafe {
            (Interface::vtable(&self.attrs).GetBlobSize)(self.attrs.as_raw(), guidkey, &mut out)
                .map(|| out)
        }
    }

    fn GetBlob(
        &self,
        guidkey: *const GUID,
        pbuf: *mut u8,
        cbbufsize: u32,
        pcbblobsize: *mut u32,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetBlob)(
                self.attrs.as_raw(),
                guidkey,
                pbuf,
                cbbufsize,
                pcbblobsize,
            )
            .ok()
        }
    }

    fn GetAllocatedBlob(
        &self,
        guidkey: *const GUID,
        ppbuf: *mut *mut u8,
        pcbsize: *mut u32,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetAllocatedBlob)(
                self.attrs.as_raw(),
                guidkey,
                ppbuf,
                pcbsize,
            )
            .ok()
        }
    }

    fn GetUnknown(
        &self,
        guidkey: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetUnknown)(self.attrs.as_raw(), guidkey, riid, ppv).ok()
        }
    }

    fn SetItem(
        &self,
        guidkey: *const GUID,
        value: *const PROPVARIANT,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetItem)(
                self.attrs.as_raw(),
                guidkey,
                value as *const _,
            )
            .ok()
        }
    }

    fn DeleteItem(&self, guidkey: *const GUID) -> windows::core::Result<()> {
        unsafe { (Interface::vtable(&self.attrs).DeleteItem)(self.attrs.as_raw(), guidkey).ok() }
    }

    fn DeleteAllItems(&self) -> windows::core::Result<()> {
        unsafe { (Interface::vtable(&self.attrs).DeleteAllItems)(self.attrs.as_raw()).ok() }
    }

    fn SetUINT32(&self, guidkey: *const GUID, unvalue: u32) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetUINT32)(self.attrs.as_raw(), guidkey, unvalue).ok()
        }
    }

    fn SetUINT64(&self, guidkey: *const GUID, unvalue: u64) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetUINT64)(self.attrs.as_raw(), guidkey, unvalue).ok()
        }
    }

    fn SetDouble(&self, guidkey: *const GUID, fvalue: f64) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetDouble)(self.attrs.as_raw(), guidkey, fvalue).ok()
        }
    }

    fn SetGUID(&self, guidkey: *const GUID, guidvalue: *const GUID) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetGUID)(self.attrs.as_raw(), guidkey, guidvalue).ok()
        }
    }

    fn SetString(&self, guidkey: *const GUID, wszvalue: &PCWSTR) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetString)(self.attrs.as_raw(), guidkey, *wszvalue).ok()
        }
    }

    fn SetBlob(
        &self,
        guidkey: *const GUID,
        pbuf: *const u8,
        cbbufsize: u32,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetBlob)(self.attrs.as_raw(), guidkey, pbuf, cbbufsize)
                .ok()
        }
    }

    fn SetUnknown(
        &self,
        guidkey: *const GUID,
        punknown: Option<&IUnknown>,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).SetUnknown)(
                self.attrs.as_raw(),
                guidkey,
                punknown.map_or(std::ptr::null_mut(), Interface::as_raw),
            )
            .ok()
        }
    }

    fn LockStore(&self) -> windows::core::Result<()> {
        unsafe { (Interface::vtable(&self.attrs).LockStore)(self.attrs.as_raw()).ok() }
    }

    fn UnlockStore(&self) -> windows::core::Result<()> {
        unsafe { (Interface::vtable(&self.attrs).UnlockStore)(self.attrs.as_raw()).ok() }
    }

    fn GetCount(&self) -> windows::core::Result<u32> {
        let mut out = 0u32;
        unsafe {
            (Interface::vtable(&self.attrs).GetCount)(self.attrs.as_raw(), &mut out).map(|| out)
        }
    }

    fn GetItemByIndex(
        &self,
        unindex: u32,
        pguidkey: *mut GUID,
        pvalue: *mut PROPVARIANT,
    ) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).GetItemByIndex)(
                self.attrs.as_raw(),
                unindex,
                pguidkey,
                pvalue as *mut _,
            )
            .ok()
        }
    }

    fn CopyAllItems(&self, pdest: Option<&IMFAttributes>) -> windows::core::Result<()> {
        unsafe {
            (Interface::vtable(&self.attrs).CopyAllItems)(
                self.attrs.as_raw(),
                pdest.map_or(std::ptr::null_mut(), Interface::as_raw),
            )
            .ok()
        }
    }
}

impl IMFActivate_Impl for NectAdaActivator_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut c_void) -> windows::core::Result<()> {
        if riid.is_null() || ppv.is_null() {
            return Err(Error::from(E_POINTER));
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        let source = {
            let mut guard = self.source.lock();
            if let Some(existing) = guard.as_ref() {
                existing.clone()
            } else {
                let created = NectAdaMediaSource::create()?;
                *guard = Some(created.clone());
                created
            }
        };
        unsafe { source.query(riid, ppv).ok() }
    }

    fn ShutdownObject(&self) -> windows::core::Result<()> {
        if let Some(src) = self.source.lock().take() {
            unsafe {
                let _ = src.Shutdown();
            }
        }
        Ok(())
    }

    fn DetachObject(&self) -> windows::core::Result<()> {
        self.source.lock().take();
        Ok(())
    }
}

#[implement(IClassFactory)]
struct NectAdaClassFactory;

impl IClassFactory_Impl for NectAdaClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(Error::from(E_POINTER));
        }
        unsafe {
            *ppvobject = std::ptr::null_mut();
        }
        if punkouter.is_some() {
            return Err(Error::from(CLASS_E_NOAGGREGATION));
        }
        let requested = unsafe { *riid };
        if requested == IMFMediaSource::IID || requested == IMFMediaSourceEx::IID {
            let source = NectAdaMediaSource::create()?;
            unsafe { source.query(riid, ppvobject).ok() }
        } else {
            let activator = NectAdaActivator::create()?;
            unsafe { activator.query(riid, ppvobject).ok() }
        }
    }

    fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
        if flock.as_bool() {
            SERVER_LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            SERVER_LOCKS.fetch_sub(1, Ordering::AcqRel);
        }
        Ok(())
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hinst_dll: HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> BOOL {
    if fdw_reason == DLL_PROCESS_ATTACH {
        DLL_MODULE.store(hinst_dll.0 as isize, Ordering::Release);
        let _ = DisableThreadLibraryCalls(hinst_dll);
    }
    BOOL(1)
}

#[no_mangle]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::Acquire) == 0 && SERVER_LOCKS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if *rclsid != VCAM_CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = NectAdaClassFactory.into();
    factory.query(riid, ppv)
}

#[no_mangle]
pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
    let mod_ptr = DLL_MODULE.load(Ordering::Acquire);
    let mut buf = vec![0u16; 1024];
    let len = GetModuleFileNameW(HMODULE(mod_ptr as *mut c_void), &mut buf) as usize;
    if len == 0 {
        return E_FAIL;
    }
    let path = String::from_utf16_lossy(&buf[..len]);
    match register_clsid_at(HKEY_LOCAL_MACHINE, &path) {
        Ok(()) => S_OK,
        Err(ERROR_ACCESS_DENIED) => E_ACCESSDENIED,
        Err(_) => E_FAIL,
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
    let hklm = unregister_clsid_at(HKEY_LOCAL_MACHINE);
    let hkcu = unregister_clsid_at(HKEY_CURRENT_USER);
    match hklm {
        Ok(()) => S_OK,
        Err(ERROR_ACCESS_DENIED) => E_ACCESSDENIED,
        Err(ERROR_FILE_NOT_FOUND) if hkcu.is_ok() => S_OK,
        Err(_) => E_INVALIDARG,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::MediaFoundation::{
        MFShutdown, MFStartup, MF_EVENT_FLAG_NO_WAIT, MF_VERSION, MFSTARTUP_NOSOCKET,
    };

    #[test]
    fn com_factory_activator_and_frameserver_contract() {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).unwrap();

            let factory: IClassFactory = NectAdaClassFactory.into();

            // 1. Default activation returns IMFActivate supporting IMFAttributes forwarding.
            let activate: IMFActivate = factory.CreateInstance(None).unwrap();
            activate.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 42).unwrap();
            assert_eq!(activate.GetUINT32(&MF_DEVICESTREAM_STREAM_ID).unwrap(), 42);

            // 2. ActivateObject returns IMFMediaSourceEx with mandatory FrameServer attributes.
            let src_ex: IMFMediaSourceEx = activate.ActivateObject().unwrap();
            let src_attrs = src_ex.GetSourceAttributes().unwrap();
            assert_eq!(
                src_attrs.GetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE).unwrap(),
                MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID
            );
            assert_eq!(
                src_attrs
                    .GetUINT32(&MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES)
                    .unwrap(),
                1
            );

            let stream_attrs = src_ex.GetStreamAttributes(0).unwrap();
            assert_eq!(
                stream_attrs.GetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY).unwrap(),
                PINNAME_VIDEO_CAPTURE
            );
            assert_eq!(stream_attrs.GetUINT32(&MF_DEVICESTREAM_STREAM_ID).unwrap(), 0);
            assert_eq!(
                stream_attrs
                    .GetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED)
                    .unwrap(),
                1
            );
            assert_eq!(
                stream_attrs
                    .GetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES)
                    .unwrap(),
                1
            );
            assert_eq!(
                src_ex.GetStreamAttributes(1).unwrap_err().code(),
                MF_E_INVALIDSTREAMNUMBER
            );
            src_ex.SetD3DManager(None).unwrap();

            // 3. Direct CreateInstance for IMFMediaSourceEx also works.
            let direct_src: IMFMediaSourceEx = factory.CreateInstance(None).unwrap();
            direct_src.Shutdown().unwrap();

            // 4. IMFGetService returns MF_E_UNSUPPORTED_SERVICE.
            let get_svc: IMFGetService = src_ex.cast().unwrap();
            let err = get_svc
                .GetService::<IMFMediaSource>(&GUID::zeroed())
                .unwrap_err();
            assert_eq!(err.code(), MF_E_UNSUPPORTED_SERVICE);

            // 5. IKsControl on source returns ERROR_SET_NOT_FOUND (0x80070490).
            let ks_src: IKsControl = src_ex.cast().unwrap();
            let mut bytes_ret = 123u32;
            let ks_err = ks_src
                .KsProperty(&KSIDENTIFIER::default(), 0, std::ptr::null_mut(), 0, &mut bytes_ret)
                .unwrap_err();
            assert_eq!(ks_err.code(), HR_ERROR_SET_NOT_FOUND);
            assert_eq!(bytes_ret, 0);

            // 6. Stream descriptor has mandatory attributes and stream supports IMFMediaStream2 + IKsControl.
            let pd = src_ex.CreatePresentationDescriptor().unwrap();
            let mut selected = BOOL(0);
            let mut sd: Option<IMFStreamDescriptor> = None;
            pd.GetStreamDescriptorByIndex(0, &mut selected, &mut sd).unwrap();
            let sd = sd.unwrap();
            assert!(selected.as_bool());
            assert_eq!(
                sd.GetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY).unwrap(),
                PINNAME_VIDEO_CAPTURE
            );
            assert_eq!(sd.GetUINT32(&MF_DEVICESTREAM_STREAM_ID).unwrap(), 0);
            assert_eq!(sd.GetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED).unwrap(), 1);
            assert_eq!(
                sd.GetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES)
                    .unwrap(),
                1
            );

            src_ex.Start(Some(&pd), std::ptr::null(), std::ptr::null()).unwrap();
            let ev = src_ex.GetEvent(MF_EVENT_FLAG_NO_WAIT).unwrap();
            assert_eq!(ev.GetType().unwrap(), MENewStream.0 as u32);
            let stream_unk = IUnknown::try_from(&ev.GetValue().unwrap()).unwrap();
            let stream2: IMFMediaStream2 = stream_unk.cast().unwrap();
            assert_eq!(stream2.GetStreamState().unwrap(), MF_STREAM_STATE_RUNNING);

            let ks_stream: IKsControl = stream2.cast().unwrap();
            let mut sbytes = 9u32;
            assert_eq!(
                ks_stream
                    .KsMethod(&KSIDENTIFIER::default(), 0, std::ptr::null_mut(), 0, &mut sbytes)
                    .unwrap_err()
                    .code(),
                HR_ERROR_SET_NOT_FOUND
            );
            assert_eq!(sbytes, 0);

            // Drain MEStreamStarted and verify RequestSample sets MFSampleExtension_CleanPoint = 1.
            let sev = stream2.GetEvent(MF_EVENT_FLAG_NO_WAIT).unwrap();
            assert_eq!(sev.GetType().unwrap(), MEStreamStarted.0 as u32);
            stream2.RequestSample(None).unwrap();
            let sample_ev = stream2.GetEvent(MF_EVENT_FLAG_NO_WAIT).unwrap();
            assert_eq!(sample_ev.GetType().unwrap(), MEMediaSample.0 as u32);
            let sample_unk = IUnknown::try_from(&sample_ev.GetValue().unwrap()).unwrap();
            let sample: IMFSample = sample_unk.cast().unwrap();
            assert_eq!(sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap(), 1);

            stream2.SetStreamState(MF_STREAM_STATE_PAUSED).unwrap();
            assert_eq!(stream2.GetStreamState().unwrap(), MF_STREAM_STATE_PAUSED);
            stream2.SetStreamState(MF_STREAM_STATE_STOPPED).unwrap();
            assert_eq!(stream2.GetStreamState().unwrap(), MF_STREAM_STATE_STOPPED);

            activate.ShutdownObject().unwrap();
            let _ = MFShutdown();
        }
    }

    #[test]
    fn normalize_nv12_handles_malformed_odd_and_overflow_dims_without_panic() {
        let mut dst = Vec::new();
        // Exact M-02 regression case: width=1, height=2, stride=1, len=3 used to panic OOB
        normalize_nv12_to_target(&[10, 20, 30], 1, 2, 1, 16, 16, &mut dst);
        assert_eq!(dst.len(), 16 * 16 * 3 / 2);

        // Extreme dimensions must not overflow or panic
        normalize_nv12_to_target(&[0u8; 64], u32::MAX, u32::MAX, u32::MAX, 16, 16, &mut dst);
        assert_eq!(dst.len(), 16 * 16 * 3 / 2);

        // Odd height / zero width fallback
        normalize_nv12_to_target(&[0u8; 64], 4, 3, 4, 16, 16, &mut dst);
        assert_eq!(dst.len(), 16 * 16 * 3 / 2);
    }
}
