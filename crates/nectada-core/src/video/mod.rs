//! Video sink trait, preview frame conversion, and base64 encoder.

use anyhow::Result;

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
    let sw = src_w.max(2) as usize;
    let sh = src_h.max(2) as usize;
    let stride = (src_stride as usize).max(sw);
    let y_plane_bytes = stride * sh;
    if nv12.len() < y_plane_bytes + stride * (sh / 2) {
        return (0, 0, Vec::new());
    }

    let scale_x = (sw as f32 / max_w.max(1) as f32).max(1.0);
    let scale_y = (sh as f32 / max_h.max(1) as f32).max(1.0);
    let scale = scale_x.max(scale_y);
    let dst_w = ((sw as f32 / scale).round() as usize).max(1);
    let dst_h = ((sh as f32 / scale).round() as usize).max(1);

    let mut rgba = Vec::with_capacity(dst_w * dst_h * 4);
    let uv_base = y_plane_bytes;

    for dy in 0..dst_h {
        let sy = ((dy * sh) / dst_h).min(sh - 1);
        let y_row = sy * stride;
        let uv_row = uv_base + (sy / 2) * stride;
        for dx in 0..dst_w {
            let sx = ((dx * sw) / dst_w).min(sw - 1);
            let y = nv12[y_row + sx] as f32;
            let uv_idx = uv_row + (sx & !1);
            let u = nv12[uv_idx] as f32 - 128.0;
            let v = nv12[uv_idx + 1] as f32 - 128.0;

            let r = (y + 1.402 * v).round().clamp(0.0, 255.0) as u8;
            let g = (y - 0.344_136 * u - 0.714_136 * v).round().clamp(0.0, 255.0) as u8;
            let b = (y + 1.772 * u).round().clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }

    (dst_w as u32, dst_h as u32, rgba)
}

/// Minimal dependency-free RFC 4648 standard base64 encoder.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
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
}
