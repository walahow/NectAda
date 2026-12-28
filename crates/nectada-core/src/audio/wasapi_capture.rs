//! Windows WASAPI loopback capture & audio endpoint enumeration.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use nectada_proto::AUDIO_SAMPLE_RATE;
use tokio::sync::mpsc;
use tracing::{info, warn};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, EDataFlow, ERole, IAudioCaptureClient, IAudioClient, IAudioRenderClient,
    IMMDevice, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl,
    MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVE_FORMAT_PCM,
};
use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, WaitForSingleObject,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

use super::{
    compute_stereo_peaks, convert_to_stereo_f32, generate_impulse_click, AudioPacketizer,
    LinearResampler, MmcssGuard, PcmFormat,
};
use crate::AudioDeviceInfo;

const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
/// Send normal silent packets for 200 ms (50 × 4 ms) so the phone buffer tails cleanly to zero.
const SILENCE_DTX_HOLD_PACKETS: u32 = 50;
/// During sustained silence (> 200 ms), emit 1 lightweight silent keepalive every 100 ms (25 × 4 ms).
const SILENCE_DTX_KEEPALIVE_EVERY: u32 = 25;

#[inline]
fn scalar_to_gain(scalar: f32) -> f32 {
    let s = scalar.clamp(0.0, 1.0);
    if s <= 0.001 {
        0.0
    } else {
        (s * s).clamp(0.0, 1.0)
    }
}

/// Lock-free atomic state updated instantaneously by Windows Core Audio `IAudioEndpointVolumeCallback`.
struct EndpointVolumeState {
    gain_bits: AtomicU32,
    muted: AtomicBool,
}

impl EndpointVolumeState {
    fn new(gain: f32, muted: bool) -> Self {
        Self {
            gain_bits: AtomicU32::new(gain.to_bits()),
            muted: AtomicBool::new(muted),
        }
    }

    #[inline]
    fn current_gain(&self) -> f32 {
        if self.muted.load(Ordering::Acquire) {
            0.0
        } else {
            f32::from_bits(self.gain_bits.load(Ordering::Acquire))
        }
    }
}

#[windows_core::implement(IAudioEndpointVolumeCallback)]
struct EndpointVolumeCallback {
    state: Arc<EndpointVolumeState>,
}

impl IAudioEndpointVolumeCallback_Impl for EndpointVolumeCallback_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()> {
        if !pnotify.is_null() {
            let data = unsafe { &*pnotify };
            self.state
                .muted
                .store(data.bMuted.as_bool(), Ordering::Release);
            let gain = scalar_to_gain(data.fMasterVolume);
            self.state
                .gain_bits
                .store(gain.to_bits(), Ordering::Release);
        }
        Ok(())
    }
}

struct VolumeCallbackGuard {
    endpoint_vol: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Drop for VolumeCallbackGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .endpoint_vol
                .UnregisterControlChangeNotify(&self.callback);
        }
    }
}

#[windows_core::implement(IMMNotificationClient)]
struct DefaultDeviceNotifier {
    default_changed: Arc<AtomicBool>,
}

