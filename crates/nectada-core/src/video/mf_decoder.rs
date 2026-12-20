//! Windows Media Foundation low-latency H.264/HEVC DXVA (D3D11 / VCN 4.0) decoder (`IMFTransform`)
//! outputting NV12 frames directly into `SharedMemoryVideoSink` slots (zero-alloc) and updating
//! downscaled preview RGBA frames.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use nectada_proto::{MediaHeader, ReassembleOutcome, VideoFragHeader, VideoReassembler};
use parking_lot::Mutex;
use tracing::{info, warn};
use windows::core::{Interface, GUID, VARIANT};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVDecNumWorkerThreads, CODECAPI_AVLowLatencyMode, ICodecAPI, IMF2DBuffer,
    IMFActivate, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample,
    IMFTransform, MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Video, MFShutdown, MFStartup, MFTEnumEx, MFVideoFormat_H264,
    MFVideoFormat_HEVC, MFVideoFormat_NV12, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_VERSION, MFT_CATEGORY_VIDEO_DECODER,
    MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_FLUSH,
    MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES,
    MFT_REGISTER_TYPE_INFO, MFSTARTUP_NOSOCKET,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};

use super::{nv12_planes_to_downscaled_rgba_into, VideoSink};
use crate::RawPreviewFrame;

fn unpack_u32_pair(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, (packed & 0xFFFF_FFFF) as u32)
}

/// Decoded NV12 frame returned by `MfVideoDecoder::decode_access_unit`.
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub timestamp_us: u64,
    pub nv12: Vec<u8>,
}

/// D3D11 + DXGI device manager context for hardware DXVA video decoding (e.g. AMD RX 7600 VCN 4.0)
/// with a single reusable `D3D11_USAGE_STAGING` readback texture.
struct DxvaContext {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    manager: IMFDXGIDeviceManager,
    staging: Option<(u32, u32, DXGI_FORMAT, ID3D11Texture2D)>,
}

impl DxvaContext {
    unsafe fn create() -> Result<Self> {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .context("D3D11CreateDevice(VIDEO_SUPPORT | BGRA_SUPPORT) failed")?;

        let device = device.context("D3D11CreateDevice returned null device")?;
        let context = context.context("D3D11CreateDevice returned null immediate context")?;

        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        } else if let Ok(mt) = context.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }

        let mut reset_token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut reset_token, &mut manager)
            .context("MFCreateDXGIDeviceManager failed")?;
        let manager = manager.context("MFCreateDXGIDeviceManager returned null")?;
        manager
            .ResetDevice(&device, reset_token)
            .context("IMFDXGIDeviceManager::ResetDevice failed")?;

        Ok(Self {
            device,
            context,
            manager,
            staging: None,
        })
    }

    unsafe fn ensure_staging(
        &mut self,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> Result<&ID3D11Texture2D> {
        let needs_create = match &self.staging {
            Some((w, h, fmt, _)) => *w != width || *h != height || *fmt != format,
            None => true,
        };
        if needs_create {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut tex: Option<ID3D11Texture2D> = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut tex))
                .context("CreateTexture2D(D3D11_USAGE_STAGING) failed")?;
            let tex = tex.context("CreateTexture2D returned null staging texture")?;
            self.staging = Some((width, height, format, tex));
        }
        Ok(&self.staging.as_ref().unwrap().3)
    }
}

/// Windows Media Foundation `IMFTransform` H.264/HEVC decoder with `CODECAPI_AVLowLatencyMode`,
/// optional D3D11/DXVA hardware acceleration, and pooled input/output `IMFSample` reuse.
pub struct MfVideoDecoder {
    transform: Option<IMFTransform>,
    dxva: Option<DxvaContext>,
    in_sample: Option<IMFSample>,
    in_buffer: Option<IMFMediaBuffer>,
    in_buf_cap: u32,
    out_sample: Option<IMFSample>,
    out_buffer: Option<IMFMediaBuffer>,
    out_buf_cap: u32,
    is_hevc: bool,
    width: u32,
    height: u32,
    stride: u32,
    provides_samples: bool,
    output_buf_size: u32,
    com_owned: bool,
}

