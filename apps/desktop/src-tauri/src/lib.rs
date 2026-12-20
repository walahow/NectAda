mod startup;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nectada_core::{
    AppSettings, AudioDeviceInfo, DiscoveredDevice, NectAdaEngine, PreviewFrame, TelemetrySnapshot,
    TrustedDeviceInfo,
};
use nectada_proto::{CameraLens, LatencyMode, VideoCodec, VideoPreset};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};

struct EngineState(NectAdaEngine);

struct AppBehaviorState {
    run_in_background: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    creating_window: Arc<AtomicBool>,
}

struct UiActivityState {
    wakeup: Arc<tokio::sync::Notify>,
    active: Arc<AtomicBool>,
    telemetry_dirty: Arc<AtomicBool>,
}

impl Default for UiActivityState {
    fn default() -> Self {
        Self {
            wakeup: Arc::new(tokio::sync::Notify::new()),
            active: Arc::new(AtomicBool::new(false)),
            telemetry_dirty: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl UiActivityState {
    fn wake(&self) {
        self.telemetry_dirty.store(true, Ordering::Release);
        self.active.store(true, Ordering::Release);
        self.wakeup.notify_one();
    }

    fn wake_if_inactive(&self) {
        if !self.active.swap(true, Ordering::AcqRel) {
            self.telemetry_dirty.store(true, Ordering::Release);
            self.wakeup.notify_one();
        }
    }

    fn sleep(&self) {
        self.active.store(false, Ordering::Release);
    }

    fn notify_state_changed(&self) {
        self.telemetry_dirty.store(true, Ordering::Release);
        if self.active.load(Ordering::Acquire) {
            self.wakeup.notify_one();
        }
    }
}

fn is_main_window_active(app: &tauri::AppHandle) -> bool {
    app.get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
        .unwrap_or(false)
}

fn ensure_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_skip_taskbar(false);
        let _ = window.show();
        let _ = window.set_focus();
        app.state::<UiActivityState>().wake();
        return;
    }

    // On Windows Tauri v2, WebviewWindowBuilder::build() dispatches onto the main-thread event loop
    // and blocks until WebView2 finishes initializing — calling it synchronously inside setup(),
    // on_tray_icon_event(), or on_menu_event() deadlocks the main thread. Spawn off-main-thread!
    let creating = Arc::clone(&app.state::<AppBehaviorState>().creating_window);
    if creating
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let build_res = tauri::WebviewWindowBuilder::new(
            &app_handle,
            "main",
            tauri::WebviewUrl::App("index.html".into()),
        )
        .title("NectAda")
        .inner_size(1120.0, 740.0)
        .min_inner_size(920.0, 640.0)
        .resizable(true)
        .center()
        .visible(true)
        .background_color(tauri::window::Color(0xf5, 0xf5, 0xf7, 0xff))
        .build();

        creating.store(false, Ordering::Release);

        match build_res {
            Ok(window) => {
                let _ = window.set_focus();
                app_handle.state::<UiActivityState>().wake();
            }
            Err(err) => {
                eprintln!("failed to create NectAda main window: {err:#}");
            }
        }
    });
}

fn destroy_main_window_to_tray(app: &tauri::AppHandle) {
    app.state::<UiActivityState>().sleep();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.destroy();
    }
}

fn map_err(err: impl std::fmt::Display) -> String {
    format!("{err:#}")
}

#[tauri::command]
async fn list_playback_devices(
    state: State<'_, EngineState>,
) -> Result<Vec<AudioDeviceInfo>, String> {
    let engine = state.0.clone();
    tokio::task::spawn_blocking(move || engine.list_playback_devices())
        .await
        .map_err(|e| format!("device enumeration task failed: {e}"))?
        .map_err(map_err)
}

#[tauri::command]
async fn list_vbcable_sinks(state: State<'_, EngineState>) -> Result<Vec<AudioDeviceInfo>, String> {
    let engine = state.0.clone();
    tokio::task::spawn_blocking(move || engine.list_vbcable_sinks())
        .await
        .map_err(|e| format!("VB-Cable enumeration task failed: {e}"))?
        .map_err(map_err)
}

