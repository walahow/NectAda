import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  AudioDeviceInfo,
  CameraLens,
  DiscoveredDevice,
  LatencyMode,
  LinkKind,
  PreviewFrame,
  TelemetrySnapshot,
  VideoCodec,
  VideoPreset,
} from '../types/nectada';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/* -------------------------------------------------------------------------- */
/* Browser-only interactive mock engine (used when running `vite` in browser) */
/* -------------------------------------------------------------------------- */

const mockState = {
  connected: false,
  linkKind: null as LinkKind | null,
  deviceName: null as string | null,
  oledBlackout: false,
  speakerEnabled: true,
  speakerPcm24: false,
  speakerLatency: 'ultra_game' as LatencyMode,
  speakerGain: 1.0,
  micEnabled: false,
  micGain: 1.0,
  echoGuard: true,
  cameraEnabled: false,
  cameraPreset: 'balanced' as VideoPreset,
  cameraCodec: 'h264' as VideoCodec,
  cameraLens: 'back_main' as CameraLens,
  torch: false,
  lockAeAf: false,
  probeSeq: 100,
  frameCounter: 0,
};

function bytesToBase64(bytes: Uint8Array): string {
  let bin = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    bin += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(bin);
}

function getMockTelemetry(): TelemetrySnapshot {
  const t = performance.now() / 1000;
  const active = mockState.connected;
  const isUsb = mockState.linkKind === 'usb';
  const baseRtt = isUsb ? 14.2 : 26.8;
  const jitter = active ? (isUsb ? 0.6 + Math.sin(t * 2.3) * 0.2 : 1.9 + Math.sin(t * 1.9) * 0.5) : 0;
  const targetBuf =
    mockState.speakerLatency === 'ultra_game'
      ? isUsb
        ? 4.0
        : 10.0
      : mockState.speakerLatency === 'balanced'
      ? isUsb
        ? 8.0
        : 14.0
      : isUsb
      ? 12.0
      : 24.0;

  const spkActive = active && mockState.speakerEnabled;
  const micActive = active && mockState.micEnabled;
  const camActive = active && mockState.cameraEnabled;

  const camKbps = camActive
    ? mockState.cameraPreset === 'high'
      ? 22000
      : mockState.cameraPreset === 'balanced'
      ? 12000
      : 6000
    : 0;

  return {
    connected: active,
    link_kind: active ? mockState.linkKind : null,
    device_name: active ? mockState.deviceName : null,
    android_api: active ? 36 : null,
    rtt_ms: active ? Number((baseRtt + Math.sin(t * 1.5) * 0.8).toFixed(1)) : 0,
    jitter_ms: active ? Number(Math.max(0.2, jitter).toFixed(1)) : 0,
    tx_kbps: spkActive ? (mockState.speakerPcm24 ? 2304 : 1536) : 0,
    rx_kbps: camKbps + (micActive ? 768 : 0),
    dropped_packets: 0,
    speaker_active: spkActive,
    mic_active: micActive,
    camera_active: camActive,
    speaker_peak_l: spkActive ? Math.min(1, (0.34 + 0.26 * Math.abs(Math.sin(t * 5.1))) * mockState.speakerGain) : 0,
    speaker_peak_r: spkActive ? Math.min(1, (0.31 + 0.28 * Math.abs(Math.cos(t * 4.7))) * mockState.speakerGain) : 0,
    mic_peak: micActive ? Math.min(1, (0.22 + 0.24 * Math.abs(Math.sin(t * 6.3))) * mockState.micGain) : 0,
    phone_buffer_ms: active ? Number((targetBuf + Math.cos(t * 2.1) * 0.4).toFixed(1)) : 0,
    phone_underruns: 0,
    phone_battery_pct: active ? 84 : 0,
    phone_temp_c: active ? 33.8 : 0,
    oled_blackout: mockState.oledBlackout,
    video_fps: camActive ? 30 : 0,
    vcam_registered: true,
    sample_rate: 48_000,
    bit_depth: mockState.speakerPcm24 ? 24 : 16,
    mic_test_state: 'idle',
  };
}

function buildMockPreviewFrame(): PreviewFrame | null {
  if (!mockState.connected || !mockState.cameraEnabled) return null;
  const w = 320;
  const h = 180;
  const rgba = new Uint8Array(w * h * 4);
  mockState.frameCounter += 1;
  const phase = mockState.frameCounter * 3;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const idx = (y * w + x) * 4;
      const bar = ((x + phase) >> 4) % 8;
      const luma = 28 + bar * 22;
      const scan = Math.abs(y - ((mockState.frameCounter * 4) % h)) < 2;
      rgba[idx] = scan ? 46 : mockState.torch ? Math.min(255, luma + 30) : luma;
      rgba[idx + 1] = scan ? 184 : luma + 4;
      rgba[idx + 2] = scan ? 70 : luma + 8;
      rgba[idx + 3] = 255;
    }
  }
  return {
    width: w,
    height: h,
    frame_id: mockState.frameCounter,
    rgba_base64: bytesToBase64(rgba),
  };
}

/* -------------------------------------------------------------------------- */
/* Typed IPC Command Wrappers                                                 */
/* -------------------------------------------------------------------------- */