impl IMMNotificationClient_Impl for DefaultDeviceNotifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _dwnewstate: DEVICE_STATE,
    ) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows_core::Result<()> {
        if flow == eRender && (role == eConsole || role == eMultimedia) {
            self.default_changed.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _pwstrdeviceid: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows_core::Result<()> {
        Ok(())
    }
}

struct EndpointNotifGuard {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Drop for EndpointNotifGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = self
                .enumerator
                .UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

/// Ensure COM is initialized on the current thread and uninitialized on drop (if we initialized it).
struct ComGuard(bool);

impl ComGuard {
    fn init_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK (0) or S_FALSE (1) mean we own a matching CoUninitialize call.
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn is_vbcable_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("cable input")
        || lower.contains("cable in ")
        || lower.contains("vb-audio")
        || lower.contains("vb-cable")
        || lower.contains("vbcable")
}

pub(crate) unsafe fn read_pwstr_and_free(pwstr: PWSTR) -> String {
    if pwstr.is_null() {
        return String::new();
    }
    let s = pwstr.to_string().unwrap_or_default();
    CoTaskMemFree(Some(pwstr.0 as *const c_void));
    s
}

pub(crate) unsafe fn device_friendly_name(dev: &IMMDevice) -> String {
    let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
        return "Unknown Audio Device".to_string();
    };
    let Ok(prop) = store.GetValue(&PKEY_Device_FriendlyName) else {
        return "Unknown Audio Device".to_string();
    };
    let s = prop.to_string();
    if s.is_empty() {
        "Unknown Audio Device".to_string()
    } else {
        s
    }
}

pub(crate) unsafe fn find_render_device(device_id: Option<&str>) -> Result<IMMDevice> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .context("CoCreateInstance(MMDeviceEnumerator) failed")?;
    if let Some(id) = device_id.filter(|s| !s.is_empty()) {
        let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        if let Ok(dev) = enumerator.GetDevice(windows::core::PCWSTR(wide.as_ptr())) {
            return Ok(dev);
        }
        warn!("requested audio device id {id} not found; falling back to default render endpoint");
    }
    enumerator
        .GetDefaultAudioEndpoint(eRender, windows::Win32::Media::Audio::eConsole)
        .context("GetDefaultAudioEndpoint(eRender, eConsole) failed")
}

/// Enumerate active Windows playback (`eRender`) endpoints for loopback capture or VB-Cable render.
pub fn list_render_devices() -> Result<Vec<AudioDeviceInfo>> {
    let _com = ComGuard::init_mta();
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .context("CoCreateInstance(MMDeviceEnumerator) failed")?;
        let default_id = enumerator
            .GetDefaultAudioEndpoint(eRender, windows::Win32::Media::Audio::eConsole)
            .ok()
            .and_then(|d| d.GetId().ok())
            .map(|p| read_pwstr_and_free(p));

        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .context("EnumAudioEndpoints(eRender) failed")?;
        let count = collection.GetCount().unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);

        for i in 0..count {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let id = dev
                .GetId()
                .map(|p| read_pwstr_and_free(p))
                .unwrap_or_default();
            let name = device_friendly_name(&dev);
            let is_default = default_id.as_deref() == Some(id.as_str());
            let is_vbcable = is_vbcable_name(&name);
            out.push(AudioDeviceInfo {
                id,
                name,
                is_default,
                is_loopback: true,
                is_vbcable,
            });
        }
        Ok(out)
    }
}

pub fn list_vbcable_sinks() -> Result<Vec<AudioDeviceInfo>> {
    let mut sinks: Vec<AudioDeviceInfo> = list_render_devices()?
        .into_iter()
        .filter(|d| d.is_vbcable)
        .collect();
    // Prefer `CABLE In 16ch` as the default virtual mic sink when present.
    sinks.sort_by_key(|d| !d.name.to_ascii_lowercase().contains("16ch"));
    Ok(sinks)
}

