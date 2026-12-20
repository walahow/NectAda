//! Windows Media Foundation low-latency H.264/HEVC DXVA decoder (`IMFTransform`)
//! outputting NV12 frames into `SharedMemoryVideoSink` and updating preview RGBA frames.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use nectada_proto::{
    MediaHeader, ReassembleOutcome, VideoFragHeader, VideoReassembler,
};
use parking_lot::Mutex;
use tracing::{info, warn};
use windows::core::{Interface, GUID, VARIANT};
use windows::Win32::Media::MediaFoundation::{
    CODECAPI_AVDecNumWorkerThreads, CODECAPI_AVLowLatencyMode, ICodecAPI, IMFActivate,
    IMFMediaType, IMFSample, IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer,
    MFCreateSample, MFMediaType_Video, MFShutdown, MFStartup, MFTEnumEx, MFVideoFormat_H264,
    MFVideoFormat_HEVC, MFVideoFormat_NV12, MF_E_TRANSFORM_NEED_MORE_INPUT,
    MF_E_TRANSFORM_STREAM_CHANGE, MF_LOW_LATENCY, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE,
    MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_VERSION, MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
    MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFSTARTUP_NOSOCKET,
};
use windows::Win32::System::Com::{CoTaskMemFree, CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::{base64_encode, nv12_to_downscaled_rgba, VideoSink};
use crate::PreviewFrame;

fn unpack_u32_pair(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, (packed & 0xFFFF_FFFF) as u32)
}

/// Decoded NV12 frame returned by `MfVideoDecoder`.
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub timestamp_us: u64,
    pub nv12: Vec<u8>,
}

/// Windows Media Foundation `IMFTransform` H.264/HEVC decoder with `CODECAPI_AVLowLatencyMode`.
pub struct MfVideoDecoder {
    transform: IMFTransform,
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
        // With CODECAPI_AVLowLatencyMode + MF_LOW_LATENCY set on IMFTransform::GetAttributes(),
        // CMSH264DecoderMFT decodes 1080p30 in ~2-4 ms with 0-frame DPB reorder delay.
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

        let in_type = MFCreateMediaType()?;
        in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        in_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        transform
            .SetInputType(0, &in_type, 0)
            .context("IMFTransform::SetInputType failed")?;

        let (width, height, stride) = select_nv12_output_type(&transform)?;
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
            transform,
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

