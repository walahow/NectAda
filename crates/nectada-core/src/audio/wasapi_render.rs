//! Windows WASAPI low-latency shared-mode render sink targeting VB-Cable (`CABLE Input`)
//! or any selected playback device.

use std::ffi::c_void;

use anyhow::{Context, Result};
use nectada_proto::AUDIO_SAMPLE_RATE;
use tracing::{info, warn};
use windows::core::Interface;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient, IAudioClient3,
    IAudioRenderClient,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use super::wasapi_capture::{device_friendly_name, find_render_device, is_vbcable_name, list_render_devices};
use super::{AudioOutputSink, LinearResampler};

/// WASAPI event-driven render sink feeding incoming Android microphone PCM into VB-Cable
/// (supports 1ch, 2ch stereo, and multi-channel endpoints such as `CABLE In 16ch`).
pub struct WasapiRenderSink {
    name: String,
    audio_client: IAudioClient,
    render_client: IAudioRenderClient,
    event_handle: HANDLE,
    buffer_frames: u32,
    out_channels: usize,
    resampler: LinearResampler,
    com_owned: bool,
    stereo_buf: Vec<f32>,
    resampled_buf: Vec<f32>,
    scratch: Vec<f32>,
}

// SAFETY: Used exclusively behind `&mut self` on the dedicated mic render thread/actor.
unsafe impl Send for WasapiRenderSink {}

/// Validate and resolve a safe virtual microphone render sink ID.
///
/// Refuses to fall back to Windows' default playback device when VB-Cable is absent, and
/// refuses to open the same playback endpoint currently used by Speaker WASAPI loopback
/// (which would create an instant infinite howling feedback loop).
pub fn validate_mic_sink(
    device_id: Option<&str>,
    loopback_device_id: Option<&str>,
) -> Result<String> {
    let devices = list_render_devices().context("failed to enumerate Windows audio devices")?;
    let target_id = match device_id.filter(|s| !s.is_empty()) {
        Some(id) => id.to_string(),
        None => devices
            .iter()
            .find(|d| {
                (d.is_vbcable || is_vbcable_name(&d.name))
                    && d.name.to_ascii_lowercase().contains("16ch")
            })
            .or_else(|| {
                devices
                    .iter()
                    .find(|d| d.is_vbcable || is_vbcable_name(&d.name))
            })
            .map(|d| d.id.clone())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "VB-Cable not detected. Install VB-Cable (CABLE Input) so Phone Mic routes to a virtual mic instead of looping back into your speakers."
                )
            })?,
    };

    let effective_loopback_dev = match loopback_device_id.filter(|s| !s.is_empty()) {
        Some(id) => devices.iter().find(|d| d.id == id),
        None => devices.iter().find(|d| d.is_default),
    };
    let target_dev = devices.iter().find(|d| d.id == target_id);

    if let Some(lb) = effective_loopback_dev {
        if lb.id == target_id {
            anyhow::bail!(
                "Feedback loop blocked: Mic sink ('{}') is the same device as Speaker loopback. Set Windows taskbar output to '4 - 24G4' (or another non-VB-Cable speaker).",
                lb.name
            );
        }
        let lb_is_vb = lb.is_vbcable || is_vbcable_name(&lb.name);
        let target_is_vb = target_dev.map_or(false, |d| d.is_vbcable || is_vbcable_name(&d.name));
        if lb_is_vb && target_is_vb {
            anyhow::bail!(
                "Feedback loop blocked: Speaker loopback ('{}') and Mic sink ('{}') share the same internal VB-Cable bus! Change Windows taskbar output (or Speaker Loopback Source) to '4 - 24G4' so VB-Cable is dedicated to your Microphone.",
                lb.name,
                target_dev.map_or("VB-Cable", |d| d.name.as_str())
            );
        }
    }

    Ok(target_id)
}

impl WasapiRenderSink {
    /// Open the requested playback endpoint ID, or auto-pick the first VB-Cable (`CABLE Input`)
    /// device if `device_id` is `None`. Never falls back to the active speaker loopback endpoint.
    pub fn open(device_id: Option<&str>, loopback_device_id: Option<&str>) -> Result<Self> {
        let com_owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let resolved_id = validate_mic_sink(device_id, loopback_device_id);
        let result = match resolved_id {
            Ok(id) => unsafe { Self::init_inner(Some(&id), com_owned) },
            Err(err) => Err(err),
        };
        if result.is_err() && com_owned {
            unsafe { CoUninitialize() };
        }
        result
    }

