//! Video sink trait, preview frame conversion, and base64 encoder.

use anyhow::Result;
use base64::{engine::general_purpose::STANDARD, Engine as _};

#[cfg(windows)]
pub mod mf_decoder;
pub mod shm;
#[cfg(windows)]
pub mod vcam_host;

/// Output abstraction for decoded NV12 video frames.
pub trait VideoSink: Send {
    fn write_nv12(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        timestamp_us: u64,
        nv12: &[u8],
    ) -> Result<u64>;

    /// Zero-copy slot write: acquires a destination slice of `payload_len` bytes, runs `writer`
    /// to populate tight NV12 bytes directly, and publishes atomically.
    ///
    /// Default implementation falls back to a temporary buffer for non-SHM sinks;
    /// `SharedMemoryVideoSink` overrides this to write straight into the mapped SHM slot.
    fn write_nv12_in_place(
        &mut self,
        width: u32,
        height: u32,
        stride: u32,
        timestamp_us: u64,
        payload_len: usize,
        writer: &mut dyn FnMut(&mut [u8]) -> Result<()>,
    ) -> Result<u64> {
        let mut buf = vec![0u8; payload_len];
        writer(&mut buf)?;
        self.write_nv12(width, height, stride, timestamp_us, &buf)
    }
}

/// Convert an NV12 frame (with explicit `uv_offset` to support macroblock-padded surfaces such as
/// 1920x1088 DXVA textures) into a downscaled RGBA preview buffer using fixed-point BT.601 integer
/// math, writing directly into a reusable `out` buffer to avoid per-frame allocations.
/// Returns `(dst_w, dst_h)` (or `(0, 0)` if `nv12` is undersized).
pub fn nv12_planes_to_downscaled_rgba_into(
    nv12: &[u8],
    src_w: u32,
    src_h: u32,
    src_stride: u32,
    uv_offset: usize,
    max_w: u32,
    max_h: u32,
    out: &mut Vec<u8>,
) -> (u32, u32) {
    let sw = src_w.max(2) as usize;
    let sh = src_h.max(2) as usize;
    let stride = (src_stride as usize).max(sw);
    let y_plane_bytes = stride * sh;
    let uv_rows = sh / 2;
    let uv_needed = uv_offset.saturating_add(stride.saturating_mul(uv_rows));
    if nv12.len() < y_plane_bytes || nv12.len() < uv_needed {
        out.clear();
        return (0, 0);
    }

    let scale_x = (sw as f32 / max_w.max(1) as f32).max(1.0);
    let scale_y = (sh as f32 / max_h.max(1) as f32).max(1.0);
    let scale = scale_x.max(scale_y);
    let dst_w = ((sw as f32 / scale).round() as usize).max(1);
    let dst_h = ((sh as f32 / scale).round() as usize).max(1);

    let needed = dst_w * dst_h * 4;
    out.resize(needed, 0);

    let uv_base = uv_offset;
    let max_uv_x = stride.saturating_sub(2);
    let max_uv_y = uv_rows.saturating_sub(1);

    // Precompute source X / UV-pair offsets once per frame instead of dividing per pixel.
    let mut x_map = Vec::with_capacity(dst_w);
    for dx in 0..dst_w {
        let sx = ((dx * sw) / dst_w).min(sw - 1);
        let uv_x = (sx & !1).min(max_uv_x);
        x_map.push((sx, uv_x));
    }

    // Q10 fixed-point BT.601 coefficients (1.402, 0.344136, 0.714136, 1.772 * 1024).
    for (dy, dst_row) in out.chunks_exact_mut(dst_w * 4).enumerate() {
        let sy = ((dy * sh) / dst_h).min(sh - 1);
        let y_row = sy * stride;
        let uv_row = uv_base + (sy >> 1).min(max_uv_y) * stride;
        let y_slice = &nv12[y_row..y_row + stride];
        let uv_slice = &nv12[uv_row..uv_row + stride];

        for (&(sx, uv_x), px) in x_map.iter().zip(dst_row.chunks_exact_mut(4)) {
            let y_q = ((y_slice[sx] as i32) << 10) + 512;
            let u = uv_slice[uv_x] as i32 - 128;
            let v = uv_slice[uv_x + 1] as i32 - 128;

            px[0] = ((y_q + 1436 * v) >> 10).clamp(0, 255) as u8;
            px[1] = ((y_q - 352 * u - 731 * v) >> 10).clamp(0, 255) as u8;
            px[2] = ((y_q + 1815 * u) >> 10).clamp(0, 255) as u8;
            px[3] = 255;
        }
    }

    (dst_w as u32, dst_h as u32)
}

