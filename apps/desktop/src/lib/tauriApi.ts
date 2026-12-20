import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  AppSettings,
  AudioDeviceInfo,
  AudioLevelSnapshot,
  CameraLens,
  DiscoveredDevice,
  LatencyMode,
  LinkKind,
  PreviewFrame,
  RawPreviewFrame,
  TelemetrySnapshot,
  TrustedDeviceInfo,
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
  speakerDeviceId: null as string | null,
  speakerPcm24: true,
  speakerLatency: 'ultra_game' as LatencyMode,
  speakerGain: 1.5,
  speakerSyncWindowsVolume: true,
  micEnabled: true,
  micSinkDeviceId: null as string | null,
  micGain: 11.9,
  echoGuard: true,
  cameraEnabled: true,
  cameraPreset: 'balanced' as VideoPreset,
  cameraCodec: 'h264' as VideoCodec,
  cameraLens: 'front' as CameraLens,
  torch: false,
  lockAeAf: false,
  runInBackground: true,
  launchOnStartup: false,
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
    encrypted: active,
    link_kind: active ? mockState.linkKind : null,
    device_id: active ? 'mock-device-01' : null,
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

function buildMockPreviewFrameRaw(): RawPreviewFrame | null {
  if (!mockState.connected || !mockState.cameraEnabled) return null;
  const w = 320;
  const h = 180;
  const rgba = new Uint8ClampedArray(w * h * 4);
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
    rgba,
  };
}

function buildMockPreviewFrame(): PreviewFrame | null {
  const raw = buildMockPreviewFrameRaw();
  if (!raw) return null;
  return {
    width: raw.width,
    height: raw.height,
    frame_id: raw.frame_id,
    rgba_base64: bytesToBase64(new Uint8Array(raw.rgba.buffer, raw.rgba.byteOffset, raw.rgba.byteLength)),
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

export async function connectUsb(
  serial: string | null,
  pairingPin?: string | null
): Promise<void> {
  const cleanPin = pairingPin?.trim() ? pairingPin.trim() : null;
  if (isTauriRuntime()) {
    return invoke<void>('connect_usb', { serial, pairingPin: cleanPin });
  }
  mockState.connected = true;
  mockState.linkKind = 'usb';
  mockState.deviceName = serial ? `ADB (${serial.slice(0, 8)})` : 'Android USB Device';
}

export async function connectWifi(
  host: string,
  port: number,
  pairingPin?: string | null
): Promise<void> {
  const cleanPin = pairingPin?.trim() ? pairingPin.trim() : null;
  if (isTauriRuntime()) {
    return invoke<void>('connect_wifi', { host, port, pairingPin: cleanPin });
  }
  mockState.connected = true;
  mockState.linkKind = 'wifi';
  mockState.deviceName = `${host}:${port}`;
}

export async function listTrustedDevices(): Promise<TrustedDeviceInfo[]> {
  if (isTauriRuntime()) {
    return invoke<TrustedDeviceInfo[]>('list_trusted_devices');
  }
  return [];
}

export async function unpairDevice(deviceId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('unpair_device', { deviceId });
  }
}

export async function clearTrustedDevices(): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('clear_trusted_devices');
  }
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
  mockState.speakerDeviceId = params.deviceId;
  mockState.speakerPcm24 = params.pcm24bit;
  mockState.speakerLatency = params.latencyMode;
  mockState.speakerGain = params.gain;
  mockState.speakerSyncWindowsVolume = params.syncWindowsVolume;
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
  mockState.micSinkDeviceId = params.sinkDeviceId;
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

export async function getLatestPreviewFrameRaw(): Promise<RawPreviewFrame | null> {
  if (isTauriRuntime()) {
    const buf = await invoke<ArrayBuffer>('get_latest_preview_frame_raw');
    if (!(buf instanceof ArrayBuffer) || buf.byteLength < 16) {
      return null;
    }
    const view = new DataView(buf);
    const width = view.getUint32(0, true);
    const height = view.getUint32(4, true);
    const frame_id = Number(view.getBigUint64(8, true));
    if (width === 0 || height === 0) {
      return null;
    }
    const expectedBytes = width * height * 4;
    if (buf.byteLength - 16 !== expectedBytes) {
      return null;
    }
    const rgba = new Uint8ClampedArray(buf, 16, expectedBytes);
    return { width, height, frame_id, rgba };
  }
  return buildMockPreviewFrameRaw();
}

export async function getLocalPairingUri(): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('get_local_pairing_uri');
  }
  return 'nectada://192.168.1.20:49200';
}

export async function getLaunchOnStartup(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>('get_launch_on_startup');
  }
  return mockState.launchOnStartup;
}