    unsafe fn init_inner(device_id: Option<&str>, com_owned: bool) -> Result<Self> {
        let device = find_render_device(device_id)?;
        let name = device_friendly_name(&device);

        let audio_client: IAudioClient = match device.Activate::<IAudioClient3>(CLSCTX_ALL, None) {
            Ok(c3) => c3.cast()?,
            Err(_) => device
                .Activate::<IAudioClient>(CLSCTX_ALL, None)
                .context("IMMDevice::Activate(IAudioClient) failed for render sink")?,
        };

        // Query the endpoint's exact shared-mode mix format (Float32, any channel count including 16ch).
        let mix_fmt = audio_client
            .GetMixFormat()
            .with_context(|| format!("GetMixFormat failed on '{name}'"))?;
        let mix_wfx = std::ptr::read_unaligned(mix_fmt);
        let out_channels = (mix_wfx.nChannels as usize).max(1);
        let out_rate = mix_wfx.nSamplesPerSec.max(8_000);

        let hns_duration = 160_000i64; // 16 ms shared buffer for crackle-free VB-Cable feed
        let init_res = audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            hns_duration,
            0,
            mix_fmt,
            None,
        );
        CoTaskMemFree(Some(mix_fmt as *const c_void));
        init_res.with_context(|| format!("WASAPI render Initialize failed on '{name}'"))?;

        let event_handle =
            CreateEventW(None, false, false, None).context("CreateEventW failed for render sink")?;
        if let Err(err) = audio_client.SetEventHandle(event_handle) {
            let _ = CloseHandle(event_handle);
            return Err(err).context("SetEventHandle failed for render sink");
        }

        let buffer_frames = audio_client
            .GetBufferSize()
            .context("GetBufferSize failed for render sink")?;
        let render_client: IAudioRenderClient = audio_client
            .GetService()
            .context("GetService(IAudioRenderClient) failed")?;

        audio_client
            .Start()
            .context("IAudioClient::Start failed for render sink")?;

        let needs_resample = out_rate != AUDIO_SAMPLE_RATE;
        info!(
            "WASAPI render sink opened on '{name}' (buffer={buffer_frames} frames @ {out_rate} Hz f32, {out_channels} ch, direct={})",
            !needs_resample
        );
        Ok(Self {
            name,
            audio_client,
            render_client,
            event_handle,
            buffer_frames,
            out_channels,
            resampler: LinearResampler::new(AUDIO_SAMPLE_RATE, out_rate),
            com_owned,
            stereo_buf: if needs_resample {
                Vec::with_capacity(1024)
            } else {
                Vec::new()
            },
            resampled_buf: if needs_resample {
                Vec::with_capacity(1024)
            } else {
                Vec::new()
            },
            scratch: if needs_resample {
                Vec::with_capacity(1024 * out_channels)
            } else {
                Vec::new()
            },
        })
    }
}

/// Write interleaved `f32` PCM directly into a WASAPI shared-mode Float32 render buffer
/// with zero intermediate copies (duplicating mono to L/R and zeroing unused channels > 1).
#[inline]
fn write_direct_pcm(
    samples: &[f32],
    in_ch: usize,
    frame_offset: usize,
    to_write: usize,
    dst: &mut [f32],
    out_ch: usize,
) {
    if in_ch == 1 {
        let src = &samples[frame_offset..frame_offset + to_write];
        match out_ch {
            1 => dst.copy_from_slice(src),
            2 => {
                for (i, &s) in src.iter().enumerate() {
                    dst[i * 2] = s;
                    dst[i * 2 + 1] = s;
                }
            }
            _ => {
                for (i, &s) in src.iter().enumerate() {
                    let base = i * out_ch;
                    dst[base] = s;
                    dst[base + 1] = s;
                    dst[base + 2..base + out_ch].fill(0.0);
                }
            }
        }
    } else {
        match out_ch {
            1 => {
                for i in 0..to_write {
                    let sb = (frame_offset + i) * in_ch;
                    dst[i] = 0.5 * (samples[sb] + samples[sb + 1]);
                }
            }
            2 if in_ch == 2 => {
                dst.copy_from_slice(&samples[frame_offset * 2..(frame_offset + to_write) * 2]);
            }
            2 => {
                for i in 0..to_write {
                    let sb = (frame_offset + i) * in_ch;
                    dst[i * 2] = samples[sb];
                    dst[i * 2 + 1] = samples[sb + 1];
                }
            }
            _ => {
                for i in 0..to_write {
                    let sb = (frame_offset + i) * in_ch;
                    let base = i * out_ch;
                    dst[base] = samples[sb];
                    dst[base + 1] = samples[sb + 1];
                    dst[base + 2..base + out_ch].fill(0.0);
                }
            }
        }
    }
}

