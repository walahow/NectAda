//! GPU D3D11 BGRA -> NV12 conversion (`ID3D11VideoProcessor`) and Windows Media Foundation
//! ultra-low-latency H.264 / HEVC hardware encoder (AMD VCN / NVENC / QSV) with automatic
//! synchronous software H.264 fallback and inline Annex-B SPS/PPS/VPS caching.

/// Encoded Annex-B access unit emitted by [`MfDisplayEncoder`].
#[derive(Debug, Clone)]
pub struct EncodedAccessUnit {
    pub data: Vec<u8>,
    pub is_keyframe: bool,
    pub is_hevc: bool,
    pub timestamp_us: u64,
}

/// Find Annex-B NAL unit start offsets `(start_code_pos, nal_header_pos)` in `annex_b`.
fn find_annex_b_nals(annex_b: &[u8]) -> Vec<(usize, usize)> {
    let mut nals = Vec::new();
    let len = annex_b.len();
    let mut i = 0usize;
    while i + 3 < len {
        if annex_b[i] == 0 && annex_b[i + 1] == 0 {
            if annex_b[i + 2] == 1 {
                nals.push((i, i + 3));
                i += 3;
                continue;
            }
            if i + 4 < len && annex_b[i + 2] == 0 && annex_b[i + 3] == 1 {
                nals.push((i, i + 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    nals
}

/// Extract parameter-set NAL units (H.264 SPS/PPS; HEVC VPS/SPS/PPS) and detect whether
/// `annex_b` contains an IDR / CRA keyframe and inline parameter sets.
pub(crate) fn inspect_annex_b(
    annex_b: &[u8],
    is_hevc: bool,
) -> (Vec<u8>, bool, bool) {
    let nals = find_annex_b_nals(annex_b);
    let mut param_sets = Vec::new();
    let mut has_idr = false;
    let mut has_sps = false;

    for (idx, &(sc_pos, hdr_pos)) in nals.iter().enumerate() {
        let end_pos = if idx + 1 < nals.len() {
            nals[idx + 1].0
        } else {
            annex_b.len()
        };
        if hdr_pos >= end_pos {
            continue;
        }
        let nal_byte = annex_b[hdr_pos];
        if is_hevc {
            let nal_type = (nal_byte >> 1) & 0x3F;
            if matches!(nal_type, 32 | 33 | 34) {
                param_sets.extend_from_slice(&annex_b[sc_pos..end_pos]);
                if nal_type == 33 {
                    has_sps = true;
                }
            } else if matches!(nal_type, 19 | 20 | 21) {
                has_idr = true;
            }
        } else {
            let nal_type = nal_byte & 0x1F;
            if matches!(nal_type, 7 | 8) {
                param_sets.extend_from_slice(&annex_b[sc_pos..end_pos]);
                if nal_type == 7 {
                    has_sps = true;
                }
            } else if nal_type == 5 {
                has_idr = true;
            }
        }
    }

    (param_sets, has_idr, has_sps)
}

/// Ensure cached parameter sets are updated and prepended inline on every IDR keyframe so
/// Android `MediaCodec` always initializes cleanly on frame 1.
pub(crate) fn normalize_keyframe_annex_b(
    cached_param_sets: &mut Vec<u8>,
    au_bytes: &mut Vec<u8>,
    is_hevc: bool,
    clean_point_hint: bool,
) -> bool {
    let (params, has_idr, has_sps) = inspect_annex_b(au_bytes, is_hevc);
    if !params.is_empty() {
        *cached_param_sets = params;
    }
    let is_keyframe = has_idr || clean_point_hint;
    if is_keyframe && !has_sps && !cached_param_sets.is_empty() {
        let mut combined = Vec::with_capacity(cached_param_sets.len() + au_bytes.len());
        combined.extend_from_slice(cached_param_sets);
        combined.extend_from_slice(au_bytes);
        *au_bytes = combined;
    }
    is_keyframe
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;

    use anyhow::{bail, Context, Result};
    use nectada_proto::VideoCodec;
    use tracing::{info, warn};
    use windows::core::{Interface, GUID, VARIANT};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
        ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
        ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ,
        D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
        D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
        D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
        D3D11_VPOV_DIMENSION_TEXTURE2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Media::MediaFoundation::{
        eAVEncCommonRateControlMode_CBR, eAVEncCommonRateControlMode_LowDelayVBR,
        eAVEncH264VProfile_Main, CODECAPI_AVEncCommonMeanBitRate,
        CODECAPI_AVEncCommonRateControlMode, CODECAPI_AVEncMPVDefaultBPictureCount,
        CODECAPI_AVEncMPVGOPSize, CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode,
        ICodecAPI, IMFActivate, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaEventGenerator,
        IMFSample, IMFTransform, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer,
        MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFShutdown, MFStartup, MFTEnumEx,
        MFMediaType_Video, MFSampleExtension_CleanPoint, MFVideoFormat_H264, MFVideoFormat_HEVC,
        MFVideoFormat_NV12, MFVideoInterlace_Progressive, MF_E_NO_EVENTS_AVAILABLE,
        MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_EVENT_FLAG_NO_WAIT,
        MF_LOW_LATENCY, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
        MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
        MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION,
        MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE,
        MFT_ENUM_FLAG_SORTANDFILTER, MFT_ENUM_FLAG_SYNCMFT, MFT_FRIENDLY_NAME_Attribute,
        MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MFSTARTUP_NOSOCKET,
        METransformHaveOutput, METransformNeedInput,
    };
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
    };

    use super::{normalize_keyframe_annex_b, EncodedAccessUnit};

    fn pack_u32_pair(hi: u32, lo: u32) -> u64 {
        ((hi as u64) << 32) | (lo as u64)
    }

    struct VideoProcessorConverter {
        video_device: ID3D11VideoDevice,
        video_context: ID3D11VideoContext,
        enumerator: ID3D11VideoProcessorEnumerator,
        processor: ID3D11VideoProcessor,
        nv12_tex: ID3D11Texture2D,
        nv12_out_view: ID3D11VideoProcessorOutputView,
        nv12_staging: Option<ID3D11Texture2D>,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
    }

    impl VideoProcessorConverter {
        unsafe fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            src_w: u32,
            src_h: u32,
            dst_w: u32,
            dst_h: u32,
            fps: u32,
        ) -> Result<Self> {
            let video_device: ID3D11VideoDevice = device
                .cast()
                .context("ID3D11Device does not support ID3D11VideoDevice")?;
            let video_context: ID3D11VideoContext = context
                .cast()
                .context("ID3D11DeviceContext does not support ID3D11VideoContext")?;

            let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL {
                    Numerator: fps.max(1),
                    Denominator: 1,
                },
                InputWidth: src_w,
                InputHeight: src_h,
                OutputFrameRate: DXGI_RATIONAL {
                    Numerator: fps.max(1),
                    Denominator: 1,
                },
                OutputWidth: dst_w,
                OutputHeight: dst_h,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let enumerator = video_device
                .CreateVideoProcessorEnumerator(&content_desc)
                .context("CreateVideoProcessorEnumerator failed")?;
            let processor = video_device
                .CreateVideoProcessor(&enumerator, 0)
                .context("CreateVideoProcessor failed")?;

            let nv12_desc = D3D11_TEXTURE2D_DESC {
                Width: dst_w,
                Height: dst_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_NV12,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut nv12_tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&nv12_desc, None, Some(&mut nv12_tex))
                .context("CreateTexture2D(NV12) failed")?;
            let nv12_tex = nv12_tex.context("CreateTexture2D(NV12) returned null")?;

            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut nv12_out_view: Option<ID3D11VideoProcessorOutputView> = None;
            video_device
                .CreateVideoProcessorOutputView(
                    &nv12_tex,
                    &enumerator,
                    &out_desc,
                    Some(&mut nv12_out_view),
                )
                .context("CreateVideoProcessorOutputView(NV12) failed")?;
            let nv12_out_view = nv12_out_view.context("CreateVideoProcessorOutputView returned null")?;

            Ok(Self {
                video_device,
                video_context,
                enumerator,
                processor,
                nv12_tex,
                nv12_out_view,
                nv12_staging: None,
                src_w,
                src_h,
                dst_w,
                dst_h,
            })
        }

        unsafe fn convert_bgra_to_nv12(
            &mut self,
            src_bgra: &ID3D11Texture2D,
        ) -> Result<&ID3D11Texture2D> {
            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
            };
            let mut in_view: Option<ID3D11VideoProcessorInputView> = None;
            self.video_device
                .CreateVideoProcessorInputView(
                    src_bgra,
                    &self.enumerator,
                    &in_desc,
                    Some(&mut in_view),
                )
                .context("CreateVideoProcessorInputView(BGRA) failed")?;
            let in_view = in_view.context("CreateVideoProcessorInputView returned null")?;

            let src_rect = RECT {
                left: 0,
                top: 0,
                right: self.src_w as i32,
                bottom: self.src_h as i32,
            };
            let dst_rect = RECT {
                left: 0,
                top: 0,
                right: self.dst_w as i32,
                bottom: self.dst_h as i32,
            };
            self.video_context.VideoProcessorSetStreamSourceRect(
                &self.processor,
                0,
                true,
                Some(&src_rect),
            );
            self.video_context.VideoProcessorSetStreamDestRect(
                &self.processor,
                0,
                true,
                Some(&dst_rect),
            );
            self.video_context.VideoProcessorSetOutputTargetRect(
                &self.processor,
                true,
                Some(&dst_rect),
            );

            let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                OutputIndex: 0,
                InputFrameOrField: 0,
                PastFrames: 0,
                FutureFrames: 0,
                ppPastSurfaces: std::ptr::null_mut(),
                pInputSurface: std::mem::ManuallyDrop::new(Some(in_view)),
                ppFutureSurfaces: std::ptr::null_mut(),
                ppPastSurfacesRight: std::ptr::null_mut(),
                pInputSurfaceRight: std::mem::ManuallyDrop::new(None),
                ppFutureSurfacesRight: std::mem::ManuallyDrop::new(None).as_mut_ptr_workaround(),
            };
            let streams = [stream];
            let blt_res = self
                .video_context
                .VideoProcessorBlt(&self.processor, &self.nv12_out_view, 0, &streams);
            // Release input surface ref held inside ManuallyDrop.
            let mut s0 = streams;
            let _ = std::mem::ManuallyDrop::take(&mut s0[0].pInputSurface);
            let _ = std::mem::ManuallyDrop::take(&mut s0[0].pInputSurfaceRight);
            blt_res.context("ID3D11VideoContext::VideoProcessorBlt failed")?;
            Ok(&self.nv12_tex)
        }

        unsafe fn copy_nv12_to_cpu(
            &mut self,
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            out_tight: &mut Vec<u8>,
        ) -> Result<()> {
            if self.nv12_staging.is_none() {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: self.dst_w,
                    Height: self.dst_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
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
                device
                    .CreateTexture2D(&desc, None, Some(&mut tex))
                    .context("CreateTexture2D(nv12_staging) failed")?;
                self.nv12_staging = tex;
            }
            let staging = self.nv12_staging.as_ref().unwrap().clone();
            context.CopyResource(&staging, &self.nv12_tex);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .context("Map(nv12_staging) failed")?;
            if mapped.pData.is_null() {
                context.Unmap(&staging, 0);
                bail!("Map(nv12_staging) returned null pointer");
            }

            let w = self.dst_w as usize;
            let h = self.dst_h as usize;
            let pitch = (mapped.RowPitch as usize).max(w);
            let tight_len = w * h * 3 / 2;
            out_tight.resize(tight_len, 0);

            let src_base = mapped.pData as *const u8;
            // Y plane
            for y in 0..h {
                let src = std::slice::from_raw_parts(src_base.add(y * pitch), w);
                out_tight[y * w..(y + 1) * w].copy_from_slice(src);
            }
            // UV plane
            let uv_src_base = src_base.add(h * pitch);
            let uv_dst_off = w * h;
            for y in 0..(h / 2) {
                let src = std::slice::from_raw_parts(uv_src_base.add(y * pitch), w);
                out_tight[uv_dst_off + y * w..uv_dst_off + (y + 1) * w].copy_from_slice(src);
            }

            context.Unmap(&staging, 0);
            Ok(())
        }
    }

    trait NullMutExt {
        fn as_mut_ptr_workaround(self) -> *mut Option<ID3D11VideoProcessorInputView>;
    }

    impl NullMutExt for std::mem::ManuallyDrop<Option<ID3D11VideoProcessorInputView>> {
        fn as_mut_ptr_workaround(self) -> *mut Option<ID3D11VideoProcessorInputView> {
            std::ptr::null_mut()
        }
    }

    /// Ultra-low-latency Media Foundation H.264/HEVC encoder (Hardware DXGI MFT with automatic
    /// synchronous Software H.264 fallback).
    pub struct MfDisplayEncoder {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        converter: Option<VideoProcessorConverter>,
        transform: Option<IMFTransform>,
        event_gen: Option<IMFMediaEventGenerator>,
        dxgi_manager: Option<IMFDXGIDeviceManager>,
        is_async: bool,
        use_dxgi_input: bool,
        provides_samples: bool,
        output_buf_size: u32,
        out_sample: Option<IMFSample>,
        out_buffer: Option<IMFMediaBuffer>,
        cpu_nv12_scratch: Vec<u8>,
        cached_param_sets: Vec<u8>,
        pending_input_requests: u32,
        width: u32,
        height: u32,
        fps: u32,
        is_hevc: bool,
        encoder_name: String,
        com_owned: bool,
    }

    // SAFETY: Accessed exclusively from a single display encoder thread (`&mut self`).
    unsafe impl Send for MfDisplayEncoder {}

    impl MfDisplayEncoder {
        pub fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            width: u32,
            height: u32,
            fps: u32,
            bitrate_bps: u32,
            codec: VideoCodec,
        ) -> Result<Self> {
            let com_owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let res = unsafe {
                Self::create_inner(device, context, width, height, fps, bitrate_bps, codec, com_owned)
            };
            if res.is_err() && com_owned {
                unsafe { CoUninitialize() };
            }
            res
        }

        #[allow(clippy::too_many_arguments)]
        unsafe fn create_inner(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            width: u32,
            height: u32,
            fps: u32,
            bitrate_bps: u32,
            codec: VideoCodec,
            com_owned: bool,
        ) -> Result<Self> {
            // NV12 and H.264/HEVC require even dimensions.
            let enc_w = (width.max(64)) & !1;
            let enc_h = (height.max(64)) & !1;
            let enc_fps = fps.clamp(15, 120);
            let enc_bitrate = bitrate_bps.clamp(2_000_000, 80_000_000);

            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).context("MFStartup failed")?;

            let requested_hevc = codec == VideoCodec::Hevc;

            // 1. Try hardware MFT (AMD VCN / NVENC / QuickSync) for requested codec.
            let mut setup = try_create_encoder_mft(
                device,
                enc_w,
                enc_h,
                enc_fps,
                enc_bitrate,
                requested_hevc,
                true,
            );

            // 2. If HEVC hardware MFT failed, try H.264 hardware MFT before falling back to SW.
            let mut actual_hevc = requested_hevc;
            if setup.is_err() && requested_hevc {
                warn!("HEVC hardware encoder unavailable ({}); trying H.264 hardware encoder", setup.as_ref().err().unwrap());
                actual_hevc = false;
                setup = try_create_encoder_mft(
                    device,
                    enc_w,
                    enc_h,
                    enc_fps,
                    enc_bitrate,
                    false,
                    true,
                );
            }

            // 3. Fall back cleanly to synchronous Microsoft Software H.264 encoder MFT.
            if let Err(hw_err) = setup {
                warn!("Hardware MF encoder unavailable ({hw_err:#}); falling back to Software H.264 encoder");
                actual_hevc = false;
                setup = try_create_encoder_mft(
                    device,
                    enc_w,
                    enc_h,
                    enc_fps,
                    enc_bitrate,
                    false,
                    false,
                );
            }

            let mft = setup.context("No usable Media Foundation H.264/HEVC encoder MFT found")?;
            info!(
                "Display encoder initialized: {} ({}x{}@{}fps, {:.1} Mbps, async={}, dxgi={})",
                mft.encoder_name,
                enc_w,
                enc_h,
                enc_fps,
                enc_bitrate as f32 / 1_000_000.0,
                mft.is_async,
                mft.use_dxgi_input
            );

            Ok(Self {
                device: device.clone(),
                context: context.clone(),
                converter: None,
                transform: Some(mft.transform),
                event_gen: mft.event_gen,
                dxgi_manager: mft.dxgi_manager,
                is_async: mft.is_async,
                use_dxgi_input: mft.use_dxgi_input,
                provides_samples: mft.provides_samples,
                output_buf_size: mft.output_buf_size,
                out_sample: None,
                out_buffer: None,
                cpu_nv12_scratch: Vec::new(),
                cached_param_sets: Vec::new(),
                pending_input_requests: 0,
                width: enc_w,
                height: enc_h,
                fps: enc_fps,
                is_hevc: actual_hevc,
                encoder_name: mft.encoder_name,
                com_owned,
            })
        }

        pub fn encoder_name(&self) -> &str {
            &self.encoder_name
        }

        pub fn is_hevc(&self) -> bool {
            self.is_hevc
        }

        pub fn width(&self) -> u32 {
            self.width
        }

        pub fn height(&self) -> u32 {
            self.height
        }

        /// Request the next encoded frame to be an IDR keyframe with inline parameter sets.
        pub fn force_keyframe(&self) {
            if let Some(transform) = &self.transform {
                unsafe {
                    if let Ok(codec_api) = transform.cast::<ICodecAPI>() {
                        let _ =
                            codec_api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                    }
                }
            }
        }

        /// Convert `bgra_tex` -> NV12 on GPU and encode it into zero or more Annex-B access units.
        pub fn encode_bgra_texture(
            &mut self,
            bgra_tex: &ID3D11Texture2D,
            timestamp_us: u64,
        ) -> Result<Vec<EncodedAccessUnit>> {
            unsafe { self.encode_bgra_inner(bgra_tex, timestamp_us) }
        }

        unsafe fn encode_bgra_inner(
            &mut self,
            bgra_tex: &ID3D11Texture2D,
            timestamp_us: u64,
        ) -> Result<Vec<EncodedAccessUnit>> {
            let mut src_desc = D3D11_TEXTURE2D_DESC::default();
            bgra_tex.GetDesc(&mut src_desc);
            let needs_converter = match &self.converter {
                Some(c) => c.src_w != src_desc.Width || c.src_h != src_desc.Height,
                None => true,
            };
            if needs_converter {
                self.converter = Some(VideoProcessorConverter::new(
                    &self.device,
                    &self.context,
                    src_desc.Width,
                    src_desc.Height,
                    self.width,
                    self.height,
                    self.fps,
                )?);
            }

            let conv = self.converter.as_mut().unwrap();
            let nv12_tex = conv.convert_bgra_to_nv12(bgra_tex)?.clone();

            let sample_duration_100ns = (10_000_000u64 / self.fps.max(1) as u64) as i64;
            let sample_time_100ns = (timestamp_us * 10) as i64;

            let in_sample = MFCreateSample().context("MFCreateSample failed")?;
            in_sample.SetSampleTime(sample_time_100ns)?;
            in_sample.SetSampleDuration(sample_duration_100ns)?;

            if self.use_dxgi_input {
                let dxgi_buf = MFCreateDXGISurfaceBuffer(
                    &ID3D11Texture2D::IID,
                    &nv12_tex,
                    0,
                    false,
                )
                .context("MFCreateDXGISurfaceBuffer failed")?;
                let mut max_len = 0u32;
                if let Ok(buf2d) = dxgi_buf.cast::<windows::Win32::Media::MediaFoundation::IMF2DBuffer>()
                {
                    if let Ok(len) = buf2d.GetContiguousLength() {
                        max_len = len;
                    }
                }
                if max_len > 0 {
                    let _ = dxgi_buf.SetCurrentLength(max_len);
                }
                in_sample.AddBuffer(&dxgi_buf)?;
            } else {
                conv.copy_nv12_to_cpu(&self.device, &self.context, &mut self.cpu_nv12_scratch)?;
                let needed = self.cpu_nv12_scratch.len() as u32;
                let mem_buf = MFCreateMemoryBuffer(needed)?;
                let mut ptr = std::ptr::null_mut();
                mem_buf.Lock(&mut ptr, None, None)?;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(
                        self.cpu_nv12_scratch.as_ptr(),
                        ptr,
                        self.cpu_nv12_scratch.len(),
                    );
                }
                mem_buf.Unlock()?;
                mem_buf.SetCurrentLength(needed)?;
                in_sample.AddBuffer(&mem_buf)?;
            }

            if self.is_async {
                self.encode_async_sample(&in_sample, timestamp_us)
            } else {
                self.encode_sync_sample(&in_sample, timestamp_us)
            }
        }

        unsafe fn encode_async_sample(
            &mut self,
            in_sample: &IMFSample,
            timestamp_us: u64,
        ) -> Result<Vec<EncodedAccessUnit>> {
            let transform = self
                .transform
                .as_ref()
                .context("encoder transform released")?
                .clone();
            let event_gen = self
                .event_gen
                .as_ref()
                .context("async encoder missing IMFMediaEventGenerator")?
                .clone();

            let mut out_units = Vec::new();

            // Wait until the hardware MFT requests input, draining any ready outputs along the way.
            let mut spins = 0u32;
            while self.pending_input_requests == 0 && spins < 32 {
                spins += 1;
                match event_gen.GetEvent(windows::Win32::Media::MediaFoundation::MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) {
                    Ok(ev) => {
                        let ev_type = ev.GetType().unwrap_or(0);
                        if ev_type == METransformNeedInput.0 as u32 {
                            self.pending_input_requests += 1;
                        } else if ev_type == METransformHaveOutput.0 as u32 {
                            if let Some(au) = self.pull_one_output(&transform, timestamp_us)? {
                                out_units.push(au);
                            }
                        }
                    }
                    Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                    Err(e) => return Err(e).context("async encoder GetEvent failed"),
                }
            }

            if self.pending_input_requests == 0 {
                return Ok(out_units);
            }

            self.pending_input_requests -= 1;
            transform
                .ProcessInput(0, in_sample, 0)
                .context("async IMFTransform::ProcessInput failed")?;

            // Drain events until we receive an output frame (or the MFT immediately asks for another input).
            for _ in 0..16 {
                let flags = if out_units.is_empty() {
                    windows::Win32::Media::MediaFoundation::MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)
                } else {
                    MF_EVENT_FLAG_NO_WAIT
                };
                match event_gen.GetEvent(flags) {
                    Ok(ev) => {
                        let ev_type = ev.GetType().unwrap_or(0);
                        if ev_type == METransformHaveOutput.0 as u32 {
                            if let Some(au) = self.pull_one_output(&transform, timestamp_us)? {
                                out_units.push(au);
                            }
                        } else if ev_type == METransformNeedInput.0 as u32 {
                            self.pending_input_requests += 1;
                            if !out_units.is_empty() {
                                break;
                            }
                            // Encoder wants one more frame before emitting (e.g. startup priming).
                            break;
                        }
                    }
                    Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => break,
                    Err(e) => return Err(e).context("async encoder post-input GetEvent failed"),
                }
            }

            Ok(out_units)
        }

        unsafe fn encode_sync_sample(
            &mut self,
            in_sample: &IMFSample,
            timestamp_us: u64,
        ) -> Result<Vec<EncodedAccessUnit>> {
            let transform = self
                .transform
                .as_ref()
                .context("encoder transform released")?
                .clone();

            transform
                .ProcessInput(0, in_sample, 0)
                .context("sync IMFTransform::ProcessInput failed")?;

            let mut out_units = Vec::new();
            for _ in 0..8 {
                match self.pull_one_output(&transform, timestamp_us) {
                    Ok(Some(au)) => out_units.push(au),
                    Ok(None) => break,
                    Err(err) => return Err(err),
                }
            }
            Ok(out_units)
        }

        unsafe fn ensure_output_sample(&mut self) -> Result<IMFSample> {
            let needed = self.output_buf_size.max(512 * 1024);
            if self.out_sample.is_none() || self.out_buffer.is_none() {
                let sample = MFCreateSample()?;
                let buffer = MFCreateMemoryBuffer(needed)?;
                sample.AddBuffer(&buffer)?;
                self.out_sample = Some(sample.clone());
                self.out_buffer = Some(buffer);
                return Ok(sample);
            }
            if let Some(buf) = &self.out_buffer {
                let _ = buf.SetCurrentLength(0);
            }
            Ok(self.out_sample.as_ref().unwrap().clone())
        }

        unsafe fn pull_one_output(
            &mut self,
            transform: &IMFTransform,
            fallback_ts_us: u64,
        ) -> Result<Option<EncodedAccessUnit>> {
            let mut provided_opt: Option<IMFSample> = None;
            let mut out_bufs = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: std::mem::ManuallyDrop::new(None),
                dwStatus: 0,
                pEvents: std::mem::ManuallyDrop::new(None),
            }];
            if !self.provides_samples {
                let s = self.ensure_output_sample()?;
                provided_opt = Some(s.clone());
                out_bufs[0].pSample = std::mem::ManuallyDrop::new(Some(s));
            }

            let mut status = 0u32;
            let res = transform.ProcessOutput(0, &mut out_bufs, &mut status);
            let produced = std::mem::ManuallyDrop::take(&mut out_bufs[0].pSample).or(provided_opt);
            let _ = std::mem::ManuallyDrop::take(&mut out_bufs[0].pEvents);

            match res {
                Ok(()) => {
                    let Some(sample) = produced else {
                        return Ok(None);
                    };
                    let clean_point = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                    let ts_us = sample
                        .GetSampleTime()
                        .ok()
                        .filter(|&t| t >= 0)
                        .map(|t| (t as u64) / 10)
                        .unwrap_or(fallback_ts_us);

                    let contig = sample
                        .ConvertToContiguousBuffer()
                        .context("ConvertToContiguousBuffer on encoded output failed")?;
                    let mut ptr = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    contig.Lock(&mut ptr, None, Some(&mut cur_len))?;
                    let mut data = Vec::new();
                    if !ptr.is_null() && cur_len > 0 {
                        data.extend_from_slice(std::slice::from_raw_parts(ptr, cur_len as usize));
                    }
                    let _ = contig.Unlock();

                    if data.is_empty() {
                        return Ok(None);
                    }
                    let is_keyframe = normalize_keyframe_annex_b(
                        &mut self.cached_param_sets,
                        &mut data,
                        self.is_hevc,
                        clean_point,
                    );
                    Ok(Some(EncodedAccessUnit {
                        data,
                        is_keyframe,
                        is_hevc: self.is_hevc,
                        timestamp_us: ts_us,
                    }))
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => Ok(None),
                Err(e) => Err(e).context("IMFTransform::ProcessOutput failed"),
            }
        }
    }

    impl Drop for MfDisplayEncoder {
        fn drop(&mut self) {
            unsafe {
                if let Some(t) = self.transform.take() {
                    let _ = t.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                    drop(t);
                }
                self.event_gen = None;
                self.out_sample = None;
                self.out_buffer = None;
                self.converter = None;
                self.dxgi_manager = None;
                let _ = MFShutdown();
                if self.com_owned {
                    CoUninitialize();
                }
            }
        }
    }

    struct ActivatedEncoder {
        transform: IMFTransform,
        event_gen: Option<IMFMediaEventGenerator>,
        dxgi_manager: Option<IMFDXGIDeviceManager>,
        is_async: bool,
        use_dxgi_input: bool,
        provides_samples: bool,
        output_buf_size: u32,
        encoder_name: String,
    }

    unsafe fn read_friendly_name(act: &IMFActivate) -> Option<String> {
        let len = act.GetStringLength(&MFT_FRIENDLY_NAME_Attribute).ok()? as usize;
        if len == 0 || len > 256 {
            return None;
        }
        let mut buf = vec![0u16; len + 1];
        act.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, None)
            .ok()?;
        let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..nul]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    fn format_encoder_label(raw_name: Option<&str>, is_hw: bool, is_hevc: bool) -> String {
        let codec_tag = if is_hevc { "HEVC" } else { "H.264" };
        if !is_hw {
            return format!("SW {codec_tag}");
        }
        if let Some(name) = raw_name {
            let lower = name.to_ascii_lowercase();
            if lower.contains("amd") || lower.contains("amf") || lower.contains("vcn") {
                return format!("HW VCN {codec_tag}");
            }
            if lower.contains("nvidia") || lower.contains("nvenc") {
                return format!("HW NVENC {codec_tag}");
            }
            if lower.contains("intel") || lower.contains("qsv") {
                return format!("HW QSV {codec_tag}");
            }
        }
        format!("HW {codec_tag}")
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn try_create_encoder_mft(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        is_hevc: bool,
        prefer_hardware: bool,
    ) -> Result<ActivatedEncoder> {
        let subtype: GUID = if is_hevc {
            MFVideoFormat_HEVC
        } else {
            MFVideoFormat_H264
        };
        let in_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let out_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: subtype,
        };
        let flags = if prefer_hardware {
            MFT_ENUM_FLAG_HARDWARE
                | MFT_ENUM_FLAG_ASYNCMFT
                | MFT_ENUM_FLAG_SYNCMFT
                | MFT_ENUM_FLAG_SORTANDFILTER
        } else {
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER
        };

        let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            Some(&in_info),
            Some(&out_info),
            &mut activates,
            &mut count,
        )
        .context("MFTEnumEx(VIDEO_ENCODER) failed")?;

        if activates.is_null() || count == 0 {
            if !activates.is_null() {
                CoTaskMemFree(Some(activates as *const c_void));
            }
            bail!("MFTEnumEx returned 0 encoder MFTs");
        }

        let mut result: Option<ActivatedEncoder> = None;
        let slice = std::slice::from_raw_parts(activates, count as usize);
        for item in slice {
            let Some(act) = item else { continue };
            let friendly = read_friendly_name(act);
            let is_sw_name = friendly
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().contains("microsoft"));
            if prefer_hardware && is_sw_name {
                // Skip software MFTs during the hardware pass so we only pick true GPU encoders here.
                continue;
            }
            let Ok(transform) = act.ActivateObject::<IMFTransform>() else {
                continue;
            };
            match configure_encoder_mft(
                &transform,
                device,
                width,
                height,
                fps,
                bitrate_bps,
                is_hevc,
                prefer_hardware,
                friendly.as_deref(),
            ) {
                Ok(configured) => {
                    result = Some(configured);
                    break;
                }
                Err(err) => {
                    warn!(
                        "Skipping encoder MFT {:?}: {err:#}",
                        friendly.as_deref().unwrap_or("<unnamed>")
                    );
                }
            }
        }

        for item in std::slice::from_raw_parts_mut(activates, count as usize) {
            drop(item.take());
        }
        CoTaskMemFree(Some(activates as *const c_void));

        result.context("No activatable encoder MFT accepted configuration")
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn configure_encoder_mft(
        transform: &IMFTransform,
        device: &ID3D11Device,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        is_hevc: bool,
        is_hardware: bool,
        friendly_name: Option<&str>,
    ) -> Result<ActivatedEncoder> {
        let mut is_async = false;
        if let Ok(attrs) = transform.GetAttributes() {
            if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                attrs
                    .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                    .context("Failed to unlock async MFT")?;
                is_async = true;
            }
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            let _ = attrs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
        }

        let mut dxgi_manager: Option<IMFDXGIDeviceManager> = None;
        let mut use_dxgi_input = false;
        if is_hardware {
            let mut reset_token = 0u32;
            let mut mgr_opt: Option<IMFDXGIDeviceManager> = None;
            if MFCreateDXGIDeviceManager(&mut reset_token, &mut mgr_opt).is_ok() {
                if let Some(mgr) = mgr_opt {
                    if mgr.ResetDevice(device, reset_token).is_ok()
                        && transform
                            .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, mgr.as_raw() as usize)
                            .is_ok()
                    {
                        dxgi_manager = Some(mgr);
                        use_dxgi_input = true;
                    }
                }
            }
        }

        // Configure low-latency ICodecAPI properties before media types where supported.
        apply_low_latency_codec_api(transform, fps, bitrate_bps);

        let subtype = if is_hevc {
            MFVideoFormat_HEVC
        } else {
            MFVideoFormat_H264
        };

        // Media Foundation encoders require SetOutputType BEFORE SetInputType.
        let out_type = MFCreateMediaType()?;
        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        out_type.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
        out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))?;
        out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))?;
        out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
        if !is_hevc {
            let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main.0 as u32);
        }
        transform
            .SetOutputType(0, &out_type, 0)
            .context("Encoder SetOutputType failed")?;

        let in_type = MFCreateMediaType()?;
        in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u32_pair(width, height))?;
        in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u32_pair(fps, 1))?;
        in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u32_pair(1, 1))?;
        transform
            .SetInputType(0, &in_type, 0)
            .context("Encoder SetInputType(NV12) failed")?;

        // Re-apply low-latency ICodecAPI after SetInputType (some HW MFTs ignore pre-negotiation values).
        apply_low_latency_codec_api(transform, fps, bitrate_bps);

        let out_info = transform
            .GetOutputStreamInfo(0)
            .context("Encoder GetOutputStreamInfo failed")?;
        let provides_samples =
            (out_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
        let output_buf_size = out_info.cbSize.max(1024 * 1024);

        let event_gen = if is_async {
            Some(
                transform
                    .cast::<IMFMediaEventGenerator>()
                    .context("Async MFT missing IMFMediaEventGenerator")?,
            )
        } else {
            None
        };

        let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
        let _ = transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);

        Ok(ActivatedEncoder {
            transform: transform.clone(),
            event_gen,
            dxgi_manager,
            is_async,
            use_dxgi_input,
            provides_samples,
            output_buf_size,
            encoder_name: format_encoder_label(friendly_name, is_hardware, is_hevc),
        })
    }

    unsafe fn apply_low_latency_codec_api(transform: &IMFTransform, fps: u32, bitrate_bps: u32) {
        if let Ok(codec_api) = transform.cast::<ICodecAPI>() {
            let _ = codec_api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            if codec_api
                .SetValue(
                    &CODECAPI_AVEncCommonRateControlMode,
                    &VARIANT::from(eAVEncCommonRateControlMode_LowDelayVBR.0 as u32),
                )
                .is_err()
            {
                let _ = codec_api.SetValue(
                    &CODECAPI_AVEncCommonRateControlMode,
                    &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
                );
            }
            let _ = codec_api.SetValue(
                &CODECAPI_AVEncCommonMeanBitRate,
                &VARIANT::from(bitrate_bps),
            );
            let _ = codec_api.SetValue(
                &CODECAPI_AVEncMPVDefaultBPictureCount,
                &VARIANT::from(0u32),
            );
            let _ = codec_api.SetValue(
                &CODECAPI_AVEncMPVGOPSize,
                &VARIANT::from(fps.saturating_mul(2)),
            );
        }
    }
}