// SAFETY: Decoder is accessed exclusively from a single owner (`&mut self`).
unsafe impl Send for MfVideoDecoder {}

impl MfVideoDecoder {
    pub fn new(is_hevc: bool) -> Result<Self> {
        let com_owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let res = unsafe { Self::create_inner(is_hevc, com_owned) };
        if res.is_err() && com_owned {
            unsafe { CoUninitialize() };
        }
        res
    }

    unsafe fn create_inner(is_hevc: bool, com_owned: bool) -> Result<Self> {
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("MFStartup failed")?;

        let subtype = if is_hevc {
            MFVideoFormat_HEVC
        } else {
            MFVideoFormat_H264
        };
        let input_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: subtype,
        };
        let output_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };

        // Activate synchronous decoder MFT (async hardware MFTs require IMFMediaEventGenerator).
        // With IMFDXGIDeviceManager + CODECAPI_AVLowLatencyMode + MF_LOW_LATENCY, CMSH264DecoderMFT
        // / HEVC Decoder MFT runs hardware DXVA (VCN 4.0) with 0-frame DPB reorder delay.
        let flags_sync = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER;
        let transform = activate_first_mft(&input_info, &output_info, flags_sync).with_context(
            || {
                format!(
                    "no synchronous Media Foundation {} decoder MFT available",
                    if is_hevc { "HEVC" } else { "H.264" }
                )
            },
        )?;

        // CRITICAL: Microsoft's H.264/HEVC Decoder MFT reads low-latency & worker-thread limits
        // from IMFTransform::GetAttributes() BEFORE SetInputType. Without these, it buffers
        // 16-45 frames (1.0-1.5+ seconds at 30 fps) in its DPB and multi-thread worker pipeline!
        if let Ok(attrs) = transform.GetAttributes() {
            let _ = attrs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            // Cap internal decoder pipeline threads to 1 so frame-level parallelism adds 0 frame lag.
            let _ = attrs.SetUINT32(&CODECAPI_AVDecNumWorkerThreads, 1);
            info!("configured IMFTransform attributes: AVLowLatencyMode=1, MF_LOW_LATENCY=1, WorkerThreads=1");
        }

        // Also set via ICodecAPI for MFTs that listen on ICodecAPI instead of IMFAttributes.
        if let Ok(codec_api) = transform.cast::<ICodecAPI>() {
            let _ = codec_api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            let _ = codec_api.SetValue(&CODECAPI_AVDecNumWorkerThreads, &VARIANT::from(1u32));
        }

        // Attempt D3D11/DXVA hardware decode BEFORE setting media types; fall back cleanly to SW.
        let mut dxva = match DxvaContext::create() {
            Ok(ctx) => {
                match transform.ProcessMessage(
                    MFT_MESSAGE_SET_D3D_MANAGER,
                    ctx.manager.as_raw() as usize,
                ) {
                    Ok(()) => {
                        info!("DXVA D3D11 hardware decode enabled via IMFDXGIDeviceManager");
                        Some(ctx)
                    }
                    Err(err) => {
                        warn!(
                            "MFT_MESSAGE_SET_D3D_MANAGER rejected ({err}); falling back to software MF decode"
                        );
                        None
                    }
                }
            }
            Err(err) => {
                warn!("D3D11/DXVA initialization failed ({err:#}); falling back to software MF decode");
                None
            }
        };

        let configure_types = |xform: &IMFTransform| -> Result<(u32, u32, u32)> {
            let in_type = MFCreateMediaType()?;
            in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            in_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
            xform
                .SetInputType(0, &in_type, 0)
                .context("IMFTransform::SetInputType failed")?;
            select_nv12_output_type(xform)
        };

        let (width, height, stride) = match configure_types(&transform) {
            Ok(dims) => dims,
            Err(err) if dxva.is_some() => {
                warn!(
                    "media type negotiation failed under DXVA ({err:#}); retrying software MF decode"
                );
                let _ = transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0);
                dxva = None;
                configure_types(&transform)?
            }
            Err(err) => return Err(err),
        };

        let out_info = transform
            .GetOutputStreamInfo(0)
            .context("GetOutputStreamInfo failed")?;
        let provides_samples =
            (out_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
        let output_buf_size = out_info
            .cbSize
            .max(stride.max(1920) * height.max(1088) * 3 / 2);

        let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
        let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);

        Ok(Self {
            transform: Some(transform),
            dxva,
            in_sample: None,
            in_buffer: None,
            in_buf_cap: 0,
            out_sample: None,
            out_buffer: None,
            out_buf_cap: 0,
            is_hevc,
            width,
            height,
            stride,
            provides_samples,
            output_buf_size,
            com_owned,
        })
    }

    pub fn is_hevc(&self) -> bool {
        self.is_hevc
    }

    pub fn is_dxva_active(&self) -> bool {
        self.dxva.is_some()
    }

    pub fn flush(&mut self) {
        if let Some(transform) = &self.transform {
            unsafe {
                let _ = transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            }
        }
    }

    /// Ensure the pooled input `IMFSample` + `IMFMediaBuffer` has at least `needed` bytes capacity.
    unsafe fn ensure_input_buffer(&mut self, needed: u32) -> Result<(IMFSample, IMFMediaBuffer)> {
        if self.in_sample.is_none() || self.in_buffer.is_none() || self.in_buf_cap < needed {
            let new_cap = needed.max(256 * 1024);
            let sample = match &self.in_sample {
                Some(s) => {
                    let _ = s.RemoveAllBuffers();
                    s.clone()
                }
                None => MFCreateSample()?,
            };
            let buffer = MFCreateMemoryBuffer(new_cap)?;
            sample.AddBuffer(&buffer)?;
            self.in_sample = Some(sample.clone());
            self.in_buffer = Some(buffer.clone());
            self.in_buf_cap = new_cap;
            return Ok((sample, buffer));
        }
        Ok((
            self.in_sample.as_ref().unwrap().clone(),
            self.in_buffer.as_ref().unwrap().clone(),
        ))
    }

    /// Ensure the pooled output `IMFSample` + `IMFMediaBuffer` (when `!provides_samples`) has at
    /// least `self.output_buf_size` bytes capacity.
    unsafe fn ensure_output_sample(&mut self) -> Result<IMFSample> {
        let needed = self.output_buf_size.max(1920 * 1088 * 3 / 2);
        if self.out_sample.is_none() || self.out_buffer.is_none() || self.out_buf_cap < needed {
            let sample = MFCreateSample()?;
            let buffer = MFCreateMemoryBuffer(needed)?;
            sample.AddBuffer(&buffer)?;
            self.out_sample = Some(sample.clone());
            self.out_buffer = Some(buffer);
            self.out_buf_cap = needed;
            return Ok(sample);
        }
        if let Some(buf) = &self.out_buffer {
            let _ = buf.SetCurrentLength(0);
        }
        Ok(self.out_sample.as_ref().unwrap().clone())
    }

    /// Feed an encoded Annex-B access unit and invoke `on_frame` for each decoded frame directly
    /// from the locked DXVA staging texture or MF output buffer (zero intermediate 3.11 MB `Vec`).
    ///
    /// Closure arguments: `(vis_w, vis_h, src_stride, alloc_h, timestamp_us, raw_nv12_planes)`
    /// where the Y plane starts at byte 0 and the UV plane starts at `src_stride * alloc_h`.
    pub fn decode_access_unit_with<F>(
        &mut self,
        annex_b: &[u8],
        timestamp_us: u64,
        mut on_frame: F,
    ) -> Result<usize>
    where
        F: FnMut(u32, u32, u32, u32, u64, &[u8]),
    {
        if annex_b.is_empty() {
            return Ok(0);
        }

        unsafe {
            let (in_sample, in_buffer) = self.ensure_input_buffer(annex_b.len() as u32)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut max_len = 0u32;
            in_buffer.Lock(&mut ptr, Some(&mut max_len), None)?;
            if ptr.is_null() || (max_len as usize) < annex_b.len() {
                let _ = in_buffer.Unlock();
                anyhow::bail!(
                    "MFCreateMemoryBuffer returned undersized buffer ({max_len} < {})",
                    annex_b.len()
                );
            }
            std::ptr::copy_nonoverlapping(annex_b.as_ptr(), ptr, annex_b.len());
            in_buffer.Unlock()?;
            in_buffer.SetCurrentLength(annex_b.len() as u32)?;
            in_sample.SetSampleTime((timestamp_us * 10) as i64)?;

            let transform = self
                .transform
                .as_ref()
                .context("MfVideoDecoder transform already released")?
                .clone();

            transform
                .ProcessInput(0, &in_sample, 0)
                .context("IMFTransform::ProcessInput failed")?;

            let mut count = 0usize;
            loop {
                let mut out_sample_opt: Option<IMFSample> = None;
                let mut out_buf_arr = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(None),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];

                if !self.provides_samples {
                    let out_sample = self.ensure_output_sample()?;
                    out_sample_opt = Some(out_sample.clone());
                    out_buf_arr[0].pSample = std::mem::ManuallyDrop::new(Some(out_sample));
                }

                let mut status = 0u32;
                let res = transform.ProcessOutput(0, &mut out_buf_arr, &mut status);
                match res {
                    Ok(()) => {
                        let produced = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pSample)
                            .or(out_sample_opt);
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pEvents);
                        if let Some(s) = produced {
                            if self.deliver_sample(&s, timestamp_us, &mut on_frame) {
                                count += 1;
                            }
                        }
                    }
                    Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pSample);
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pEvents);
                        break;
                    }
                    Err(err) if err.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pSample);
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pEvents);
                        if let Ok((w, h, stride)) = select_nv12_output_type(&transform) {
                            // Security (M-05): clamp untrusted SPS-derived dimensions and avoid u32 overflow.
                            let safe_w = w.clamp(16, 3840);
                            let safe_h = h.clamp(16, 2160);
                            let safe_stride = stride.clamp(safe_w, 8192);
                            self.width = safe_w;
                            self.height = safe_h;
                            self.stride = safe_stride;
                            if let Ok(info) = transform.GetOutputStreamInfo(0) {
                                self.provides_samples =
                                    (info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)
                                        != 0;
                                let calc = (safe_stride.max(1920) as u64)
                                    .saturating_mul(safe_h.max(1088) as u64)
                                    .saturating_mul(3)
                                    / 2;
                                self.output_buf_size =
                                    info.cbSize.max(calc.min(64 * 1024 * 1024) as u32);
                            }
                        }
                    }
                    Err(err) => {
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pSample);
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pEvents);
                        warn!("IMFTransform::ProcessOutput failed: {err}");
                        break;
                    }
                }
            }
            Ok(count)
        }
    }

    unsafe fn deliver_sample<F>(
        &mut self,
        sample: &IMFSample,
        timestamp_us: u64,
        on_frame: &mut F,
    ) -> bool
    where
        F: FnMut(u32, u32, u32, u32, u64, &[u8]),
    {
        let first_buf = sample.GetBufferByIndex(0).ok();

        // 1. DXVA GPU texture fast path: IMFDXGIBuffer -> single reusable STAGING texture -> Map(READ).
        if let (Some(dxva), Some(buf)) = (&mut self.dxva, &first_buf) {
            if let Ok(dxgi_buf) = buf.cast::<IMFDXGIBuffer>() {
                let mut raw_tex: *mut c_void = std::ptr::null_mut();
                if dxgi_buf
                    .GetResource(&ID3D11Texture2D::IID, &mut raw_tex)
                    .is_ok()
                    && !raw_tex.is_null()
                {
                    let tex = ID3D11Texture2D::from_raw(raw_tex);
                    let subresource = dxgi_buf.GetSubresourceIndex().unwrap_or(0);
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    tex.GetDesc(&mut desc);
                    if desc.Width >= 16 && desc.Height >= 16 {
                        if let Ok(staging_tex) =
                            dxva.ensure_staging(desc.Width, desc.Height, desc.Format)
                        {
                            let staging_tex = staging_tex.clone();
                            dxva.context.CopySubresourceRegion(
                                &staging_tex,
                                0,
                                0,
                                0,
                                0,
                                &tex,
                                subresource,
                                None,
                            );
                            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                            if dxva
                                .context
                                .Map(&staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                                .is_ok()
                            {
                                if !mapped.pData.is_null() {
                                    let w = self.width.max(16).min(desc.Width);
                                    let h = self.height.max(16).min(desc.Height);
                                    let vis_w = w.min(1920);
                                    let vis_h = if h == 1088 { 1080 } else { h.min(1080) };
                                    let row_pitch = mapped.RowPitch.max(vis_w);
                                    let alloc_h = desc.Height.max(vis_h);
                                    let total_bytes = (row_pitch as usize)
                                        .saturating_mul(alloc_h as usize)
                                        .saturating_mul(3)
                                        / 2;
                                    let raw = std::slice::from_raw_parts(
                                        mapped.pData as *const u8,
                                        total_bytes,
                                    );
                                    on_frame(vis_w, vis_h, row_pitch, alloc_h, timestamp_us, raw);
                                    dxva.context.Unmap(&staging_tex, 0);
                                    return true;
                                }
                                dxva.context.Unmap(&staging_tex, 0);
                            }
                        }
                    }
                }
            }
        }

        // 2. IMF2DBuffer::Lock2D direct path (avoids ConvertToContiguousBuffer copy).
        if let Some(buf) = &first_buf {
            if let Ok(buf2d) = buf.cast::<IMF2DBuffer>() {
                let cur_len = buf.GetCurrentLength().unwrap_or(0) as usize;
                let mut scan0: *mut u8 = std::ptr::null_mut();
                let mut pitch: i32 = 0;
                if buf2d.Lock2D(&mut scan0, &mut pitch).is_ok() {
                    let mut ok = false;
                    if !scan0.is_null() && pitch > 0 {
                        let p = pitch as usize;
                        let w = self.width.max(16);
                        let h = self.height.max(16);
                        let vis_w = w.min(1920);
                        let vis_h = if h == 1088 { 1080 } else { h.min(1080) };
                        let min_needed = p.saturating_mul(vis_h as usize).saturating_mul(3) / 2;
                        if cur_len >= min_needed && p >= vis_w as usize {
                            let alloc_h = deduce_alloc_h(cur_len, p, h as usize, vis_h as usize);
                            let raw = std::slice::from_raw_parts(scan0, cur_len);
                            on_frame(vis_w, vis_h, p as u32, alloc_h as u32, timestamp_us, raw);
                            ok = true;
                        }
                    }
                    let _ = buf2d.Unlock2D();
                    if ok {
                        return true;
                    }
                }
            }
        }

        // 3. Fallback: IMFMediaBuffer::Lock on contiguous buffer.
        if let Ok(contiguous) = sample.ConvertToContiguousBuffer() {
            let mut p: *mut u8 = std::ptr::null_mut();
            let mut cur_len = 0u32;
            if contiguous.Lock(&mut p, None, Some(&mut cur_len)).is_ok() {
                if !p.is_null() && cur_len > 0 {
                    let raw = std::slice::from_raw_parts(p, cur_len as usize);
                    let w = self.width.max(16);
                    let h = self.height.max(16);
                    let src_stride = self.stride.max(w);
                    let vis_w = w.min(1920);
                    let vis_h = if h == 1088 { 1080 } else { h.min(1080) };
                    let alloc_h =
                        deduce_alloc_h(raw.len(), src_stride as usize, h as usize, vis_h as usize);
                    on_frame(
                        vis_w,
                        vis_h,
                        src_stride,
                        alloc_h as u32,
                        timestamp_us,
                        raw,
                    );
                    let _ = contiguous.Unlock();
                    return true;
                }
                let _ = contiguous.Unlock();
            }
        }

        false
    }

    /// Feed an encoded Annex-B access unit and return zero or more decoded NV12 frames.
    pub fn decode_access_unit(
        &mut self,
        annex_b: &[u8],
        timestamp_us: u64,
    ) -> Result<Vec<DecodedFrame>> {
        let mut frames = Vec::new();
        self.decode_access_unit_with(
            annex_b,
            timestamp_us,
            |vis_w, vis_h, src_stride, alloc_h, ts_us, raw| {
                let total = (vis_w as usize) * (vis_h as usize) * 3 / 2;
                let mut nv12 = vec![0u8; total];
                pack_tight_nv12_into(raw, vis_w, vis_h, src_stride, alloc_h, &mut nv12);
                frames.push(DecodedFrame {
                    width: vis_w,
                    height: vis_h,
                    stride: vis_w,
                    timestamp_us: ts_us,
                    nv12,
                });
            },
        )?;
        Ok(frames)
    }
}