impl AudioOutputSink for WasapiRenderSink {
    fn name(&self) -> &str {
        &self.name
    }

    fn write_samples(&mut self, samples: &[f32], channels: u16) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let ch = channels.max(1) as usize;
        let in_frames = samples.len() / ch;
        if in_frames == 0 {
            return Ok(());
        }
        let out_ch = self.out_channels;

        // Zero-scratch fast path for native 48 kHz -> 48 kHz endpoints (standard VB-Cable setup).
        if self.resampler.in_rate() == self.resampler.out_rate() {
            let mut frame_offset = 0usize;
            while frame_offset < in_frames {
                let padding = unsafe { self.audio_client.GetCurrentPadding().unwrap_or(0) };
                let avail = self.buffer_frames.saturating_sub(padding) as usize;
                if avail == 0 {
                    let wait = unsafe { WaitForSingleObject(self.event_handle, 12) };
                    if wait != WAIT_OBJECT_0 {
                        warn!(
                            "WASAPI render sink '{}' stalled; dropping {} frames",
                            self.name,
                            in_frames - frame_offset
                        );
                        break;
                    }
                    continue;
                }
                let to_write = avail.min(in_frames - frame_offset);
                unsafe {
                    let dst_ptr = self
                        .render_client
                        .GetBuffer(to_write as u32)
                        .context("IAudioRenderClient::GetBuffer failed")?;
                    let dst_slice =
                        std::slice::from_raw_parts_mut(dst_ptr as *mut f32, to_write * out_ch);
                    write_direct_pcm(samples, ch, frame_offset, to_write, dst_slice, out_ch);
                    self.render_client
                        .ReleaseBuffer(to_write as u32, 0)
                        .context("IAudioRenderClient::ReleaseBuffer failed")?;
                }
                frame_offset += to_write;
            }
            return Ok(());
        }

        // Resampling fallback path for non-48 kHz endpoints (e.g. 44.1 kHz or 96 kHz).
        self.stereo_buf.clear();
        self.stereo_buf.reserve(in_frames * 2);

        if ch == 1 {
            for &s in &samples[..in_frames] {
                self.stereo_buf.push(s);
                self.stereo_buf.push(s);
            }
        } else {
            for f in 0..in_frames {
                let l = samples[f * ch];
                let r = samples[f * ch + 1];
                self.stereo_buf.push(l);
                self.stereo_buf.push(r);
            }
        }

        self.resampled_buf.clear();
        self.resampler
            .process_stereo(&self.stereo_buf, &mut self.resampled_buf);
        let out_frames = self.resampled_buf.len() / 2;
        if out_frames == 0 {
            return Ok(());
        }

        self.scratch.clear();
        self.scratch.reserve(out_frames * out_ch);
        match out_ch {
            1 => {
                for pair in self.resampled_buf.chunks_exact(2) {
                    self.scratch.push(0.5 * (pair[0] + pair[1]));
                }
            }
            2 => {
                self.scratch.extend_from_slice(&self.resampled_buf);
            }
            _ => {
                // Multi-channel endpoint (e.g. CABLE In 16ch): place L/R on channels 0 & 1, zero-pad rest.
                for pair in self.resampled_buf.chunks_exact(2) {
                    self.scratch.push(pair[0]);
                    self.scratch.push(pair[1]);
                    self.scratch
                        .resize(self.scratch.len() + (out_ch - 2), 0.0);
                }
            }
        }

