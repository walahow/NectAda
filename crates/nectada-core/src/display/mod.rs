//! Extended Display (`DISPLAY`) subsystem: Parsec Virtual Display Driver controller,
//! DXGI Desktop Duplication capture, D3D11 NV12 + Media Foundation hardware H.264/HEVC
//! encoder, and the dedicated low-latency streaming worker thread.

pub mod capture;
pub mod encoder;
pub mod vdd;

pub use capture::MonitorRect;
pub use vdd::{
    get_vdd_status, is_parsec_vdd_installed, launch_install_vdd_uac, launch_uninstall_vdd_uac,
    list_display_monitors, DisplayMonitorInfo, VddStatus, VirtualDisplayHandle,
};

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::Result;
use nectada_proto::VideoCodec;
use parking_lot::RwLock;

use crate::transport::ActiveTransport;

/// Configuration passed when starting a [`DisplayStreamHandle`].
#[derive(Debug, Clone)]
pub struct DisplayStreamConfig {
    pub use_virtual_display: bool,
    pub monitor_device_name: Option<String>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub codec: VideoCodec,
}

/// Live runtime telemetry exported by the display streaming thread.
#[derive(Default)]
pub struct DisplayStreamStats {
    pub active: AtomicBool,
    pub fps_bits: AtomicU32,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub encoder_name: RwLock<Option<String>>,
}

impl DisplayStreamStats {
    pub fn reset(&self) {
        self.active.store(false, Ordering::Release);
        self.fps_bits.store(0, Ordering::Relaxed);
        self.width.store(0, Ordering::Relaxed);
        self.height.store(0, Ordering::Relaxed);
        *self.encoder_name.write() = None;
    }

    pub fn fps(&self) -> f32 {
        f32::from_bits(self.fps_bits.load(Ordering::Relaxed))
    }
}

/// Owns the running display capture/encode thread and any hot-plugged [`VirtualDisplayHandle`].
/// Calling [`stop`](Self::stop) or dropping this handle guarantees capture stops cleanly and
/// any virtual monitor is unplugged immediately.
pub struct DisplayStreamHandle {
    stop_flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    active_rect: Arc<RwLock<Option<MonitorRect>>>,
    stats: Arc<DisplayStreamStats>,
}

impl DisplayStreamHandle {
    pub fn start(
        cfg: DisplayStreamConfig,
        transport: Arc<ActiveTransport>,
        active_rect: Arc<RwLock<Option<MonitorRect>>>,
        keyframe_req: Arc<AtomicBool>,
        display_seq: Arc<AtomicU32>,
        stats: Arc<DisplayStreamStats>,
    ) -> Result<Self> {
        #[cfg(windows)]
        {
            start_windows(cfg, transport, active_rect, keyframe_req, display_seq, stats)
        }
        #[cfg(not(windows))]
        {
            let _ = (cfg, transport, active_rect, keyframe_req, display_seq, stats);
            anyhow::bail!("Extended Display streaming is only supported on Windows")
        }
    }

    /// Stop the display capture/encode thread, clear active monitor rect, and unplug any virtual display.
    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        *self.active_rect.write() = None;
        self.stats.reset();
    }
}