#[tauri::command]
async fn discover_devices(state: State<'_, EngineState>) -> Result<Vec<DiscoveredDevice>, String> {
    state.0.discover_devices().await.map_err(map_err)
}

#[tauri::command]
async fn connect_usb(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    serial: Option<String>,
    pairing_pin: Option<String>,
) -> Result<(), String> {
    let res = state.0.connect_usb(serial, pairing_pin).await.map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn connect_wifi(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    host: String,
    port: u16,
    pairing_pin: Option<String>,
) -> Result<(), String> {
    let res = state
        .0
        .connect_wifi(host, port, pairing_pin)
        .await
        .map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
fn list_trusted_devices(state: State<'_, EngineState>) -> Vec<TrustedDeviceInfo> {
    state.0.list_trusted_devices()
}

#[tauri::command]
fn unpair_device(state: State<'_, EngineState>, device_id: String) -> Result<(), String> {
    state.0.unpair_device(&device_id).map_err(map_err)
}

#[tauri::command]
fn clear_trusted_devices(state: State<'_, EngineState>) -> Result<(), String> {
    state.0.clear_trusted_devices().map_err(map_err)
}

#[tauri::command]
async fn disconnect(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
) -> Result<(), String> {
    let res = state.0.disconnect().await.map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn set_speaker_config(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    enabled: bool,
    device_id: Option<String>,
    pcm_24bit: bool,
    latency_mode: LatencyMode,
    gain: f32,
    sync_windows_volume: Option<bool>,
) -> Result<(), String> {
    let res = state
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
        .map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn set_mic_config(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    enabled: bool,
    sink_device_id: Option<String>,
    gain: f32,
    echo_guard: bool,
) -> Result<(), String> {
    let res = state
        .0
        .set_mic_config(enabled, sink_device_id, gain, echo_guard)
        .await
        .map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn set_camera_config(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    enabled: bool,
    preset: VideoPreset,
    codec: VideoCodec,
    lens: CameraLens,
    torch: bool,
    lock_ae_af: bool,
) -> Result<(), String> {
    let res = state
        .0
        .set_camera_config(enabled, preset, codec, lens, torch, lock_ae_af)
        .await
        .map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn set_oled_blackout(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    enabled: bool,
) -> Result<(), String> {
    let res = state.0.set_oled_blackout(enabled).await.map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn send_latency_impulse(state: State<'_, EngineState>) -> Result<u32, String> {
    state.0.send_latency_impulse().await.map_err(map_err)
}

#[tauri::command]
async fn run_mic_test(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
) -> Result<(), String> {
    let res = state.0.run_mic_test().await.map_err(map_err);
    ui.notify_state_changed();
    res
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
fn get_latest_preview_frame_raw(state: State<'_, EngineState>) -> tauri::ipc::Response {
    match state.0.latest_preview_rgba() {
        None => tauri::ipc::Response::new(Vec::<u8>::new()),
        Some(frame) => {
            let mut buf = Vec::with_capacity(16 + frame.rgba.len());
            buf.extend_from_slice(&frame.width.to_le_bytes());
            buf.extend_from_slice(&frame.height.to_le_bytes());
            buf.extend_from_slice(&frame.frame_id.to_le_bytes());
            buf.extend_from_slice(&frame.rgba);
            tauri::ipc::Response::new(buf)
        }
    }
}

#[tauri::command]
fn get_local_pairing_uri(state: State<'_, EngineState>) -> String {
    state.0.get_local_pairing_uri()
}

#[tauri::command]
fn get_launch_on_startup() -> Result<bool, String> {
    startup::is_launch_on_startup_enabled()
}

#[tauri::command]
fn set_launch_on_startup(enabled: bool) -> Result<(), String> {
    startup::set_launch_on_startup(enabled)
}

#[tauri::command]
fn get_app_settings(state: State<'_, EngineState>) -> AppSettings {
    state.0.get_settings()
}

#[tauri::command]
fn set_run_in_background(
    state: State<'_, EngineState>,
    behavior: State<'_, AppBehaviorState>,
    enabled: bool,
) {
    behavior.run_in_background.store(enabled, Ordering::Release);
    state.0.set_run_in_background(enabled);
}

#[tauri::command]
fn hide_to_tray(app: tauri::AppHandle) {
    destroy_main_window_to_tray(&app);
}

#[tauri::command]
async fn quit_app(
    app: tauri::AppHandle,
    state: State<'_, EngineState>,
    behavior: State<'_, AppBehaviorState>,
) -> Result<(), String> {
    behavior.quitting.store(true, Ordering::Release);
    let _ = state.0.disconnect().await;
    app.exit(0);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("failed to build NectAda tokio runtime");
    tauri::async_runtime::set(rt.handle().clone());

    let engine = NectAdaEngine::new();
    let initial_run_in_bg = engine.get_settings().run_in_background;
    let run_in_bg_flag = Arc::new(AtomicBool::new(initial_run_in_bg));
    let quitting_flag = Arc::new(AtomicBool::new(false));
    let emitter_engine = engine.clone();

    let app = tauri::Builder::default()
        .manage(EngineState(engine))
        .manage(AppBehaviorState {
            run_in_background: Arc::clone(&run_in_bg_flag),
            quitting: Arc::clone(&quitting_flag),
            creating_window: Arc::new(AtomicBool::new(false)),
        })
        .manage(UiActivityState::default())
        .setup(move |app| {
            let show_item = MenuItemBuilder::with_id("show", "Open NectAda").build(app)?;
            let hide_item = MenuItemBuilder::with_id("hide", "Hide to Tray").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit NectAda").build(app)?;
            let tray_menu = MenuBuilder::new(app)
                .item(&show_item)
                .item(&hide_item)
                .separator()
                .item(&quit_item)
                .build()?;

            let mut tray_builder = TrayIconBuilder::with_id("nectada-tray")
                .tooltip("NectAda — AV Bridge")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => ensure_main_window(app),
                    "hide" => destroy_main_window_to_tray(app),
                    "quit" => {
                        app.state::<AppBehaviorState>()
                            .quitting
                            .store(true, Ordering::Release);
                        let engine = app.state::<EngineState>().0.clone();
                        let app_handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = engine.disconnect().await;
                            app_handle.exit(0);
                        });
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            let visible = window.is_visible().unwrap_or(false);
                            let minimized = window.is_minimized().unwrap_or(false);
                            let focused = window.is_focused().unwrap_or(false);
                            if visible && !minimized && focused {
                                destroy_main_window_to_tray(app);
                            } else {
                                ensure_main_window(app);
                            }
                        } else {
                            ensure_main_window(app);
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            tray_builder.build(app)?;

            let app_handle = app.handle().clone();
            let ui_state = app.state::<UiActivityState>();
            let ui_wakeup = ui_state.wakeup.clone();
            let ui_active = ui_state.active.clone();
            let telemetry_dirty = ui_state.telemetry_dirty.clone();

            tauri::async_runtime::spawn(async move {
                const TELEMETRY_INTERVAL: Duration = Duration::from_millis(500);
                const FULLSCREEN_TELEMETRY_INTERVAL: Duration = Duration::from_millis(1000);
                const AUDIO_LEVEL_INTERVAL: Duration = Duration::from_millis(50);

                let mut last_telemetry: Option<Instant> = None;
                let mut was_audio_active = false;

                loop {
                    if !is_main_window_active(&app_handle) {
                        ui_active.store(false, Ordering::Release);
                        was_audio_active = false;
                        ui_wakeup.notified().await;
                        last_telemetry = None;
                        continue;
                    }
                    ui_active.store(true, Ordering::Release);

                    let fullscreen_game = nectada_core::settings::is_fullscreen_game_active();
                    let telemetry_interval = if fullscreen_game {
                        FULLSCREEN_TELEMETRY_INTERVAL
                    } else {
                        TELEMETRY_INTERVAL
                    };

                    let now = Instant::now();
                    let dirty = telemetry_dirty.swap(false, Ordering::AcqRel);
                    let due_for_telemetry = last_telemetry
                        .map(|t| now.duration_since(t) >= telemetry_interval)
                        .unwrap_or(true);
                    if dirty || due_for_telemetry {
                        let snapshot = emitter_engine.telemetry();
                        let _ = app_handle.emit("telemetry", &snapshot);
                        last_telemetry = Some(now);
                    }

                    let sleep_dur = if fullscreen_game {
                        was_audio_active = false;
                        last_telemetry
                            .and_then(|t| telemetry_interval.checked_sub(t.elapsed()))
                            .unwrap_or(Duration::ZERO)
                    } else {
                        let levels = emitter_engine.audio_levels();
                        let audio_active =
                            levels.connected && (levels.speaker_active || levels.mic_active);
                        if audio_active {
                            let _ = app_handle.emit("audio-levels", &levels);
                            was_audio_active = true;
                            AUDIO_LEVEL_INTERVAL
                        } else {
                            if was_audio_active {
                                let _ = app_handle.emit("audio-levels", &levels);
                                was_audio_active = false;
                            }
                            last_telemetry
                                .and_then(|t| telemetry_interval.checked_sub(t.elapsed()))
                                .unwrap_or(Duration::ZERO)
                        }
                    };

                    tokio::select! {
                        _ = tokio::time::sleep(sleep_dur) => {}
                        _ = ui_wakeup.notified() => {}
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            let ui = window.app_handle().state::<UiActivityState>();
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let behavior = window.app_handle().state::<AppBehaviorState>();
                    let run_in_bg = behavior.run_in_background.load(Ordering::Acquire);
                    let quitting = behavior.quitting.load(Ordering::Acquire);
                    ui.sleep();
                    if run_in_bg && !quitting {
                        // Let Tauri destroy the WebView2 window natively (avoids WM_CLOSE re-entrancy);
                        // RunEvent::ExitRequested keeps the headless tray daemon alive.
                    } else if !quitting {
                        // Cleanly disconnect (tears down ADB forwards & notifies phone) before exiting.
                        api.prevent_close();
                        behavior.quitting.store(true, Ordering::Release);
                        let engine = window.app_handle().state::<EngineState>().0.clone();
                        let app_handle = window.app_handle().clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = engine.disconnect().await;
                            app_handle.exit(0);
                        });
                    }
                }
                tauri::WindowEvent::Destroyed => {
                    ui.sleep();
                }
                tauri::WindowEvent::Focused(focused) => {
                    if *focused {
                        if window.is_visible().unwrap_or(false)
                            && !window.is_minimized().unwrap_or(false)
                        {
                            ui.wake_if_inactive();
                        }
                    } else if !window.is_visible().unwrap_or(false)
                        || window.is_minimized().unwrap_or(false)
                    {
                        ui.sleep();
                    }
                }
                tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Moved(_) => {
                    if window.is_visible().unwrap_or(false)
                        && !window.is_minimized().unwrap_or(false)
                    {
                        ui.wake_if_inactive();
                    } else {
                        ui.sleep();
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            list_playback_devices,
            list_vbcable_sinks,
            discover_devices,
            connect_usb,
            connect_wifi,
            disconnect,
            list_trusted_devices,
            unpair_device,
            clear_trusted_devices,
            set_speaker_config,
            set_mic_config,
            set_camera_config,
            set_oled_blackout,
            send_latency_impulse,
            run_mic_test,
            get_telemetry,
            get_latest_preview_frame,
            get_latest_preview_frame_raw,
            get_local_pairing_uri,
            get_launch_on_startup,
            set_launch_on_startup,
            get_app_settings,
            set_run_in_background,
            hide_to_tray,
            quit_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building NectAda desktop application");

    let start_in_background = std::env::args().any(|arg| arg == startup::BACKGROUND_ARG);

    app.run(move |app_handle, event| match event {
        tauri::RunEvent::Ready => {
            if !start_in_background {
                ensure_main_window(app_handle);
            }
        }
        tauri::RunEvent::ExitRequested { api, .. } => {
            if !quitting_flag.load(Ordering::Acquire) && run_in_bg_flag.load(Ordering::Acquire) {
                api.prevent_exit();
            }
        }
        _ => {}
    });

    drop(rt);
}
