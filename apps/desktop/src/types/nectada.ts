export type LatencyMode = 'ultra_game' | 'balanced' | 'stable';
export type VideoPreset = 'high' | 'balanced' | 'lite';
export type VideoCodec = 'h264' | 'hevc';
export type CameraLens = 'back_main' | 'back_ultrawide' | 'front';
export type LinkKind = 'usb' | 'wifi';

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

export interface AppSettings {
  speaker: AppSpeakerSettings;
  mic: AppMicSettings;
  camera: AppCameraSettings;
  run_in_background: boolean;
}