#[cfg(windows)]
pub use win32::MfDisplayEncoder;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annex_b_h264_parameter_set_extraction_and_idr_prepending() {
        let mut cache = Vec::new();
        // Frame 1: SPS (0x67) + PPS (0x68) + IDR (0x65)
        let mut au1 = vec![
            0x00, 0x00, 0x00, 0x01, 0x67, 0x4D, 0x00, 0x2A,
            0x00, 0x00, 0x00, 0x01, 0x68, 0xEE, 0x3C, 0x80,
            0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x21,
        ];
        let is_kf1 = normalize_keyframe_annex_b(&mut cache, &mut au1, false, false);
        assert!(is_kf1);
        assert_eq!(
            cache,
            vec![
                0x00, 0x00, 0x00, 0x01, 0x67, 0x4D, 0x00, 0x2A,
                0x00, 0x00, 0x00, 0x01, 0x68, 0xEE, 0x3C, 0x80,
            ]
        );
        // Should not duplicate SPS/PPS when already present.
        assert_eq!(au1.len(), 24);

        // Frame 2: P-frame (0x41) -> not keyframe, unchanged
        let mut au2 = vec![0x00, 0x00, 0x00, 0x01, 0x41, 0x9A, 0x22];
        assert!(!normalize_keyframe_annex_b(&mut cache, &mut au2, false, false));
        assert_eq!(au2, vec![0x00, 0x00, 0x00, 0x01, 0x41, 0x9A, 0x22]);

        // Frame 3: Bare IDR without SPS/PPS -> cached SPS/PPS prepended inline!
        let mut au3 = vec![0x00, 0x00, 0x00, 0x01, 0x65, 0xAA, 0xBB];
        assert!(normalize_keyframe_annex_b(&mut cache, &mut au3, false, false));
        assert!(au3.starts_with(&cache));
        assert!(au3.ends_with(&[0x00, 0x00, 0x00, 0x01, 0x65, 0xAA, 0xBB]));
    }

    #[test]
    fn annex_b_hevc_vps_sps_pps_extraction_and_idr_prepending() {
        let mut cache = Vec::new();
        // HEVC NAL header byte: (nal_type << 1): VPS=32 (0x40), SPS=33 (0x42), PPS=34 (0x44), IDR=19 (0x26)
        let mut au1 = vec![
            0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0xAA,
            0x00, 0x00, 0x00, 0x01, 0x42, 0x01, 0xBB,
            0x00, 0x00, 0x00, 0x01, 0x44, 0x01, 0xCC,
            0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xDD,
        ];
        assert!(normalize_keyframe_annex_b(&mut cache, &mut au1, true, false));
        assert_eq!(cache.len(), 21);

        let mut bare_idr = vec![0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xEE];
        assert!(normalize_keyframe_annex_b(&mut cache, &mut bare_idr, true, false));
        assert!(bare_idr.starts_with(&cache));
        assert_eq!(bare_idr.len(), 28);
    }
}