export async function setLaunchOnStartup(enabled: boolean): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_launch_on_startup', { enabled });
  }
  mockState.launchOnStartup = enabled;
}

export async function getAppSettings(): Promise<AppSettings> {
  if (isTauriRuntime()) {
    return invoke<AppSettings>('get_app_settings');
  }
  const fallback: AppSettings = {
    speaker: {
      enabled: mockState.speakerEnabled,
      device_id: mockState.speakerDeviceId,
      pcm_24bit: mockState.speakerPcm24,
      latency_mode: mockState.speakerLatency,
      gain: mockState.speakerGain,
      sync_windows_volume: mockState.speakerSyncWindowsVolume,
    },
    mic: {
      enabled: mockState.micEnabled,
      sink_device_id: mockState.micSinkDeviceId,
      gain: mockState.micGain,
      echo_guard: mockState.echoGuard,
    },
    camera: {
      enabled: mockState.cameraEnabled,
      preset: mockState.cameraPreset,
      codec: mockState.cameraCodec,
      lens: mockState.cameraLens,
      torch: mockState.torch,
      lock_ae_af: mockState.lockAeAf,
    },
    run_in_background: mockState.runInBackground,
  };
  try {
    const raw = window.localStorage.getItem('nectada.settings.v1');
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as {
      speaker?: Partial<{
        enabled: boolean;
        deviceId: string | null;
        pcm24bit: boolean;
        latencyMode: LatencyMode;
        gain: number;
        syncWindowsVolume: boolean;
      }>;
      mic?: Partial<{
        enabled: boolean;
        sinkDeviceId: string | null;
        gain: number;
        echoGuard: boolean;
      }>;
      camera?: Partial<{
        enabled: boolean;
        preset: VideoPreset;
        codec: VideoCodec;
        lens: CameraLens;
        torch: boolean;
        lockAeAf: boolean;
      }>;
      runInBackground?: boolean;
    };
    return {
      speaker: {
        enabled: parsed.speaker?.enabled ?? fallback.speaker.enabled,
        device_id: parsed.speaker?.deviceId ?? fallback.speaker.device_id,
        pcm_24bit: parsed.speaker?.pcm24bit ?? fallback.speaker.pcm_24bit,
        latency_mode: parsed.speaker?.latencyMode ?? fallback.speaker.latency_mode,
        gain: parsed.speaker?.gain ?? fallback.speaker.gain,
        sync_windows_volume:
          parsed.speaker?.syncWindowsVolume ?? fallback.speaker.sync_windows_volume,
      },
      mic: {
        enabled: parsed.mic?.enabled ?? fallback.mic.enabled,
        sink_device_id: parsed.mic?.sinkDeviceId ?? fallback.mic.sink_device_id,
        gain: parsed.mic?.gain ?? fallback.mic.gain,
        echo_guard: parsed.mic?.echoGuard ?? fallback.mic.echo_guard,
      },
      camera: {
        enabled: parsed.camera?.enabled ?? fallback.camera.enabled,
        preset: parsed.camera?.preset ?? fallback.camera.preset,
        codec: parsed.camera?.codec ?? fallback.camera.codec,
        lens: parsed.camera?.lens ?? fallback.camera.lens,
        torch: parsed.camera?.torch ?? fallback.camera.torch,
        lock_ae_af: parsed.camera?.lockAeAf ?? fallback.camera.lock_ae_af,
      },
      run_in_background: parsed.runInBackground ?? fallback.run_in_background,
    };
  } catch {
    return fallback;
  }
}

export async function setRunInBackground(enabled: boolean): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_run_in_background', { enabled });
  }
  mockState.runInBackground = enabled;
}

export async function hideToTray(): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('hide_to_tray');
  }
}

export async function quitApp(): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('quit_app');
  }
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
  }, 500);
  return () => window.clearInterval(timer);
}

export async function subscribeAudioLevels(
  onLevels: (levels: AudioLevelSnapshot) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<AudioLevelSnapshot>('audio-levels', (event) => {
      onLevels(event.payload);
    });
  }
  let wasActive = false;
  const timer = window.setInterval(() => {
    const snap = getMockTelemetry();
    const active = snap.connected && (snap.speaker_active || snap.mic_active);
    if (active || wasActive) {
      onLevels({
        connected: snap.connected,
        speaker_active: snap.speaker_active,
        mic_active: snap.mic_active,
        speaker_peak_l: snap.speaker_peak_l,
        speaker_peak_r: snap.speaker_peak_r,
        mic_peak: snap.mic_peak,
      });
      wasActive = active;
    }
  }, 50);
  return () => window.clearInterval(timer);
}