impl Drop for MfVideoDecoder {
    fn drop(&mut self) {
        unsafe {
            if let Some(transform) = self.transform.take() {
                let _ = transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                drop(transform);
            }
            // Release all COM buffers/samples & D3D11/DXGI handles BEFORE MFShutdown/CoUninitialize.
            self.in_sample = None;
            self.in_buffer = None;
            self.out_sample = None;
            self.out_buffer = None;
            self.dxva = None;
            let _ = MFShutdown();
            if self.com_owned {
                CoUninitialize();
            }
        }
    }
}

unsafe fn activate_first_mft(
    input_info: &MFT_REGISTER_TYPE_INFO,
    output_info: &MFT_REGISTER_TYPE_INFO,
    flags: windows::Win32::Media::MediaFoundation::MFT_ENUM_FLAG,
) -> Result<IMFTransform> {
    let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    MFTEnumEx(
        MFT_CATEGORY_VIDEO_DECODER,
        flags,
        Some(input_info),
        Some(output_info),
        &mut activates,
        &mut count,
    )
    .context("MFTEnumEx failed")?;

    let mut chosen: Option<IMFTransform> = None;
    if !activates.is_null() {
        let slice = std::slice::from_raw_parts(activates, count as usize);
        for item in slice {
            if let Some(act) = item {
                if let Ok(mft) = act.ActivateObject::<IMFTransform>() {
                    chosen = Some(mft);
                    break;
                }
            }
        }
        // Release COM pointers allocated by MFTEnumEx.
        for item in std::slice::from_raw_parts_mut(activates, count as usize) {
            drop(item.take());
        }
        CoTaskMemFree(Some(activates as *const c_void));
    }

    chosen.context("MFTEnumEx returned no activatable decoder")
}