    pub fn flush(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
        }
    }

    /// Feed an encoded Annex-B access unit and return zero or more decoded NV12 frames.
    pub fn decode_access_unit(
        &mut self,
        annex_b: &[u8],
        timestamp_us: u64,
    ) -> Result<Vec<DecodedFrame>> {
        if annex_b.is_empty() {
            return Ok(Vec::new());
        }

        unsafe {
            let sample: IMFSample = MFCreateSample()?;
            let buffer = MFCreateMemoryBuffer(annex_b.len() as u32)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut max_len = 0u32;
            buffer.Lock(&mut ptr, Some(&mut max_len), None)?;
            std::ptr::copy_nonoverlapping(annex_b.as_ptr(), ptr, annex_b.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(annex_b.len() as u32)?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime((timestamp_us * 10) as i64)?;

            self.transform
                .ProcessInput(0, &sample, 0)
                .context("IMFTransform::ProcessInput failed")?;

            let mut frames = Vec::new();
            loop {
                let mut out_sample_opt: Option<IMFSample> = None;
                let mut out_buf_arr = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(None),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];

                if !self.provides_samples {
                    let out_sample = MFCreateSample()?;
                    let out_mem = MFCreateMemoryBuffer(self.output_buf_size)?;
                    out_sample.AddBuffer(&out_mem)?;
                    out_sample_opt = Some(out_sample.clone());
                    out_buf_arr[0].pSample = std::mem::ManuallyDrop::new(Some(out_sample));
                }

                let mut status = 0u32;
                let res = self.transform.ProcessOutput(0, &mut out_buf_arr, &mut status);
                match res {
                    Ok(()) => {
                        let produced = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pSample)
                            .or(out_sample_opt);
                        let _ = std::mem::ManuallyDrop::take(&mut out_buf_arr[0].pEvents);
                        if let Some(s) = produced {
                            if let Ok(contiguous) = s.ConvertToContiguousBuffer() {
                                let mut p: *mut u8 = std::ptr::null_mut();
                                let mut cur_len = 0u32;
                                if contiguous.Lock(&mut p, None, Some(&mut cur_len)).is_ok() {
                                    let raw = std::slice::from_raw_parts(p, cur_len as usize);
                                    let w = self.width.max(16);
                                    let h = self.height.max(16);
                                    let src_stride = self.stride.max(w);
                                    // Crop H.264 16-pixel macroblock padding (e.g. 1920x1088 -> 1920x1080)
                                    // and pack tightly so NV12 fits SHM's exact 1920x1080 slot (3,110,400 B).
                                    let vis_w = w.min(1920);
                                    let vis_h = if h == 1088 { 1080 } else { h.min(1080) };
                                    let nv12 = pack_tight_nv12(raw, vis_w, vis_h, src_stride, h);
                                    let _ = contiguous.Unlock();
                                    frames.push(DecodedFrame {
                                        width: vis_w,
                                        height: vis_h,
                                        stride: vis_w,
                                        timestamp_us,
                                        nv12,
                                    });
                                }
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
                        if let Ok((w, h, stride)) = select_nv12_output_type(&self.transform) {
                            self.width = w;
                            self.height = h;
                            self.stride = stride;
                            if let Ok(info) = self.transform.GetOutputStreamInfo(0) {
                                self.provides_samples =
                                    (info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)
                                        != 0;
                                self.output_buf_size =
                                    info.cbSize.max(stride.max(1920) * h.max(1088) * 3 / 2);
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
            Ok(frames)
        }
    }
}

impl Drop for MfVideoDecoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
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

/// Crop macroblock-padded / strided Media Foundation NV12 output (e.g. 1920x1088) into tight
/// `vis_w x vis_h` NV12 (`vis_w * vis_h * 3 / 2` bytes) with accurate UV plane offset.
fn pack_tight_nv12(raw: &[u8], vis_w: u32, vis_h: u32, src_stride: u32, coded_h: u32) -> Vec<u8> {
    let vw = vis_w as usize;
    let vh = vis_h as usize;
    let st = (src_stride as usize).max(vw);
    let total_dst = vw * vh * 3 / 2;

    if st == vw && (coded_h as usize) == vh && raw.len() == total_dst {
        return raw.to_vec();
    }

    // Deduce allocated plane height from buffer length (handles 1088-row macroblock surfaces).
    let alloc_h = if st > 0 {
        let from_len = (raw.len() * 2) / (3 * st);
        from_len.max(coded_h as usize).max(vh)
    } else {
        vh
    };
    let uv_src_off = (st * alloc_h).min(raw.len());

    let mut out = vec![0u8; total_dst];
    let y_dst_len = vw * vh;
    out[y_dst_len..].fill(128);

    for y in 0..vh {
        let s = y * st;
        if s + vw <= raw.len() {
            out[y * vw..(y + 1) * vw].copy_from_slice(&raw[s..s + vw]);
        }
    }
    for y in 0..(vh / 2) {
        let s = uv_src_off + y * st;
        if s + vw <= raw.len() {
            out[y_dst_len + y * vw..y_dst_len + (y + 1) * vw].copy_from_slice(&raw[s..s + vw]);
        }
    }
    out
}

/// High-level pipeline gluing `VideoReassembler`, `MfVideoDecoder`, `VideoSink`, and preview RGBA.
pub struct VideoPipeline<S: VideoSink> {
    reassembler: VideoReassembler,
    decoder: Option<MfVideoDecoder>,
    sink: S,
    preview: Arc<Mutex<Option<PreviewFrame>>>,
    frame_counter: u64,
    last_preview_at: Instant,
}

impl<S: VideoSink> VideoPipeline<S> {
    pub fn new(sink: S, preview: Arc<Mutex<Option<PreviewFrame>>>) -> Self {
        Self {
            reassembler: VideoReassembler::new(),
            decoder: None,
            sink,
            preview,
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

        let decoded = match dec.decode_access_unit(&frame.data, frame.timestamp_us) {
            Ok(list) => list,
            Err(err) => {
                warn!("MF decode error: {err:#}");
                return (0, true);
            }
        };

        let mut count = 0usize;
        for df in decoded {
            if let Err(err) = self
                .sink
                .write_nv12(df.width, df.height, df.stride, df.timestamp_us, &df.nv12)
            {
                warn!("SHM video sink write failed: {err:#}");
            }
            self.frame_counter = self.frame_counter.wrapping_add(1);
            count += 1;

            // Keep viewfinder preview lightweight (320x180 = 4x less base64 IPC than 640x360)
            // while Virtual Camera Shared Memory receives full 1920x1080 NV12 at 30 fps.
            if self.last_preview_at.elapsed().as_millis() >= 33 {
                let (pw, ph, rgba) =
                    nv12_to_downscaled_rgba(&df.nv12, df.width, df.height, df.stride, 320, 180);
                if pw > 0 && ph > 0 {
                    *self.preview.lock() = Some(PreviewFrame {
                        width: pw,
                        height: ph,
                        frame_id: self.frame_counter,
                        rgba_base64: base64_encode(&rgba),
                    });
                    self.last_preview_at = Instant::now();
                }
            }
        }

        (count, dropped)
    }
}