fn parse_mix_format(pwfx: *const WAVEFORMATEX) -> Result<(u32, u16, PcmFormat)> {
    unsafe {
        let wfx = std::ptr::read_unaligned(pwfx);
        let sample_rate = wfx.nSamplesPerSec;
        let channels = wfx.nChannels;
        let bits = wfx.wBitsPerSample;
        let format_tag = wfx.wFormatTag;
        let format = match format_tag {
            tag if tag == WAVE_FORMAT_IEEE_FLOAT as u16 => PcmFormat::Float32,
            tag if tag == WAVE_FORMAT_PCM as u16 => match bits {
                16 => PcmFormat::Int16,
                24 => PcmFormat::Int24Packed,
                32 => PcmFormat::Int32,
                other => anyhow::bail!("unsupported integer PCM bit depth: {other}"),
            },
            WAVE_FORMAT_EXTENSIBLE_TAG => {
                let ext = &*(pwfx as *const WAVEFORMATEXTENSIBLE);
                let sub: GUID = std::ptr::read_unaligned(std::ptr::addr_of!(ext.SubFormat));
                if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
                    PcmFormat::Float32
                } else if sub == KSDATAFORMAT_SUBTYPE_PCM {
                    match bits {
                        16 => PcmFormat::Int16,
                        24 => PcmFormat::Int24Packed,
                        32 => PcmFormat::Int32,
                        other => anyhow::bail!("unsupported extensible PCM bit depth: {other}"),
                    }
                } else {
                    anyhow::bail!("unsupported WAVEFORMATEXTENSIBLE subtype: {sub:?}");
                }
            }
            other => anyhow::bail!("unsupported WASAPI wave format tag: {other}"),
        };
        Ok((sample_rate, channels, format))
    }
}

/// Shared atomics updated by the capture thread for zero-lock telemetry and impulse injection.
pub struct CaptureSharedState {
    pub peak_l_bits: AtomicU32,
    pub peak_r_bits: AtomicU32,
    pub pending_impulse: AtomicBool,
    pub sync_windows_volume: AtomicBool,
}

impl Default for CaptureSharedState {
    fn default() -> Self {
        Self {
            peak_l_bits: AtomicU32::new(0),
            peak_r_bits: AtomicU32::new(0),
            pending_impulse: AtomicBool::new(false),
            sync_windows_volume: AtomicBool::new(true),
        }
    }
}

impl CaptureSharedState {
    pub fn peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_l_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.peak_r_bits.load(Ordering::Relaxed)),
        )
    }

    pub fn trigger_impulse(&self) {
        self.pending_impulse.store(true, Ordering::Release);
    }
}

/// Handle owning the dedicated WASAPI loopback capture thread.
pub struct WasapiLoopbackCapture {
    stop_flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WasapiLoopbackCapture {
    /// Start capturing system audio loopback in 192-frame (4.0 ms) 48 kHz stereo `f32` packets.
    pub fn start(
        device_id: Option<String>,
        tx: mpsc::Sender<Vec<f32>>,
        shared: Arc<CaptureSharedState>,
    ) -> Result<Self> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let thread = std::thread::Builder::new()
            .name("nectada-wasapi-capture".to_string())
            .spawn(move || {
                if let Err(err) = run_capture_loop(device_id.as_deref(), tx, shared, stop_clone) {
                    warn!("WASAPI loopback capture stopped with error: {err:#}");
                }
            })
            .context("failed to spawn WASAPI loopback capture thread")?;

        Ok(Self {
            stop_flag,
            thread: Some(thread),
        })
    }