/// Convert an NV12 frame into a downscaled RGBA preview buffer using fixed-point BT.601 integer
/// math, writing directly into a reusable `out` buffer to avoid per-frame allocations.
/// Returns `(dst_w, dst_h)` (or `(0, 0)` if `nv12` is undersized).
pub fn nv12_to_downscaled_rgba_into(
    nv12: &[u8],
    src_w: u32,
    src_h: u32,
    src_stride: u32,
    max_w: u32,
    max_h: u32,
    out: &mut Vec<u8>,
) -> (u32, u32) {
    let sw = src_w.max(2) as usize;
    let sh = src_h.max(2) as usize;
    let stride = (src_stride as usize).max(sw);
    nv12_planes_to_downscaled_rgba_into(
        nv12,
        src_w,
        src_h,
        src_stride,
        stride * sh,
        max_w,
        max_h,
        out,
    )
}

/// Convert an NV12 frame into a downscaled RGBA preview buffer suitable for Tauri viewfinder UI.
pub fn nv12_to_downscaled_rgba(
    nv12: &[u8],
    src_w: u32,
    src_h: u32,
    src_stride: u32,
    max_w: u32,
    max_h: u32,
) -> (u32, u32, Vec<u8>) {
    let mut rgba = Vec::new();
    let (dw, dh) =
        nv12_to_downscaled_rgba_into(nv12, src_w, src_h, src_stride, max_w, max_h, &mut rgba);
    (dw, dh, rgba)
}

/// RFC 4648 standard base64 encoder backed by the SIMD-optimized `base64` crate.
pub fn base64_encode(input: &[u8]) -> String {
    STANDARD.encode(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn nv12_downscale_produces_expected_rgba_dims() {
        let w = 64u32;
        let h = 36u32;
        let mut nv12 = vec![128u8; (w * h * 3 / 2) as usize];
        // Neutral mid-gray luma
        nv12[..(w * h) as usize].fill(100);
        let (dw, dh, rgba) = nv12_to_downscaled_rgba(&nv12, w, h, w, 32, 32);
        assert_eq!(dw, 32);
        assert_eq!(dh, 18);
        assert_eq!(rgba.len(), (dw * dh * 4) as usize);
        assert!((rgba[0] as i32 - 100).abs() <= 1);
        assert_eq!(rgba[3], 255);
    }

    #[test]
    fn nv12_downscale_into_reuses_buffer_and_handles_chroma() {
        let w = 32u32;
        let h = 18u32;
        let mut nv12 = vec![128u8; (w * h * 3 / 2) as usize];
        let y_len = (w * h) as usize;
        nv12[..y_len].fill(76);
        // Set U=85 (-43), V=255 (+127) -> pure red-ish
        for uv in nv12[y_len..].chunks_exact_mut(2) {
            uv[0] = 85;
            uv[1] = 255;
        }
        let mut buf = Vec::with_capacity(16 * 9 * 4);
        let ptr_before = buf.as_ptr();
        let (dw, dh) = nv12_to_downscaled_rgba_into(&nv12, w, h, w, 16, 16, &mut buf);
        assert_eq!((dw, dh), (16, 9));
        assert_eq!(buf.len(), 16 * 9 * 4);
        assert_eq!(buf.as_ptr(), ptr_before);
        assert!(buf[0] >= 250);
        assert!(buf[1] <= 5);
        assert!(buf[2] <= 5);
        assert_eq!(buf[3], 255);
    }
}