unsafe fn select_nv12_output_type(transform: &IMFTransform) -> Result<(u32, u32, u32)> {
    let mut idx = 0u32;
    loop {
        let Ok(mt): windows::core::Result<IMFMediaType> = transform.GetOutputAvailableType(0, idx)
        else {
            break;
        };
        let subtype: GUID = mt.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        if subtype == MFVideoFormat_NV12 {
            transform
                .SetOutputType(0, &mt, 0)
                .context("SetOutputType(NV12) failed")?;
            let (w, h) = mt
                .GetUINT64(&MF_MT_FRAME_SIZE)
                .map(unpack_u32_pair)
                .unwrap_or((1920, 1080));
            let raw_stride = mt.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(w) as i32;
            let stride = raw_stride.unsigned_abs().max(w);
            return Ok((w, h, stride));
        }
        idx += 1;
    }
    anyhow::bail!("decoder does not expose an NV12 output media type")
}

fn deduce_alloc_h(raw_len: usize, stride: usize, coded_h: usize, vis_h: usize) -> usize {
    if stride > 0 {
        let from_len = (raw_len * 2) / (3 * stride);
        from_len.max(coded_h).max(vis_h)
    } else {
        vis_h
    }
}

/// Crop macroblock-padded / strided Media Foundation or DXVA NV12 output (e.g. 1920x1088 or
/// 2048-byte GPU RowPitch) directly into a pre-allocated tight `vis_w x vis_h` NV12 slice
/// (`vis_w * vis_h * 3 / 2` bytes) with zero heap allocations.
pub(crate) fn pack_tight_nv12_into(
    raw: &[u8],
    vis_w: u32,
    vis_h: u32,
    src_stride: u32,
    alloc_h: u32,
    dst: &mut [u8],
) {
    let vw = vis_w as usize;
    let vh = vis_h as usize;
    let st = (src_stride as usize).max(vw);
    let total_dst = vw * vh * 3 / 2;
    debug_assert!(dst.len() >= total_dst);
    let dst = &mut dst[..total_dst];

    if st == vw && (alloc_h as usize) == vh && raw.len() >= total_dst {
        dst.copy_from_slice(&raw[..total_dst]);
        return;
    }

    let uv_src_off = (st * (alloc_h as usize).max(vh)).min(raw.len());
    let y_dst_len = vw * vh;
    let uv_dst_len = vw * (vh / 2);

    // Y plane: single memcpy when stride matches visible width (including 1920x1088 -> 1920x1080).
    if st == vw && y_dst_len <= raw.len() {
        dst[..y_dst_len].copy_from_slice(&raw[..y_dst_len]);
    } else {
        for y in 0..vh {
            let s = y * st;
            let d = y * vw;
            if s + vw <= raw.len() {
                dst[d..d + vw].copy_from_slice(&raw[s..s + vw]);
            } else {
                dst[d..d + vw].fill(16);
            }
        }
    }

    // UV plane: single memcpy when stride matches visible width.
    if st == vw && uv_src_off + uv_dst_len <= raw.len() {
        dst[y_dst_len..y_dst_len + uv_dst_len]
            .copy_from_slice(&raw[uv_src_off..uv_src_off + uv_dst_len]);
    } else {
        for y in 0..(vh / 2) {
            let s = uv_src_off + y * st;
            let d = y_dst_len + y * vw;
            if s + vw <= raw.len() {
                dst[d..d + vw].copy_from_slice(&raw[s..s + vw]);
            } else {
                dst[d..d + vw].fill(128);
            }
        }
    }
}

