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

export interface TelemetrySnapshot {
  connected: boolean;
  link_kind: LinkKind | null;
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

export interface PreviewFrame {
  width: number;
  height: number;
  frame_id: number;
  rgba_base64: string;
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