export async function listPlaybackDevices(): Promise<AudioDeviceInfo[]> {
  if (isTauriRuntime()) {
    return invoke<AudioDeviceInfo[]>('list_playback_devices');
  }
  return [
    {
      id: 'wasapi-default',
      name: 'Speakers (Realtek High Definition Audio)',
      is_default: true,
      is_loopback: true,
      is_vbcable: false,
    },
    {
      id: 'wasapi-hdmi',
      name: 'DELL U2723QE (AMD High Definition Audio)',
      is_default: false,
      is_loopback: true,
      is_vbcable: false,
    },
  ];
}

export async function listVbcableSinks(): Promise<AudioDeviceInfo[]> {
  if (isTauriRuntime()) {
    return invoke<AudioDeviceInfo[]>('list_vbcable_sinks');
  }
  return [
    {
      id: 'vbcable-input',
      name: 'CABLE Input (VB-Audio Virtual Cable)',
      is_default: false,
      is_loopback: false,
      is_vbcable: true,
    },
  ];
}

export async function discoverDevices(): Promise<DiscoveredDevice[]> {
  if (isTauriRuntime()) {
    return invoke<DiscoveredDevice[]>('discover_devices');
  }
  return [
    {
      name: 'Pixel 8 Pro (ADB USB)',
      host: '127.0.0.1',
      port: 49200,
      link_kind: 'usb',
      serial: '38241FDJH0042A',
    },
    {
      name: 'Galaxy S24 (5 GHz mDNS)',
      host: '192.168.1.48',
      port: 49200,
      link_kind: 'wifi',
      serial: null,
    },
  ];
}

export async function connectUsb(serial: string | null): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('connect_usb', { serial });
  }
  mockState.connected = true;
  mockState.linkKind = 'usb';
  mockState.deviceName = serial ? `ADB (${serial.slice(0, 8)})` : 'Android USB Device';
}

export async function connectWifi(host: string, port: number): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('connect_wifi', { host, port });
  }
  mockState.connected = true;
  mockState.linkKind = 'wifi';
  mockState.deviceName = `${host}:${port}`;
}

export async function disconnect(): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('disconnect');
  }
  mockState.connected = false;
  mockState.linkKind = null;
  mockState.deviceName = null;
}

export async function setSpeakerConfig(params: {
  enabled: boolean;
  deviceId: string | null;
  pcm24bit: boolean;
  latencyMode: LatencyMode;
  gain: number;
  syncWindowsVolume: boolean;
}): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_speaker_config', {
      enabled: params.enabled,
      deviceId: params.deviceId,
      pcm24bit: params.pcm24bit,
      latencyMode: params.latencyMode,
      gain: params.gain,
      syncWindowsVolume: params.syncWindowsVolume,
    });
  }
  mockState.speakerEnabled = params.enabled;
  mockState.speakerPcm24 = params.pcm24bit;
  mockState.speakerLatency = params.latencyMode;
  mockState.speakerGain = params.gain;
}

export async function setMicConfig(params: {
  enabled: boolean;
  sinkDeviceId: string | null;
  gain: number;
  echoGuard: boolean;
}): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_mic_config', {
      enabled: params.enabled,
      sinkDeviceId: params.sinkDeviceId,
      gain: params.gain,
      echoGuard: params.echoGuard,
    });
  }
  mockState.micEnabled = params.enabled;
  mockState.micGain = params.gain;
  mockState.echoGuard = params.echoGuard;
}

export async function setCameraConfig(params: {
  enabled: boolean;
  preset: VideoPreset;
  codec: VideoCodec;
  lens: CameraLens;
  torch: boolean;
  lockAeAf: boolean;
}): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_camera_config', {
      enabled: params.enabled,
      preset: params.preset,
      codec: params.codec,
      lens: params.lens,
      torch: params.torch,
      lockAeAf: params.lockAeAf,
    });
  }
  mockState.cameraEnabled = params.enabled;
  mockState.cameraPreset = params.preset;
  mockState.cameraCodec = params.codec;
  mockState.cameraLens = params.lens;
  mockState.torch = params.torch;
  mockState.lockAeAf = params.lockAeAf;
}

export async function setOledBlackout(enabled: boolean): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_oled_blackout', { enabled });
  }
  mockState.oledBlackout = enabled;
}

export async function sendLatencyImpulse(): Promise<number> {
  if (isTauriRuntime()) {
    return invoke<number>('send_latency_impulse');
  }
  mockState.probeSeq += 1;
  return mockState.probeSeq;
}

export async function runMicTest(): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('run_mic_test');
  }
  await new Promise((resolve) => setTimeout(resolve, 600));
}

export async function getTelemetry(): Promise<TelemetrySnapshot> {
  if (isTauriRuntime()) {
    return invoke<TelemetrySnapshot>('get_telemetry');
  }
  return getMockTelemetry();
}

export async function getLatestPreviewFrame(): Promise<PreviewFrame | null> {
  if (isTauriRuntime()) {
    return invoke<PreviewFrame | null>('get_latest_preview_frame');
  }
  return buildMockPreviewFrame();
}

export async function getLocalPairingUri(): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('get_local_pairing_uri');
  }
  return 'nectada://192.168.1.20:49200?pin=4920';
}

export async function subscribeTelemetry(
  onSnapshot: (snapshot: TelemetrySnapshot) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<TelemetrySnapshot>('telemetry', (event) => {
      onSnapshot(event.payload);
    });
  }
  const timer = window.setInterval(() => {
    onSnapshot(getMockTelemetry());
  }, 66);
  return () => window.clearInterval(timer);
}