    pub fn stop(mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WasapiLoopbackCapture {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_capture_loop(
    device_id: Option<&str>,
    tx: mpsc::Sender<Vec<f32>>,
    shared: Arc<CaptureSharedState>,
    stop_flag: Arc<AtomicBool>,
) -> Result<()> {
    let _com = ComGuard::init_mta();
    let _mmcss = MmcssGuard::enter_pro_audio();
    let follow_default = device_id.map_or(true, str::is_empty);

    // Register IMMNotificationClient once for event-driven default playback tracking (0 polling RPCs).
    let default_changed = Arc::new(AtomicBool::new(false));
    let _notif_guard = if follow_default {
        unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .ok()
                .and_then(|enumerator| {
                    let client: IMMNotificationClient = DefaultDeviceNotifier {
                        default_changed: Arc::clone(&default_changed),
                    }
                    .into();
                    enumerator
                        .RegisterEndpointNotificationCallback(&client)
                        .ok()
                        .map(|()| EndpointNotifGuard { enumerator, client })
                })
        }
    } else {
        None
    };

    while !stop_flag.load(Ordering::Acquire) {
        match run_capture_once(
            device_id,
            follow_default,
            &default_changed,
            &tx,
            &shared,
            &stop_flag,
        ) {
            Ok(true) => {
                // Default Windows playback device changed or endpoint invalidated (e.g. headphone
                // plug/unplug or wake from sleep) — reopen WASAPI loopback cleanly!
                info!("Windows playback device changed or invalidated; reopening WASAPI loopback...");
                for _ in 0..3 {
                    if stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                continue;
            }
            Ok(false) => break,
            Err(err) => {
                warn!("WASAPI loopback capture open/run error ({err:#}); retrying in 250ms...");
                for _ in 0..5 {
                    if stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }
    Ok(())
}

/// Returns `Ok(true)` if the default playback device changed and caller should reopen,
/// or `Ok(false)` when stopped normally.
fn run_capture_once(
    device_id: Option<&str>,
    follow_default: bool,
    default_changed: &AtomicBool,
    tx: &mpsc::Sender<Vec<f32>>,
    shared: &Arc<CaptureSharedState>,
    stop_flag: &Arc<AtomicBool>,
) -> Result<bool> {
    unsafe {
        // Clear pending notification BEFORE opening the device so any switch during open isn't lost.
        default_changed.store(false, Ordering::Release);

        let device = find_render_device(device_id)?;
        let dev_name = device_friendly_name(&device);

        let audio_client: IAudioClient = device
            .Activate::<IAudioClient>(CLSCTX_ALL, None)
            .context("IMMDevice::Activate(IAudioClient) failed")?;

        let mix_fmt = audio_client
            .GetMixFormat()
            .context("IAudioClient::GetMixFormat failed")?;
        let parsed = parse_mix_format(mix_fmt);
        let (in_rate, channels, format) = match parsed {
            Ok(v) => v,
            Err(err) => {
                CoTaskMemFree(Some(mix_fmt as *const c_void));
                return Err(err);
            }
        };
        let frame_bytes = ((*mix_fmt).nBlockAlign) as usize;

        // Pure WASAPI loopback with 4 ms high-resolution timer polling (matches 4 ms packet cadence;
        // EVENTCALLBACK is unreliable/unsupported with LOOPBACK on many Windows 10/11 drivers).
        let init_res = audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            200_000, // 20 ms shared loopback ring buffer
            0,
            mix_fmt,
            None,
        );
        if let Err(err) = init_res {
            CoTaskMemFree(Some(mix_fmt as *const c_void));
            return Err(err).context("WASAPI loopback Initialize failed");
        }

        // Open a silent render client on the same endpoint so Windows keeps the audio engine
        // clock running even when all apps are briefly silent (standard OBS loopback keep-alive).
        let silent_keepalive: Option<IAudioClient> = (|| -> Option<IAudioClient> {
            let rc: IAudioClient = device.Activate::<IAudioClient>(CLSCTX_ALL, None).ok()?;
            rc.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 200_000, 0, mix_fmt, None)
                .ok()?;
            let buf_frames = rc.GetBufferSize().ok()?;
            let render_client: IAudioRenderClient = rc.GetService().ok()?;
            let ptr = render_client.GetBuffer(buf_frames).ok()?;
            std::ptr::write_bytes(ptr, 0, buf_frames as usize * frame_bytes);
            render_client
                .ReleaseBuffer(buf_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                .ok()?;
            rc.Start().ok()?;
            Some(rc)
        })();

        CoTaskMemFree(Some(mix_fmt as *const c_void));

        let wait_handle: HANDLE = CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
        .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))
        .context("CreateWaitableTimerExW failed")?;
        let due = -40_000i64; // 4.0 ms relative (100 ns units) — 250 Hz cadence
        SetWaitableTimer(wait_handle, &due, 4, None, None, false)
            .context("SetWaitableTimer failed")?;

        // Event-driven Windows endpoint volume callback (0 COM RPCs/sec in steady state).
        let endpoint_vol: Option<IAudioEndpointVolume> =
            device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok();
        let (init_gain, init_muted) = read_initial_endpoint_volume(endpoint_vol.as_ref());
        let vol_state = Arc::new(EndpointVolumeState::new(init_gain, init_muted));
        let _vol_guard = endpoint_vol.and_then(|ev| {
            let cb: IAudioEndpointVolumeCallback = EndpointVolumeCallback {
                state: Arc::clone(&vol_state),
            }
            .into();
            ev.RegisterControlChangeNotify(&cb)
                .ok()
                .map(|()| VolumeCallbackGuard {
                    endpoint_vol: ev,
                    callback: cb,
                })
        });

        let capture_client: IAudioCaptureClient = audio_client
            .GetService()
            .context("IAudioClient::GetService(IAudioCaptureClient) failed")?;
        audio_client
            .Start()
            .context("IAudioClient::Start failed")?;

        info!(
            "WASAPI loopback started on '{dev_name}' ({in_rate} Hz, {channels} ch, {format:?}, keepalive={}, vol_sync_cb={})",
            silent_keepalive.is_some(),
            _vol_guard.is_some()
        );

        let mut resampler = LinearResampler::new(in_rate, AUDIO_SAMPLE_RATE);
        let mut packetizer = AudioPacketizer::default();
        let mut stereo_in = Vec::with_capacity(2048);
        let mut stereo_48k = Vec::with_capacity(2048);
        let mut impulse_queue: Vec<f32> = Vec::new();
        let mut impulse_cursor = 0usize;
        let mut smooth_win_vol = if shared.sync_windows_volume.load(Ordering::Relaxed) {
            vol_state.current_gain()
        } else {
            1.0
        };
        let mut consecutive_silent_packets = 0u32;
        let mut switched_default = false;
        let mut device_invalidated = false;

        while !stop_flag.load(Ordering::Acquire) {
            let _ = WaitForSingleObject(wait_handle, 10);

            if follow_default && default_changed.swap(false, Ordering::AcqRel) {
                switched_default = true;
                break;
            }

            let target_win_vol = if shared.sync_windows_volume.load(Ordering::Relaxed) {
                vol_state.current_gain()
            } else {
                1.0
            };

            if shared.pending_impulse.swap(false, Ordering::AcqRel) {
                impulse_queue = generate_impulse_click();
                impulse_cursor = 0;
                consecutive_silent_packets = 0;
            }

            loop {
                let packet_frames = match capture_client.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(err) => {
                        warn!("WASAPI GetNextPacketSize failed ({err}); reopening capture endpoint");
                        device_invalidated = true;
                        break;
                    }
                };
                if packet_frames == 0 {
                    break;
                }
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut buf_flags = 0u32;
                if let Err(err) = capture_client
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut buf_flags, None, None)
                {
                    warn!("WASAPI GetBuffer failed ({err}); reopening capture endpoint");
                    device_invalidated = true;
                    break;
                }

                let is_silent_buf = (buf_flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0
                    || data_ptr.is_null();
                stereo_in.clear();
                if is_silent_buf {
                    stereo_in.resize(num_frames as usize * 2, 0.0);
                } else {
                    consecutive_silent_packets = 0;
                    let byte_len = num_frames as usize * frame_bytes;
                    let raw = std::slice::from_raw_parts(data_ptr, byte_len);
                    convert_to_stereo_f32(raw, channels, format, &mut stereo_in);
                }

                let _ = capture_client.ReleaseBuffer(num_frames);

                stereo_48k.clear();
                resampler.process_stereo(&stereo_in, &mut stereo_48k);

                packetizer.push_stereo(&stereo_48k, |pkt| {
                    let has_impulse = impulse_cursor < impulse_queue.len();
                    if is_silent_buf && !has_impulse {
                        consecutive_silent_packets = consecutive_silent_packets.saturating_add(1);
                        if consecutive_silent_packets > SILENCE_DTX_HOLD_PACKETS {
                            smooth_win_vol = target_win_vol;
                            shared.peak_l_bits.store(0, Ordering::Relaxed);
                            shared.peak_r_bits.store(0, Ordering::Relaxed);
                            if (consecutive_silent_packets - SILENCE_DTX_HOLD_PACKETS)
                                % SILENCE_DTX_KEEPALIVE_EVERY
                                != 0
                            {
                                return;
                            }
                        }
                    } else {
                        consecutive_silent_packets = 0;
                    }

                    let mut frame = pkt.to_vec();
                    // Apply click-free smoothed Windows master volume/mute taper.
                    if (smooth_win_vol - 1.0).abs() > 1e-4 || (target_win_vol - 1.0).abs() > 1e-4 {
                        for pair in frame.chunks_exact_mut(2) {
                            smooth_win_vol += (target_win_vol - smooth_win_vol) * 0.015;
                            pair[0] *= smooth_win_vol;
                            pair[1] *= smooth_win_vol;
                        }
                    }
                    if impulse_cursor < impulse_queue.len() {
                        let rem = impulse_queue.len() - impulse_cursor;
                        let n = rem.min(frame.len());
                        for i in 0..n {
                            frame[i] =
                                (frame[i] + impulse_queue[impulse_cursor + i]).clamp(-1.0, 1.0);
                        }
                        impulse_cursor += n;
                    }
                    let (pl, pr) = compute_stereo_peaks(&frame);
                    shared.peak_l_bits.store(pl.to_bits(), Ordering::Relaxed);
                    shared.peak_r_bits.store(pr.to_bits(), Ordering::Relaxed);
                    let _ = tx.try_send(frame);
                });
            }

            if device_invalidated {
                switched_default = true;
                break;
            }
        }

        let _ = audio_client.Stop();
        if let Some(rc) = silent_keepalive {
            let _ = rc.Stop();
        }
        let _ = CloseHandle(wait_handle);
        info!("WASAPI loopback stopped on '{dev_name}' (switched_default={switched_default})");
        Ok(switched_default)
    }
}

/// Read initial Windows endpoint master volume & mute state once upon opening the device.
unsafe fn read_initial_endpoint_volume(ev: Option<&IAudioEndpointVolume>) -> (f32, bool) {
    let Some(ev) = ev else {
        return (1.0, false);
    };
    let muted = ev.GetMute().map(|b| b.as_bool()).unwrap_or(false);
    let scalar = ev.GetMasterVolumeLevelScalar().unwrap_or(1.0);
    (scalar_to_gain(scalar), muted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vbcable_filter_matches_stereo_and_16ch() {
        assert!(is_vbcable_name("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_vbcable_name("CABLE In 16ch (VB-Audio Virtual Cable)"));
        assert!(!is_vbcable_name("4 - 24G4 (AMD High Definition Audio Device)"));
    }

    #[test]
    #[ignore = "requires live Windows audio render endpoint"]
    fn live_wasapi_enumerate_and_capture_packets() {
        let devices = list_render_devices().expect("list_render_devices failed");
        println!("Found {} render devices:", devices.len());
        for d in &devices {
            println!("  default={} vbcable={} name='{}' id={}", d.is_default, d.is_vbcable, d.name, d.id);
        }
        assert!(!devices.is_empty(), "expected at least one active Windows playback device");

        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let shared = Arc::new(CaptureSharedState::default());
        let cap = WasapiLoopbackCapture::start(None, tx, shared).expect("start loopback failed");

        let mut packets = 0usize;
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < deadline && packets < 25 {
            if rx.try_recv().is_ok() {
                packets += 1;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        cap.stop();
        println!("Captured {packets} stereo 4ms loopback packets in <=250ms");
        assert!(packets >= 10, "expected >= 10 loopback packets, got {packets}");
    }
}