impl Drop for DisplayStreamHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[cfg(windows)]
fn start_windows(
    cfg: DisplayStreamConfig,
    transport: Arc<ActiveTransport>,
    active_rect: Arc<RwLock<Option<MonitorRect>>>,
    keyframe_req: Arc<AtomicBool>,
    display_seq: Arc<AtomicU32>,
    stats: Arc<DisplayStreamStats>,
) -> Result<DisplayStreamHandle> {
    use std::time::{Duration, Instant};

    use anyhow::Context;
    use nectada_proto::{flags, StreamId};
    use tracing::{info, warn};

    use crate::display::capture::{CaptureOutcome, DxgiDesktopDuplicator};
    use crate::display::encoder::MfDisplayEncoder;
    use crate::transport::{build_media_packet, now_micros};
    use crate::BelowNormalPriorityGuard;

    // Attach virtual display synchronously on the caller's thread (or spawn_blocking caller) so
    // any driver-missing error is surfaced immediately to the UI.
    let vdd_handle = if cfg.use_virtual_display {
        Some(VirtualDisplayHandle::attach(cfg.width, cfg.height, cfg.fps)?)
    } else {
        None
    };

    let target_device = vdd_handle
        .as_ref()
        .and_then(|v| v.device_name().map(ToOwned::to_owned))
        .or_else(|| cfg.monitor_device_name.clone());

    let stop_flag = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop_flag);
    let thread_rect = Arc::clone(&active_rect);
    let thread_stats = Arc::clone(&stats);

    let thread = std::thread::Builder::new()
        .name("nectada-display-stream".to_string())
        .spawn(move || {
            // Keep `_vdd_guard` alive until AFTER capture + encoder drop at thread exit!
            let _vdd_guard = vdd_handle;
            let _prio = BelowNormalPriorityGuard::enter();

            let fps = cfg.fps.clamp(15, 60);
            let frame_interval = Duration::from_micros(1_000_000 / fps as u64);
            let acquire_timeout_ms = (1000 / fps).clamp(8, 33);

            let mut fps_window_start = Instant::now();
            let mut fps_window_frames = 0u32;

            'outer: while !thread_stop.load(Ordering::Acquire) {
                let mut duplicator = match DxgiDesktopDuplicator::new(target_device.as_deref()) {
                    Ok(d) => d,
                    Err(err) => {
                        warn!("DXGI Desktop Duplication init failed ({err:#}); retrying in 500ms");
                        thread_stats.active.store(false, Ordering::Release);
                        std::thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                };

                *thread_rect.write() = Some(duplicator.rect());

                let mut encoder = match MfDisplayEncoder::new(
                    duplicator.device(),
                    duplicator.context(),
                    cfg.width,
                    cfg.height,
                    fps,
                    cfg.bitrate_bps,
                    cfg.codec,
                ) {
                    Ok(enc) => enc,
                    Err(err) => {
                        warn!("Display Media Foundation encoder init failed: {err:#}");
                        thread_stats.active.store(false, Ordering::Release);
                        std::thread::sleep(Duration::from_millis(500));
                        continue;
                    }
                };

                thread_stats.width.store(encoder.width(), Ordering::Relaxed);
                thread_stats.height.store(encoder.height(), Ordering::Relaxed);
                *thread_stats.encoder_name.write() = Some(encoder.encoder_name().to_string());
                thread_stats.active.store(true, Ordering::Release);

                // Guarantee frame 1 is an IDR keyframe with inline SPS/PPS.
                encoder.force_keyframe();
                let mut pending_keyframe = true;
                let mut next_frame_at = Instant::now();

                info!(
                    "Extended display stream started on {} -> {}x{}@{}fps ({})",
                    duplicator.device_name(),
                    encoder.width(),
                    encoder.height(),
                    fps,
                    encoder.encoder_name()
                );

                while !thread_stop.load(Ordering::Acquire) {
                    if transport.is_closed() {
                        break 'outer;
                    }

                    if keyframe_req.swap(false, Ordering::AcqRel) {
                        encoder.force_keyframe();
                        pending_keyframe = true;
                    }

                    let now = Instant::now();
                    if now < next_frame_at && !pending_keyframe {
                        let wait = (next_frame_at - now).min(Duration::from_millis(8));
                        std::thread::sleep(wait);
                        continue;
                    }

                    match duplicator.acquire_frame(acquire_timeout_ms) {
                        Ok(CaptureOutcome::Timeout) => {
                            // If Android requested a keyframe (e.g. right after resolution change or
                            // Surface attach) while the desktop is completely static, immediately
                            // re-encode the last captured GPU texture as an IDR frame.
                            if pending_keyframe {
                                if let Some(last_tex) = duplicator.last_frame_texture() {
                                    encoder.force_keyframe();
                                    match encoder.encode_bgra_texture(&last_tex, now_micros()) {
                                        Ok(aus) => {
                                            for au in aus {
                                                if au.is_keyframe {
                                                    pending_keyframe = false;
                                                }
                                                let mut hdr_flags = 0u8;
                                                if au.is_keyframe {
                                                    hdr_flags |= flags::END_OR_KEYFRAME;
                                                }
                                                if au.is_hevc {
                                                    hdr_flags |= flags::VIDEO_HEVC;
                                                }
                                                let seq = display_seq.fetch_add(1, Ordering::AcqRel);
                                                let pkt = build_media_packet(
                                                    StreamId::DisplayVideo,
                                                    hdr_flags,
                                                    seq,
                                                    au.timestamp_us,
                                                    &au.data,
                                                );
                                                let _ = transport.send_display_video_raw(pkt);
                                                fps_window_frames = fps_window_frames.saturating_add(1);
                                            }
                                        }
                                        Err(err) => {
                                            warn!("Static-desktop keyframe encode failed ({err:#}); restarting pipeline");
                                            std::thread::sleep(Duration::from_millis(150));
                                            break;
                                        }
                                    }
                                }
                            }
                            let elapsed = fps_window_start.elapsed();
                            if elapsed >= Duration::from_secs(1) {
                                let live_fps = fps_window_frames as f32 / elapsed.as_secs_f32();
                                thread_stats
                                    .fps_bits
                                    .store(live_fps.to_bits(), Ordering::Relaxed);
                                fps_window_frames = 0;
                                fps_window_start = Instant::now();
                            }
                            continue;
                        }
                        Ok(CaptureOutcome::AccessLost) => {
                            warn!("DXGI Desktop Duplication access lost; recreating capturer");
                            std::thread::sleep(Duration::from_millis(150));
                            break;
                        }
                        Ok(CaptureOutcome::Frame {
                            texture,
                            rect,
                            timestamp_us,
                        }) => {
                            *thread_rect.write() = Some(rect);
                            next_frame_at = Instant::now() + frame_interval;

                            match encoder.encode_bgra_texture(&texture, timestamp_us) {
                                Ok(aus) => {
                                    for au in aus {
                                        if au.is_keyframe {
                                            pending_keyframe = false;
                                        }
                                        let mut hdr_flags = 0u8;
                                        if au.is_keyframe {
                                            hdr_flags |= flags::END_OR_KEYFRAME;
                                        }
                                        if au.is_hevc {
                                            hdr_flags |= flags::VIDEO_HEVC;
                                        }
                                        let seq = display_seq.fetch_add(1, Ordering::AcqRel);
                                        let pkt = build_media_packet(
                                            StreamId::DisplayVideo,
                                            hdr_flags,
                                            seq,
                                            au.timestamp_us,
                                            &au.data,
                                        );
                                        let _ = transport.send_display_video_raw(pkt);
                                        fps_window_frames = fps_window_frames.saturating_add(1);
                                    }
                                }
                                Err(err) => {
                                    warn!("Display encoder failed ({err:#}); restarting pipeline");
                                    std::thread::sleep(Duration::from_millis(150));
                                    break;
                                }
                            }

                            let elapsed = fps_window_start.elapsed();
                            if elapsed >= Duration::from_secs(1) {
                                let live_fps = fps_window_frames as f32 / elapsed.as_secs_f32();
                                thread_stats
                                    .fps_bits
                                    .store(live_fps.to_bits(), Ordering::Relaxed);
                                fps_window_frames = 0;
                                fps_window_start = Instant::now();
                            }
                        }
                        Err(err) => {
                            warn!("DXGI acquire_frame error ({err:#}); recreating capturer");
                            std::thread::sleep(Duration::from_millis(200));
                            break;
                        }
                    }
                }
                // Drop encoder & duplicator explicitly before looping or unplugging virtual display.
                drop(encoder);
                drop(duplicator);
            }

            *thread_rect.write() = None;
            thread_stats.reset();
            info!("Extended display stream thread exited");
        })
        .context("failed to spawn Extended Display stream thread")?;

    Ok(DisplayStreamHandle {
        stop_flag,
        thread: Some(thread),
        active_rect,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nectada_proto::crypto::{MediaCipher, ReplayWindow};

    #[test]
    fn shared_display_seq_stays_monotonic_across_preset_restarts() {
        let display_seq = Arc::new(AtomicU32::new(1));
        let mut rx_window = ReplayWindow::default();

        // Stream 1 (1080p): emits 250 packets.
        for _ in 0..250 {
            let seq = display_seq.fetch_add(1, Ordering::AcqRel);
            assert!(rx_window.check_and_record(seq).is_ok());
        }

        // Stream 2 (720p restart) & Stream 3 (back to 1080p): sequence must keep advancing
        // so the Android MediaCipher anti-replay window never drops packets after preset changes.
        for _ in 0..120 {
            let seq = display_seq.fetch_add(1, Ordering::AcqRel);
            assert!(
                rx_window.check_and_record(seq).is_ok(),
                "seq {seq} rejected by anti-replay window after resolution restart"
            );
        }

        assert_eq!(display_seq.load(Ordering::Acquire), 371);
        let _ = std::any::type_name::<MediaCipher>();
    }
}