        let mut frame_offset = 0usize;
        while frame_offset < out_frames {
            let padding = unsafe { self.audio_client.GetCurrentPadding().unwrap_or(0) };
            let avail = self.buffer_frames.saturating_sub(padding) as usize;
            if avail == 0 {
                let wait = unsafe { WaitForSingleObject(self.event_handle, 12) };
                if wait != WAIT_OBJECT_0 {
                    warn!(
                        "WASAPI render sink '{}' stalled; dropping {} frames",
                        self.name,
                        out_frames - frame_offset
                    );
                    break;
                }
                continue;
            }
            let to_write = avail.min(out_frames - frame_offset);
            unsafe {
                let dst_ptr = self
                    .render_client
                    .GetBuffer(to_write as u32)
                    .context("IAudioRenderClient::GetBuffer failed")?;
                let dst_slice = std::slice::from_raw_parts_mut(
                    dst_ptr as *mut f32,
                    to_write * out_ch,
                );
                let src = &self.scratch[frame_offset * out_ch..(frame_offset + to_write) * out_ch];
                dst_slice.copy_from_slice(src);
                self.render_client
                    .ReleaseBuffer(to_write as u32, 0)
                    .context("IAudioRenderClient::ReleaseBuffer failed")?;
            }
            frame_offset += to_write;
        }
        Ok(())
    }
}

impl Drop for WasapiRenderSink {
    fn drop(&mut self) {
        unsafe {
            let _ = self.audio_client.Stop();
            if !self.event_handle.is_invalid() {
                let _ = CloseHandle(self.event_handle);
            }
            if self.com_owned {
                CoUninitialize();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_direct_pcm_handles_mono_and_stereo_to_multichannel() {
        // Mono -> 16ch (pre-filled with sentinel 9.0 to ensure unused channels are zeroed)
        let mono = [0.25f32, -0.5, 0.75];
        let mut dst16 = vec![9.0f32; 2 * 16];
        write_direct_pcm(&mono, 1, 1, 2, &mut dst16, 16);
        assert_eq!(dst16[0], -0.5);
        assert_eq!(dst16[1], -0.5);
        assert!(dst16[2..16].iter().all(|&v| v == 0.0));
        assert_eq!(dst16[16], 0.75);
        assert_eq!(dst16[17], 0.75);
        assert!(dst16[18..32].iter().all(|&v| v == 0.0));

        // Stereo -> 16ch
        let stereo = [0.1f32, -0.2, 0.3, -0.4];
        let mut dst_s16 = vec![9.0f32; 2 * 16];
        write_direct_pcm(&stereo, 2, 0, 2, &mut dst_s16, 16);
        assert_eq!((dst_s16[0], dst_s16[1]), (0.1, -0.2));
        assert!(dst_s16[2..16].iter().all(|&v| v == 0.0));
        assert_eq!((dst_s16[16], dst_s16[17]), (0.3, -0.4));
        assert!(dst_s16[18..32].iter().all(|&v| v == 0.0));

        // Stereo -> mono downmix
        let mut dst1 = [0.0f32; 2];
        write_direct_pcm(&stereo, 2, 0, 2, &mut dst1, 1);
        assert!((dst1[0] - (-0.05)).abs() < 1e-6);
        assert!((dst1[1] - (-0.05)).abs() < 1e-6);

        // Stereo -> stereo direct copy
        let mut dst2 = [0.0f32; 4];
        write_direct_pcm(&stereo, 2, 0, 2, &mut dst2, 2);
        assert_eq!(dst2, stereo);
    }

    #[test]
    #[ignore = "requires live CABLE In 16ch VB-Cable endpoint"]
    fn live_render_sink_opens_cable_in_16ch() {
        let devices = list_render_devices().expect("list_render_devices");
        let dev16 = devices
            .iter()
            .find(|d| d.name.to_ascii_lowercase().contains("16ch"))
            .expect("CABLE In 16ch device not found");
        println!("Testing live render on '{}' (id={})", dev16.name, dev16.id);
        let mut sink =
            WasapiRenderSink::open(Some(&dev16.id), Some("non-matching-loopback"))
                .expect("WasapiRenderSink::open failed on CABLE In 16ch");
        assert!(sink.out_channels >= 1, "expected >= 1 output channel");
        let frame = vec![0.05f32; 192]; // 4 ms mono test tone
        sink.write_samples(&frame, 1)
            .expect("write_samples failed on CABLE In 16ch");
        println!(
            "Successfully wrote 192 mono frames into '{}' ({} ch)!",
            dev16.name, sink.out_channels
        );
    }
}
