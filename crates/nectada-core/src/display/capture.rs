//! DXGI Desktop Duplication (`IDXGIOutputDuplication`) capture with hardware D3D11
//! GPU texture output and low-overhead sub-rectangle software cursor compositing.

/// Desktop bounding rectangle in Windows virtual desktop pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

#[cfg(windows)]
mod win32 {
    use anyhow::{Context, Result};
    use tracing::info;
    use windows::core::Interface;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ,
        D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
        IDXGIResource, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_INVALID_CALL, DXGI_ERROR_NOT_FOUND,
        DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_POINTER_SHAPE_INFO,
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR,
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
    };

    use super::MonitorRect;
    use crate::transport::now_micros;

    /// Outcome of a single [`DxgiDesktopDuplicator::acquire_frame`] poll.
    pub enum CaptureOutcome {
        Timeout,
        Frame {
            texture: ID3D11Texture2D,
            rect: MonitorRect,
            timestamp_us: u64,
        },
        AccessLost,
    }

    struct CursorState {
        visible: bool,
        x: i32,
        y: i32,
        shape_info: DXGI_OUTDUPL_POINTER_SHAPE_INFO,
        shape_bytes: Vec<u8>,
    }

    impl Default for CursorState {
        fn default() -> Self {
            Self {
                visible: false,
                x: 0,
                y: 0,
                shape_info: DXGI_OUTDUPL_POINTER_SHAPE_INFO::default(),
                shape_bytes: Vec::new(),
            }
        }
    }

    struct ReleaseFrameGuard(IDXGIOutputDuplication);

    impl Drop for ReleaseFrameGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.ReleaseFrame();
            }
        }
    }

    /// Hardware D3D11 DXGI Desktop Duplication capturer targeting a specific monitor (or primary fallback).
    pub struct DxgiDesktopDuplicator {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        rect: MonitorRect,
        device_name: String,
        bgra_copy: Option<(u32, u32, DXGI_FORMAT, ID3D11Texture2D)>,
        cursor_staging: Option<(u32, u32, ID3D11Texture2D)>,
        cursor_scratch: Vec<u8>,
        cursor: CursorState,
        has_frame: bool,
    }

    // SAFETY: Accessed exclusively from a single capture thread (`&mut self`).
    unsafe impl Send for DxgiDesktopDuplicator {}

    impl DxgiDesktopDuplicator {
        pub fn new(target_device_name: Option<&str>) -> Result<Self> {
            unsafe { Self::create_inner(target_device_name) }
        }

        unsafe fn create_inner(target_device_name: Option<&str>) -> Result<Self> {
            let factory: IDXGIFactory1 =
                CreateDXGIFactory1().context("CreateDXGIFactory1 failed")?;

            let mut matched: Option<(IDXGIAdapter1, IDXGIOutput1, MonitorRect, String)> = None;
            let mut primary_fallback: Option<(IDXGIAdapter1, IDXGIOutput1, MonitorRect, String)> =
                None;
            let mut first_fallback: Option<(IDXGIAdapter1, IDXGIOutput1, MonitorRect, String)> =
                None;

            let mut adapter_idx = 0u32;
            loop {
                let adapter = match factory.EnumAdapters1(adapter_idx) {
                    Ok(a) => a,
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    Err(e) => return Err(e).context("EnumAdapters1 failed"),
                };
                let mut out_idx = 0u32;
                loop {
                    let output = match adapter.EnumOutputs(out_idx) {
                        Ok(o) => o,
                        Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                        Err(_) => break,
                    };
                    if let Ok(desc) = output.GetDesc() {
                        if desc.AttachedToDesktop.as_bool() {
                            let nul = desc
                                .DeviceName
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(desc.DeviceName.len());
                            let name = String::from_utf16_lossy(&desc.DeviceName[..nul])
                                .trim()
                                .to_string();
                            let rc = desc.DesktopCoordinates;
                            let rect = MonitorRect {
                                left: rc.left,
                                top: rc.top,
                                width: (rc.right - rc.left).max(1),
                                height: (rc.bottom - rc.top).max(1),
                            };
                            if let Ok(output1) = output.cast::<IDXGIOutput1>() {
                                if target_device_name.is_some_and(|t| t.eq_ignore_ascii_case(&name))
                                {
                                    matched = Some((adapter.clone(), output1, rect, name));
                                    break;
                                }
                                if primary_fallback.is_none() && rect.left == 0 && rect.top == 0 {
                                    primary_fallback =
                                        Some((adapter.clone(), output1.clone(), rect, name.clone()));
                                }
                                if first_fallback.is_none() {
                                    first_fallback = Some((adapter.clone(), output1, rect, name));
                                }
                            }
                        }
                    }
                    out_idx += 1;
                }
                if matched.is_some() {
                    break;
                }
                adapter_idx += 1;
            }

            let (adapter, output1, rect, device_name) = matched
                .or(primary_fallback)
                .or(first_fallback)
                .context("No active DXGI desktop output found for Desktop Duplication")?;

            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("D3D11CreateDevice on DXGI output adapter failed")?;

            let device = device.context("D3D11CreateDevice returned null device")?;
            let context = context.context("D3D11CreateDevice returned null context")?;
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            } else if let Ok(mt) = context.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }

            let duplication = output1
                .DuplicateOutput(&device)
                .with_context(|| format!("IDXGIOutput1::DuplicateOutput failed on {device_name}"))?;

            info!(
                "DXGI Desktop Duplication opened on {device_name} ({}x{} at {},{})",
                rect.width, rect.height, rect.left, rect.top
            );

            Ok(Self {
                device,
                context,
                duplication,
                rect,
                device_name,
                bgra_copy: None,
                cursor_staging: None,
                cursor_scratch: Vec::new(),
                cursor: CursorState::default(),
                has_frame: false,
            })
        }

        pub fn device(&self) -> &ID3D11Device {
            &self.device
        }

        pub fn context(&self) -> &ID3D11DeviceContext {
            &self.context
        }

        pub fn rect(&self) -> MonitorRect {
            self.rect
        }

        pub fn device_name(&self) -> &str {
            &self.device_name
        }

        /// Returns a cloned handle to the most recently captured desktop BGRA texture on GPU
        /// (including cursor compositing if active) so static desktops can emit an immediate
        /// IDR keyframe on demand even when `acquire_frame` times out with no screen changes.
        pub fn last_frame_texture(&self) -> Option<ID3D11Texture2D> {
            if !self.has_frame {
                return None;
            }
            self.bgra_copy.as_ref().map(|(_, _, _, tex)| tex.clone())
        }

        /// Acquire the next desktop frame within `timeout_ms`, compositing the software cursor
        /// if visible onto a reusable GPU BGRA texture.
        pub fn acquire_frame(&mut self, timeout_ms: u32) -> Result<CaptureOutcome> {
            unsafe { self.acquire_frame_inner(timeout_ms) }
        }

        unsafe fn acquire_frame_inner(&mut self, timeout_ms: u32) -> Result<CaptureOutcome> {
            let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            let hr = self
                .duplication
                .AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource);

            match hr {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    return Ok(CaptureOutcome::Timeout);
                }
                Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST || e.code() == DXGI_ERROR_INVALID_CALL => {
                    return Ok(CaptureOutcome::AccessLost);
                }
                Err(e) => {
                    return Err(e).context("IDXGIOutputDuplication::AcquireNextFrame failed");
                }
            }

            let _release_guard = ReleaseFrameGuard(self.duplication.clone());

            // Update pointer position and shape if DWM delivered pointer changes.
            if frame_info.LastMouseUpdateTime != 0 {
                self.cursor.visible = frame_info.PointerPosition.Visible.as_bool();
                self.cursor.x = frame_info.PointerPosition.Position.x;
                self.cursor.y = frame_info.PointerPosition.Position.y;
            }
            if frame_info.PointerShapeBufferSize > 0 {
                let needed = frame_info.PointerShapeBufferSize as usize;
                if self.cursor.shape_bytes.len() < needed {
                    self.cursor.shape_bytes.resize(needed, 0);
                }
                let mut required = 0u32;
                let mut shape_info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
                if self
                    .duplication
                    .GetFramePointerShape(
                        needed as u32,
                        self.cursor.shape_bytes.as_mut_ptr() as *mut _,
                        &mut required,
                        &mut shape_info,
                    )
                    .is_ok()
                {
                    self.cursor.shape_bytes.truncate(required as usize);
                    self.cursor.shape_info = shape_info;
                }
            }

            let desktop_updated = frame_info.LastPresentTime != 0 || !self.has_frame;
            if desktop_updated {
                let res = resource.context("AcquireNextFrame succeeded with null resource")?;
                let src_tex: ID3D11Texture2D = res
                    .cast()
                    .context("Failed to cast DXGI desktop resource to ID3D11Texture2D")?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                src_tex.GetDesc(&mut desc);
                let dst_tex = self.ensure_bgra_copy(desc.Width, desc.Height, desc.Format)?.clone();
                self.context.CopyResource(&dst_tex, &src_tex);
                self.has_frame = true;
            }

            drop(_release_guard);

            let Some((tex_w, tex_h, _, ref copy_tex)) = self.bgra_copy else {
                return Ok(CaptureOutcome::Timeout);
            };
            let copy_tex = copy_tex.clone();

            // Composite hardware cursor onto a clean scratch copy? Wait: if we composite directly
            // onto `bgra_copy` and the next frame is cursor-only (desktop_updated == false), we would
            // leave ghost trails! Instead, keep `bgra_copy` clean and composite onto an output
            // texture ONLY when cursor is visible, OR keep a second GPU texture for composited output!
            // Wait: a single VRAM CopyResource on a 1080p texture takes ~0.04 ms on RX 7600,
            // so keeping `bgra_copy` pristine when cursor is visible guarantees zero cursor trails!
            if self.cursor.visible && !self.cursor.shape_bytes.is_empty() {
                if let Ok(composited) = self.composite_cursor_copy(&copy_tex, tex_w, tex_h) {
                    return Ok(CaptureOutcome::Frame {
                        texture: composited,
                        rect: self.rect,
                        timestamp_us: now_micros(),
                    });
                }
            }

            Ok(CaptureOutcome::Frame {
                texture: copy_tex,
                rect: self.rect,
                timestamp_us: now_micros(),
            })
        }

        unsafe fn ensure_bgra_copy(
            &mut self,
            width: u32,
            height: u32,
            format: DXGI_FORMAT,
        ) -> Result<&ID3D11Texture2D> {
            let needs_create = match &self.bgra_copy {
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
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut tex: Option<ID3D11Texture2D> = None;
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut tex))
                    .context("CreateTexture2D(bgra_copy) failed")?;
                let tex = tex.context("CreateTexture2D returned null bgra_copy")?;
                self.bgra_copy = Some((width, height, format, tex));
            }
            Ok(&self.bgra_copy.as_ref().unwrap().3)
        }

        unsafe fn ensure_cursor_staging(&mut self, w: u32, h: u32) -> Result<ID3D11Texture2D> {
            let alloc_w = w.max(64);
            let alloc_h = h.max(64);
            let needs_create = match &self.cursor_staging {
                Some((sw, sh, _)) => *sw < alloc_w || *sh < alloc_h,
                None => true,
            };
            if needs_create {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: alloc_w,
                    Height: alloc_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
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
                    .context("CreateTexture2D(cursor_staging) failed")?;
                let tex = tex.context("CreateTexture2D returned null cursor_staging")?;
                self.cursor_staging = Some((alloc_w, alloc_h, tex));
            }
            Ok(self.cursor_staging.as_ref().unwrap().2.clone())
        }

        unsafe fn composite_cursor_copy(
            &mut self,
            clean_src: &ID3D11Texture2D,
            tex_w: u32,
            tex_h: u32,
        ) -> Result<ID3D11Texture2D> {
            let info = self.cursor.shape_info;
            let shape_type = info.Type;
            let cur_w = info.Width as i32;
            let cur_h = if shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32 {
                (info.Height / 2) as i32
            } else {
                info.Height as i32
            };
            if cur_w <= 0 || cur_h <= 0 || tex_w == 0 || tex_h == 0 {
                return Ok(clean_src.clone());
            }

            let dst_x0 = self.cursor.x.max(0);
            let dst_y0 = self.cursor.y.max(0);
            let dst_x1 = self.cursor.x.saturating_add(cur_w).min(tex_w as i32);
            let dst_y1 = self.cursor.y.saturating_add(cur_h).min(tex_h as i32);
            if dst_x1 <= dst_x0 || dst_y1 <= dst_y0 {
                return Ok(clean_src.clone());
            }

            let rw = (dst_x1 - dst_x0) as u32;
            let rh = (dst_y1 - dst_y0) as u32;

            // Create/copy into a clean GPU output texture so `bgra_copy` never accumulates trails.
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            clean_src.GetDesc(&mut desc);
            let mut out_tex: Option<ID3D11Texture2D> = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut out_tex))
                .context("CreateTexture2D(cursor_out) failed")?;
            let out_tex = out_tex.context("CreateTexture2D returned null cursor_out")?;
            self.context.CopyResource(&out_tex, clean_src);

            let staging = self.ensure_cursor_staging(rw, rh)?;
            let src_box = D3D11_BOX {
                left: dst_x0 as u32,
                top: dst_y0 as u32,
                front: 0,
                right: dst_x1 as u32,
                bottom: dst_y1 as u32,
                back: 1,
            };
            self.context
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, clean_src, 0, Some(&src_box));

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            if self
                .context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .is_err()
                || mapped.pData.is_null()
            {
                return Ok(out_tex);
            }

            let row_bytes = (rw as usize) * 4;
            let needed_scratch = row_bytes * (rh as usize);
            self.cursor_scratch.resize(needed_scratch, 0);
            let src_pitch = mapped.RowPitch as usize;
            let src_ptr = mapped.pData as *const u8;
            for row in 0..(rh as usize) {
                let s = std::slice::from_raw_parts(src_ptr.add(row * src_pitch), row_bytes);
                let d = &mut self.cursor_scratch[row * row_bytes..(row + 1) * row_bytes];
                d.copy_from_slice(s);
            }
            self.context.Unmap(&staging, 0);

            let skip_x = (dst_x0 - self.cursor.x).max(0) as usize;
            let skip_y = (dst_y0 - self.cursor.y).max(0) as usize;
            let pitch = info.Pitch as usize;
            let shape = &self.cursor.shape_bytes;

            composite_cursor_pixels(
                &mut self.cursor_scratch,
                rw as usize,
                rh as usize,
                shape_type,
                shape,
                pitch,
                cur_h as usize,
                skip_x,
                skip_y,
            );

            self.context.UpdateSubresource(
                &out_tex,
                0,
                Some(&src_box),
                self.cursor_scratch.as_ptr() as *const _,
                row_bytes as u32,
                0,
            );

            Ok(out_tex)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composite_cursor_pixels(
        bgra_rect: &mut [u8],
        rw: usize,
        rh: usize,
        shape_type: u32,
        shape: &[u8],
        pitch: usize,
        mono_half_h: usize,
        skip_x: usize,
        skip_y: usize,
    ) {
        let color_type = DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 as u32;
        let masked_type = DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32;
        let mono_type = DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32;

        if shape_type == color_type {
            for row in 0..rh {
                let sy = row + skip_y;
                for col in 0..rw {
                    let sx = col + skip_x;
                    let src_off = sy.saturating_mul(pitch).saturating_add(sx.saturating_mul(4));
                    let dst_off = (row * rw + col) * 4;
                    if src_off + 4 > shape.len() || dst_off + 4 > bgra_rect.len() {
                        continue;
                    }
                    let sb = shape[src_off] as u32;
                    let sg = shape[src_off + 1] as u32;
                    let sr = shape[src_off + 2] as u32;
                    let sa = shape[src_off + 3] as u32;
                    if sa == 0 {
                        continue;
                    }
                    if sa == 255 {
                        bgra_rect[dst_off] = sb as u8;
                        bgra_rect[dst_off + 1] = sg as u8;
                        bgra_rect[dst_off + 2] = sr as u8;
                    } else {
                        let inv = 255 - sa;
                        bgra_rect[dst_off] =
                            ((sb * sa + bgra_rect[dst_off] as u32 * inv) / 255) as u8;
                        bgra_rect[dst_off + 1] =
                            ((sg * sa + bgra_rect[dst_off + 1] as u32 * inv) / 255) as u8;
                        bgra_rect[dst_off + 2] =
                            ((sr * sa + bgra_rect[dst_off + 2] as u32 * inv) / 255) as u8;
                    }
                }
            }
        } else if shape_type == masked_type {
            for row in 0..rh {
                let sy = row + skip_y;
                for col in 0..rw {
                    let sx = col + skip_x;
                    let src_off = sy.saturating_mul(pitch).saturating_add(sx.saturating_mul(4));
                    let dst_off = (row * rw + col) * 4;
                    if src_off + 4 > shape.len() || dst_off + 4 > bgra_rect.len() {
                        continue;
                    }
                    let mask = shape[src_off + 3];
                    if mask == 0 {
                        bgra_rect[dst_off] = shape[src_off];
                        bgra_rect[dst_off + 1] = shape[src_off + 1];
                        bgra_rect[dst_off + 2] = shape[src_off + 2];
                    } else {
                        bgra_rect[dst_off] ^= shape[src_off];
                        bgra_rect[dst_off + 1] ^= shape[src_off + 1];
                        bgra_rect[dst_off + 2] ^= shape[src_off + 2];
                    }
                }
            }
        } else if shape_type == mono_type {
            for row in 0..rh {
                let sy = row + skip_y;
                for col in 0..rw {
                    let sx = col + skip_x;
                    let and_off = sy.saturating_mul(pitch).saturating_add(sx / 8);
                    let xor_off = sy
                        .saturating_add(mono_half_h)
                        .saturating_mul(pitch)
                        .saturating_add(sx / 8);
                    let dst_off = (row * rw + col) * 4;
                    if and_off >= shape.len()
                        || xor_off >= shape.len()
                        || dst_off + 4 > bgra_rect.len()
                    {
                        continue;
                    }
                    let bit = 0x80u8 >> (sx & 7);
                    let and_mask = if (shape[and_off] & bit) != 0 { 0xFF } else { 0x00 };
                    let xor_mask = if (shape[xor_off] & bit) != 0 { 0xFF } else { 0x00 };
                    bgra_rect[dst_off] = (bgra_rect[dst_off] & and_mask) ^ xor_mask;
                    bgra_rect[dst_off + 1] = (bgra_rect[dst_off + 1] & and_mask) ^ xor_mask;
                    bgra_rect[dst_off + 2] = (bgra_rect[dst_off + 2] & and_mask) ^ xor_mask;
                }
            }
        }
    }
}

#[cfg(windows)]
pub use win32::{CaptureOutcome, DxgiDesktopDuplicator};