/// High-level pipeline gluing `VideoReassembler`, `MfVideoDecoder`, `VideoSink`, and preview RGBA.
pub struct VideoPipeline<S: VideoSink> {
    reassembler: VideoReassembler,
    decoder: Option<MfVideoDecoder>,
    sink: S,
    preview: Arc<Mutex<Option<RawPreviewFrame>>>,
    last_preview_poll_ms: Arc<AtomicU64>,
    preview_buf: Vec<u8>,
    frame_counter: u64,
    last_preview_at: Instant,
}

impl<S: VideoSink> VideoPipeline<S> {
    pub fn new(
        sink: S,
        preview: Arc<Mutex<Option<RawPreviewFrame>>>,
        last_preview_poll_ms: Arc<AtomicU64>,
    ) -> Self {
        Self {
            reassembler: VideoReassembler::new(),
            decoder: None,
            sink,
            preview,
            last_preview_poll_ms,
            preview_buf: Vec::new(),
            frame_counter: 0,
            last_preview_at: Instant::now() - std::time::Duration::from_secs(1),
        }
    }

    pub fn reset(&mut self) {
        self.reassembler.reset();
        if let Some(dec) = &mut self.decoder {
            dec.flush();
        }
    }

    /// Push one video fragment. Returns `(decoded_frames_count, needs_keyframe)`.
    pub fn push_fragment(
        &mut self,
        header: &MediaHeader,
        frag: &VideoFragHeader,
        payload: &[u8],
    ) -> (usize, bool) {
        let (completed, dropped) = match self.reassembler.push(header, frag, payload) {
            ReassembleOutcome::Incomplete => (None, false),
            ReassembleOutcome::Complete(f) => (Some(f), false),
            ReassembleOutcome::DroppedPrevious { completed } => (completed, true),
        };

        let Some(frame) = completed else {
            return (0, dropped);
        };

        let recreate = self
            .decoder
            .as_ref()
            .map_or(true, |d| d.is_hevc() != frame.is_hevc);
        if recreate {
            match MfVideoDecoder::new(frame.is_hevc) {
                Ok(dec) => self.decoder = Some(dec),
                Err(err) => {
                    warn!("failed to create MF decoder: {err:#}");
                    return (0, dropped);
                }
            }
        }

        let Some(dec) = &mut self.decoder else {
            return (0, dropped);
        };

        let sink = &mut self.sink;
        let preview = &self.preview;
        let last_preview_poll_ms = &self.last_preview_poll_ms;
        let preview_buf = &mut self.preview_buf;
        let frame_counter = &mut self.frame_counter;
        let last_preview_at = &mut self.last_preview_at;

        let decode_res = dec.decode_access_unit_with(
            &frame.data,
            frame.timestamp_us,
            |vis_w, vis_h, src_stride, alloc_h, ts_us, raw| {
                let payload_len = (vis_w as usize) * (vis_h as usize) * 3 / 2;
                let write_res = sink.write_nv12_in_place(
                    vis_w,
                    vis_h,
                    vis_w,
                    ts_us,
                    payload_len,
                    &mut |slot| {
                        pack_tight_nv12_into(raw, vis_w, vis_h, src_stride, alloc_h, slot);
                        Ok(())
                    },
                );
                if let Err(err) = write_res {
                    warn!("SHM video sink write failed: {err:#}");
                }
                *frame_counter = frame_counter.wrapping_add(1);

                // Gate preview conversion on active UI polling (within last 500 ms) at ~15 fps (66 ms).
                // Runs AFTER SHM publish + SetEvent wakeup, directly from the locked MF/DXVA buffer
                // with zero intermediate 3.11 MB Vec allocation.
                let last_poll = last_preview_poll_ms.load(Ordering::Relaxed);
                let ui_polling =
                    last_poll != 0 && crate::monotonic_ms().saturating_sub(last_poll) <= 500;
                if ui_polling && last_preview_at.elapsed().as_millis() >= 66 {
                    let uv_offset = (src_stride as usize) * (alloc_h as usize).max(vis_h as usize);
                    let (pw, ph) = nv12_planes_to_downscaled_rgba_into(
                        raw,
                        vis_w,
                        vis_h,
                        src_stride,
                        uv_offset,
                        320,
                        180,
                        preview_buf,
                    );
                    if pw > 0 && ph > 0 {
                        let mut guard = preview.lock();
                        let mut recycled = guard.take().map(|f| f.rgba).unwrap_or_default();
                        std::mem::swap(preview_buf, &mut recycled);
                        *guard = Some(RawPreviewFrame {
                            width: pw,
                            height: ph,
                            frame_id: *frame_counter,
                            rgba: recycled,
                        });
                        *last_preview_at = Instant::now();
                    }
                }
            },
        );

        match decode_res {
            Ok(count) => (count, dropped),
            Err(err) => {
                warn!("MF decode error: {err:#}");
                (0, true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_tight_nv12_into_crops_1088_and_strided_pitch() {
        // Simulate 16x16 coded surface with stride=32 and visible 16x12
        let vis_w = 16u32;
        let vis_h = 12u32;
        let stride = 32u32;
        let alloc_h = 16u32;
        let mut raw = vec![0u8; (stride * alloc_h * 3 / 2) as usize];
        for y in 0..alloc_h as usize {
            for x in 0..vis_w as usize {
                raw[y * stride as usize + x] = (y as u8).wrapping_add(10);
            }
        }
        let uv_off = (stride * alloc_h) as usize;
        for y in 0..(alloc_h / 2) as usize {
            for x in 0..vis_w as usize {
                raw[uv_off + y * stride as usize + x] = (y as u8).wrapping_add(100);
            }
        }

        let mut dst = vec![0u8; (vis_w * vis_h * 3 / 2) as usize];
        pack_tight_nv12_into(&raw, vis_w, vis_h, stride, alloc_h, &mut dst);

        // Verify Y rows 0..12
        for y in 0..vis_h as usize {
            let row = &dst[y * vis_w as usize..(y + 1) * vis_w as usize];
            assert!(row.iter().all(|&b| b == (y as u8) + 10));
        }
        // Verify UV rows 0..6
        let dst_uv = (vis_w * vis_h) as usize;
        for y in 0..(vis_h / 2) as usize {
            let row = &dst[dst_uv + y * vis_w as usize..dst_uv + (y + 1) * vis_w as usize];
            assert!(row.iter().all(|&b| b == (y as u8) + 100));
        }
    }

    #[test]
    fn mf_h264_decoder_initializes_with_dxva_or_sw_fallback() {
        let dec = MfVideoDecoder::new(false).expect("MfVideoDecoder H.264 init");
        assert!(!dec.is_hevc());
        // On AMD RX 7600 Windows 11, DXVA should succeed (and SW fallback is also acceptable in headless CI).
        let _dxva = dec.is_dxva_active();
    }
}
