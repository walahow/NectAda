use std::time::Duration;

use nectada_core::{
    AudioDeviceInfo, DiscoveredDevice, NectAdaEngine, PreviewFrame, TelemetrySnapshot,
};
use nectada_proto::{CameraLens, LatencyMode, VideoCodec, VideoPreset};
use tauri::{Emitter, Manager, State};

struct EngineState(NectAdaEngine);

fn map_err(err: impl std::fmt::Display) -> String {
    format!("{err:#}")
}

#[tauri::command]
fn list_playback_devices(state: State<'_, EngineState>) -> Result<Vec<AudioDeviceInfo>, String> {
    state.0.list_playback_devices().map_err(map_err)
}

#[tauri::command]
fn list_vbcable_sinks(state: State<'_, EngineState>) -> Result<Vec<AudioDeviceInfo>, String> {
    state.0.list_vbcable_sinks().map_err(map_err)
}

#[tauri::command]
async fn discover_devices(state: State<'_, EngineState>) -> Result<Vec<DiscoveredDevice>, String> {
    state.0.discover_devices().await.map_err(map_err)
}

#[tauri::command]
async fn connect_usb(
    state: State<'_, EngineState>,
    serial: Option<String>,
) -> Result<(), String> {
    state.0.connect_usb(serial).await.map_err(map_err)
}

#[tauri::command]
async fn connect_wifi(
    state: State<'_, EngineState>,
    host: String,
    port: u16,
) -> Result<(), String> {
    state.0.connect_wifi(host, port).await.map_err(map_err)
}

#[tauri::command]
async fn disconnect(state: State<'_, EngineState>) -> Result<(), String> {
    state.0.disconnect().await.map_err(map_err)
}

#[tauri::command]
async fn set_speaker_config(
    state: State<'_, EngineState>,
    enabled: bool,
    device_id: Option<String>,
    pcm_24bit: bool,
    latency_mode: LatencyMode,
    gain: f32,
    sync_windows_volume: Option<bool>,
) -> Result<(), String> {
    state
        .0
        .set_speaker_config(
            enabled,
            device_id,
            pcm_24bit,
            latency_mode,
            gain,
            sync_windows_volume.unwrap_or(true),
        )
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn set_mic_config(
    state: State<'_, EngineState>,
    enabled: bool,
    sink_device_id: Option<String>,
    gain: f32,
    echo_guard: bool,
) -> Result<(), String> {
    state
        .0
        .set_mic_config(enabled, sink_device_id, gain, echo_guard)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn set_camera_config(
    state: State<'_, EngineState>,
    enabled: bool,
    preset: VideoPreset,
    codec: VideoCodec,
    lens: CameraLens,
    torch: bool,
    lock_ae_af: bool,
) -> Result<(), String> {
    state
        .0
        .set_camera_config(enabled, preset, codec, lens, torch, lock_ae_af)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn set_oled_blackout(
    state: State<'_, EngineState>,
    enabled: bool,
) -> Result<(), String> {
    state.0.set_oled_blackout(enabled).await.map_err(map_err)
}

#[tauri::command]
async fn send_latency_impulse(state: State<'_, EngineState>) -> Result<u32, String> {
    state.0.send_latency_impulse().await.map_err(map_err)
}

#[tauri::command]
async fn run_mic_test(state: State<'_, EngineState>) -> Result<(), String> {
    state.0.run_mic_test().await.map_err(map_err)
}

#[tauri::command]
fn get_telemetry(state: State<'_, EngineState>) -> TelemetrySnapshot {
    state.0.telemetry()
}

#[tauri::command]
fn get_latest_preview_frame(state: State<'_, EngineState>) -> Option<PreviewFrame> {
    state.0.latest_preview_frame()
}

#[tauri::command]
fn get_local_pairing_uri(state: State<'_, EngineState>) -> String {
    state.0.get_local_pairing_uri()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let engine = NectAdaEngine::new();
    let emitter_engine = engine.clone();

    tauri::Builder::default()
        .manage(EngineState(engine))
        .setup(move |app| {
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_millis(33));
                loop {
                    ticker.tick().await;
                    if app_handle.get_webview_window("main").is_some() {
                        let snapshot = emitter_engine.telemetry();
                        let _ = app_handle.emit("telemetry", &snapshot);
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_playback_devices,
            list_vbcable_sinks,
            discover_devices,
            connect_usb,
            connect_wifi,
            disconnect,
            set_speaker_config,
            set_mic_config,
            set_camera_config,
            set_oled_blackout,
            send_latency_impulse,
            run_mic_test,
            get_telemetry,
            get_latest_preview_frame,
            get_local_pairing_uri,
        ])
        .run(tauri::generate_context!())
        .expect("error while running NectAda desktop application");
}
