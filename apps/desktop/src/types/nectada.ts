export type LatencyMode = 'ultra_game' | 'balanced' | 'stable';
export type VideoPreset = 'high' | 'balanced' | 'lite';
export type VideoCodec = 'h264' | 'hevc';
export type CameraLens = 'back_main' | 'back_ultrawide' | 'front';
export type LinkKind = 'usb_tether';
export type DisplayResolutionPreset = 'fhd16x9' | 'hd16x9' | 'phone20x9' | 'phone20x9_lite';
export type DisplayBitratePreset = 'lite' | 'balanced' | 'high';

export interface DisplayMonitorInfo {
  device_name: string;
  friendly_name: string;
  left: number;
  top: number;
  width: number;
  height: number;
  refresh_hz: number;
  is_primary: boolean;
  is_virtual: boolean;
}

export interface VddStatus {
  installed: boolean;
  adapter_name: string | null;
  monitors: DisplayMonitorInfo[];
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  is_default: boolean;
  is_loopback: boolean;
  is_vbcable: boolean;
}

export interface DiscoveredDevice {
  name: string;
  host: string;
  port: number;
  link_kind: LinkKind;
  serial: string | null;
  local_bind_ip?: string | null;
  local_only?: boolean | null;
}

export interface UsbTetherAdapter {
  interface_index: number;
  friendly_name: string;
  description: string;
  pc_ip: string;
  prefix_len: number;
  phone_ip: string | null;
  has_default_gateway: boolean;
  interface_metric: number;
}

export interface UsbTetherStatus {
  guard_installed: boolean;
  guard_paused: boolean;
  adapters: UsbTetherAdapter[];
}

export interface TrustedDeviceInfo {
  device_id: string;
  device_name: string;
  paired_at_unix: number;
}

export interface TelemetrySnapshot {
  connected: boolean;
  encrypted: boolean;
  link_kind: LinkKind | null;
  device_id: string | null;
  device_name: string | null;
  android_api: number | null;
  rtt_ms: number;
  jitter_ms: number;
  tx_kbps: number;
  rx_kbps: number;
  dropped_packets: number;
  speaker_active: boolean;
  mic_active: boolean;
  camera_active: boolean;
  speaker_peak_l: number;
  speaker_peak_r: number;
  mic_peak: number;
  phone_buffer_ms: number;
  phone_underruns: number;
  phone_battery_pct: number;
  phone_temp_c: number;
  oled_blackout: boolean;
  video_fps: number;
  vcam_registered: boolean;
  sample_rate: number;
  bit_depth: number;
  mic_test_state: 'idle' | 'recording' | 'playing';
  usb_tether_local_only?: boolean | null;
  app_version: string;
  peer_app_version: string | null;
  version_mismatch: boolean;
  display_active?: boolean;
  display_fps?: number;
  display_width?: number;
  display_height?: number;
  display_encoder?: string | null;
  vdd_installed?: boolean;
}

export type DockMacroAccent = 'neutral' | 'live' | 'amber' | 'gold';

export type CustomMacroAction =
  | { kind: 'hotkey'; modifiers: string[]; key: string }
  | { kind: 'preset'; preset: string }
  | { kind: 'nectada_toggle'; target: string }
  | { kind: 'app_launch'; path: string };

export interface CustomDockMacro {
  id: string;
  label: string;
  sublabel: string;
  accent: DockMacroAccent;
  action: CustomMacroAction;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string | null;
  update_available: boolean;
  release_url: string;
  release_notes_preview: string | null;
  error: string | null;
}

export interface AudioLevelSnapshot {
  connected: boolean;
  speaker_active: boolean;
  mic_active: boolean;
  speaker_peak_l: number;
  speaker_peak_r: number;
  mic_peak: number;
}

export interface PreviewFrame {
  width: number;
  height: number;
  frame_id: number;
  rgba_base64: string;
}

export interface RawPreviewFrame {
  width: number;
  height: number;
  frame_id: number;
  rgba: Uint8ClampedArray<ArrayBuffer>;
}

export interface SpeakerConfigState {
  enabled: boolean;
  deviceId: string | null;
  pcm24bit: boolean;
  latencyMode: LatencyMode;
  gain: number;
  syncWindowsVolume: boolean;
}

export interface MicConfigState {
  enabled: boolean;
  sinkDeviceId: string | null;
  gain: number;
  echoGuard: boolean;
}

export interface CameraConfigState {
  enabled: boolean;
  preset: VideoPreset;
  codec: VideoCodec;
  lens: CameraLens;
  torch: boolean;
  lockAeAf: boolean;
}

export interface DisplayConfigState {
  enabled: boolean;
  useVirtualDisplay: boolean;
  monitorDeviceName: string | null;
  resolution: DisplayResolutionPreset;
  fps: number;
  bitrate: DisplayBitratePreset;
  codec: VideoCodec;
}

export interface SystemSettingsState {
  runInBackground: boolean;
  launchOnStartup: boolean;
}

export interface AppSpeakerSettings {
  enabled: boolean;
  device_id: string | null;
  pcm_24bit: boolean;
  latency_mode: LatencyMode;
  gain: number;
  sync_windows_volume: boolean;
}

export interface AppMicSettings {
  enabled: boolean;
  sink_device_id: string | null;
  gain: number;
  echo_guard: boolean;
}

export interface AppCameraSettings {
  enabled: boolean;
  preset: VideoPreset;
  codec: VideoCodec;
  lens: CameraLens;
  torch: boolean;
  lock_ae_af: boolean;
}

export interface AppDisplaySettings {
  enabled: boolean;
  use_virtual_display: boolean;
  monitor_device_name: string | null;
  resolution: DisplayResolutionPreset;
  fps: number;
  bitrate: DisplayBitratePreset;
  codec: VideoCodec;
}

export interface AppSettings {
  speaker: AppSpeakerSettings;
  mic: AppMicSettings;
  camera: AppCameraSettings;
  display?: AppDisplaySettings;
  run_in_background: boolean;
  auto_connect_usb_tether: boolean;
}
