mod single_instance;
mod startup;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nectada_core::{
    AppSettings, AudioDeviceInfo, CustomDockMacro, DiscoveredDevice, DisplayMonitorInfo,
    NectAdaEngine, PreviewFrame, TelemetrySnapshot, TrustedDeviceInfo, UpdateCheckResult,
    UsbTetherStatus, VddStatus,
};
use nectada_proto::{
    CameraLens, DisplayBitratePreset, DisplayResolutionPreset, LatencyMode, VideoCodec,
    VideoPreset, CONTROL_PORT,
};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};

struct EngineState(NectAdaEngine);

struct AppBehaviorState {
    run_in_background: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    creating_window: Arc<AtomicBool>,
    suppress_usb_tether_auto: Arc<AtomicBool>,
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
async fn connect_usb_tether(
    state: State<'_, EngineState>,
    behavior: State<'_, AppBehaviorState>,
    ui: State<'_, UiActivityState>,
    host: String,
    port: u16,
    local_bind_ip: Option<String>,
    pairing_pin: Option<String>,
) -> Result<(), String> {
    behavior
        .suppress_usb_tether_auto
        .store(false, Ordering::Release);
    let res = state
        .0
        .connect_usb_tether(host, port, local_bind_ip, pairing_pin)
        .await
        .map_err(map_err);
    ui.notify_state_changed();
    res
}

#[tauri::command]
async fn get_usb_tether_status(state: State<'_, EngineState>) -> Result<UsbTetherStatus, String> {
    let engine = state.0.clone();
    tokio::task::spawn_blocking(move || engine.usb_tether_status())
        .await
        .map_err(|e| format!("USB tether status task failed: {e}"))
}

#[tauri::command]
async fn install_tether_guard(
    app: tauri::AppHandle,
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
) -> Result<UsbTetherStatus, String> {
    let engine = state.0.clone();
    let status = tokio::task::spawn_blocking(move || engine.install_tether_guard())
        .await
        .map_err(|e| format!("tether guard install task failed: {e}"))?
        .map_err(map_err)?;
    let _ = app.emit("usb-tether-changed", &status);
    ui.notify_state_changed();
    Ok(status)
}

#[tauri::command]
async fn uninstall_tether_guard(
    app: tauri::AppHandle,
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
) -> Result<UsbTetherStatus, String> {
    let engine = state.0.clone();
    let status = tokio::task::spawn_blocking(move || engine.uninstall_tether_guard())
        .await
        .map_err(|e| format!("tether guard uninstall task failed: {e}"))?
        .map_err(map_err)?;
    let _ = app.emit("usb-tether-changed", &status);
    ui.notify_state_changed();
    Ok(status)
}

#[tauri::command]
fn set_auto_connect_usb_tether(
    state: State<'_, EngineState>,
    behavior: State<'_, AppBehaviorState>,
    enabled: bool,
) {
    if enabled {
        behavior
            .suppress_usb_tether_auto
            .store(false, Ordering::Release);
    }
    state.0.set_auto_connect_usb_tether(enabled);
}

#[tauri::command]
async fn set_tether_guard_paused(
    app: tauri::AppHandle,
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    paused: bool,
) -> Result<UsbTetherStatus, String> {
    let engine = state.0.clone();
    let status = tokio::task::spawn_blocking(move || engine.set_tether_guard_paused(paused))
        .await
        .map_err(|e| format!("tether guard pause task failed: {e}"))?
        .map_err(map_err)?;
    let _ = app.emit("usb-tether-changed", &status);
    ui.notify_state_changed();
    Ok(status)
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
    behavior: State<'_, AppBehaviorState>,
    ui: State<'_, UiActivityState>,
) -> Result<(), String> {
    behavior
        .suppress_usb_tether_auto
        .store(true, Ordering::Release);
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
async fn get_vdd_status(state: State<'_, EngineState>) -> Result<VddStatus, String> {
    let engine = state.0.clone();
    tokio::task::spawn_blocking(move || engine.get_vdd_status())
        .await
        .map_err(|e| format!("VDD status task failed: {e}"))
}

#[tauri::command]
async fn list_display_monitors(
    state: State<'_, EngineState>,
) -> Result<Vec<DisplayMonitorInfo>, String> {
    let engine = state.0.clone();
    tokio::task::spawn_blocking(move || engine.list_display_monitors())
        .await
        .map_err(|e| format!("display monitor enumeration task failed: {e}"))
}

#[tauri::command]
async fn install_vdd_driver(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
) -> Result<VddStatus, String> {
    let engine = state.0.clone();
    let status = tokio::task::spawn_blocking(move || engine.install_vdd_driver())
        .await
        .map_err(|e| format!("VDD install task failed: {e}"))?
        .map_err(map_err)?;
    ui.notify_state_changed();
    Ok(status)
}

#[tauri::command]
async fn uninstall_vdd_driver(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
) -> Result<VddStatus, String> {
    let engine = state.0.clone();
    let status = tokio::task::spawn_blocking(move || engine.uninstall_vdd_driver())
        .await
        .map_err(|e| format!("VDD uninstall task failed: {e}"))?
        .map_err(map_err)?;
    ui.notify_state_changed();
    Ok(status)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn set_display_config(
    state: State<'_, EngineState>,
    ui: State<'_, UiActivityState>,
    enabled: bool,
    use_virtual_display: bool,
    monitor_device_name: Option<String>,
    resolution: DisplayResolutionPreset,
    fps: u32,
    bitrate: DisplayBitratePreset,
    codec: VideoCodec,
) -> Result<(), String> {
    let res = state
        .0
        .set_display_config(
            enabled,
            use_virtual_display,
            monitor_device_name,
            resolution,
            fps,
            bitrate,
            codec,
        )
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
fn get_dock_macros(state: State<'_, EngineState>) -> Vec<CustomDockMacro> {
    state.0.get_dock_macros()
}

#[tauri::command]
fn set_dock_macros(
    state: State<'_, EngineState>,
    macros: Vec<CustomDockMacro>,
) -> Result<Vec<CustomDockMacro>, String> {
    state.0.set_dock_macros(macros).map_err(map_err)
}

#[tauri::command]
fn reset_dock_macros(state: State<'_, EngineState>) -> Result<Vec<CustomDockMacro>, String> {
    state.0.reset_dock_macros().map_err(map_err)
}

#[tauri::command]
async fn browse_macro_app() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(nectada_core::dock::browse_macro_app)
        .await
        .map_err(|e| format!("file picker task failed: {e}"))
}

#[tauri::command]
async fn get_diagnostics_report(state: State<'_, EngineState>) -> Result<String, String> {
    let engine = state.0.clone();
    tokio::task::spawn_blocking(move || engine.diagnostics_report())
        .await
        .map_err(|e| format!("diagnostics report task failed: {e}"))
}

#[tauri::command]
async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    tokio::task::spawn_blocking(|| {
        nectada_core::dock::check_github_latest_release(env!("CARGO_PKG_VERSION"))
    })
    .await
    .map_err(|e| format!("update check task failed: {e}"))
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
    let start_in_background = std::env::args().any(|arg| arg == startup::BACKGROUND_ARG);
    let Some(single_instance_guard) = single_instance::acquire_or_notify(!start_in_background)
    else {
        return;
    };
    let show_notifier = single_instance_guard.notifier();
    let single_instance_holder = Arc::new(std::sync::Mutex::new(Some(single_instance_guard)));
    let setup_single_instance = Arc::clone(&single_instance_holder);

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
    let suppress_usb_tether_auto = Arc::new(AtomicBool::new(false));
    let emitter_engine = engine.clone();
    let watcher_engine = engine.clone();
    let watcher_suppress = Arc::clone(&suppress_usb_tether_auto);

    let app = tauri::Builder::default()
        .manage(EngineState(engine))
        .manage(AppBehaviorState {
            run_in_background: Arc::clone(&run_in_bg_flag),
            quitting: Arc::clone(&quitting_flag),
            creating_window: Arc::new(AtomicBool::new(false)),
            suppress_usb_tether_auto: Arc::clone(&suppress_usb_tether_auto),
        })
        .manage(UiActivityState::default())
        .setup(move |app| {
            let focus_app = app.handle().clone();
            let focus_listener = show_notifier.start_listener(move || {
                let target = focus_app.clone();
                let _ = focus_app.run_on_main_thread(move || {
                    ensure_main_window(&target);
                });
            });
            if let Ok(mut guard) = setup_single_instance.lock() {
                if let Some(ref mut g) = *guard {
                    g.attach_listener(focus_listener);
                }
            }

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
                let mut last_remote_settings_rev = emitter_engine.remote_settings_revision();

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

                    let cur_remote_rev = emitter_engine.remote_settings_revision();
                    let remote_changed = cur_remote_rev != last_remote_settings_rev;
                    if remote_changed {
                        last_remote_settings_rev = cur_remote_rev;
                        let settings = emitter_engine.get_settings();
                        let _ = app_handle.emit("settings-changed", &settings);
                    }

                    let now = Instant::now();
                    let dirty = telemetry_dirty.swap(false, Ordering::AcqRel) || remote_changed;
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

            // Lightweight USB Tether plug-in & auto-connect watcher (runs only when disconnected
            // or UI window is open; 0% overhead during active fullscreen gaming sessions).
            let tether_app = app.handle().clone();
            let tether_ui_dirty = app.state::<UiActivityState>().telemetry_dirty.clone();
            let tether_ui_wakeup = app.state::<UiActivityState>().wakeup.clone();
            let tether_ui_active = app.state::<UiActivityState>().active.clone();
            tauri::async_runtime::spawn(async move {
                const IDLE_POLL: Duration = Duration::from_secs(2);
                const CONNECTED_POLL: Duration = Duration::from_secs(5);
                const RETRY_BACKOFF: Duration = Duration::from_secs(6);

                let mut last_status: Option<UsbTetherStatus> = None;
                let mut last_attempt: Option<(String, Instant)> = None;
                let mut prev_connected = false;

                loop {
                    let connected = watcher_engine.telemetry().connected;
                    let window_active = is_main_window_active(&tether_app);
                    let auto_enabled = watcher_engine.get_settings().auto_connect_usb_tether;

                    if prev_connected && !connected {
                        // Session dropped (watchdog, cable reset, or manual DROP): immediately
                        // refresh UI telemetry and clear retry backoff so auto-connect recovers fast.
                        tether_ui_dirty.store(true, Ordering::Release);
                        if tether_ui_active.load(Ordering::Acquire) {
                            tether_ui_wakeup.notify_one();
                        }
                        last_attempt = None;
                    }
                    prev_connected = connected;

                    if connected {
                        // While already connected, only refresh tether guard status if window is visible.
                        if window_active {
                            let eng = watcher_engine.clone();
                            if let Ok(status) =
                                tokio::task::spawn_blocking(move || eng.usb_tether_status()).await
                            {
                                if last_status.as_ref() != Some(&status) {
                                    last_status = Some(status.clone());
                                    let _ = tether_app.emit("usb-tether-changed", &status);
                                }
                            }
                        }
                        tokio::time::sleep(IDLE_POLL).await;
                        continue;
                    }

                    if !window_active && !auto_enabled {
                        tokio::time::sleep(CONNECTED_POLL).await;
                        continue;
                    }

                    let eng = watcher_engine.clone();
                    let status = match tokio::task::spawn_blocking(move || eng.usb_tether_status())
                        .await
                    {
                        Ok(s) => s,
                        Err(_) => {
                            tokio::time::sleep(IDLE_POLL).await;
                            continue;
                        }
                    };

                    if status.adapters.is_empty() {
                        // Cable unplugged or USB Tethering turned off: re-arm auto-connect for next plug-in.
                        watcher_suppress.store(false, Ordering::Release);
                        last_attempt = None;
                    }

                    if last_status.as_ref() != Some(&status) {
                        last_status = Some(status.clone());
                        if window_active {
                            let _ = tether_app.emit("usb-tether-changed", &status);
                        }
                    }

                    if auto_enabled
                        && !watcher_suppress.load(Ordering::Acquire)
                        && watcher_engine.has_trusted_devices()
                    {
                        if let Some(adapter) = status.adapters.iter().find(|a| a.phone_ip.is_some())
                        {
                            if let Some(phone_ip) = adapter.phone_ip.clone() {
                                let in_backoff = last_attempt
                                    .as_ref()
                                    .map(|(ip, t)| *ip == phone_ip && t.elapsed() < RETRY_BACKOFF)
                                    .unwrap_or(false);
                                if !in_backoff {
                                    last_attempt = Some((phone_ip.clone(), Instant::now()));
                                    let res = watcher_engine
                                        .connect_usb_tether(
                                            phone_ip,
                                            CONTROL_PORT,
                                            Some(adapter.pc_ip.clone()),
                                            None,
                                        )
                                        .await;
                                    if res.is_ok() {
                                        tether_ui_dirty.store(true, Ordering::Release);
                                        if tether_ui_active.load(Ordering::Acquire) {
                                            tether_ui_wakeup.notify_one();
                                        }
                                    }
                                }
                            }
                        }
                    }

                    tokio::time::sleep(IDLE_POLL).await;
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
            connect_usb_tether,
            get_usb_tether_status,
            install_tether_guard,
            uninstall_tether_guard,
            set_auto_connect_usb_tether,
            set_tether_guard_paused,
            disconnect,
            list_trusted_devices,
            unpair_device,
            clear_trusted_devices,
            set_speaker_config,
            set_mic_config,
            set_camera_config,
            get_vdd_status,
            list_display_monitors,
            install_vdd_driver,
            uninstall_vdd_driver,
            set_display_config,
            set_oled_blackout,
            send_latency_impulse,
            run_mic_test,
            get_telemetry,
            get_latest_preview_frame,
            get_latest_preview_frame_raw,
            get_launch_on_startup,
            set_launch_on_startup,
            get_app_settings,
            get_dock_macros,
            set_dock_macros,
            reset_dock_macros,
            browse_macro_app,
            get_diagnostics_report,
            check_for_updates,
            set_run_in_background,
            hide_to_tray,
            quit_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building NectAda desktop application");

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
    drop(single_instance_holder);
}
