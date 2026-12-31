import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  AppSettings,
  AudioDeviceInfo,
  AudioLevelSnapshot,
  CameraLens,
  CustomDockMacro,
  DiscoveredDevice,
  DisplayBitratePreset,
  DisplayConfigState,
  DisplayMonitorInfo,
  DisplayResolutionPreset,
  LatencyMode,
  LinkKind,
  PreviewFrame,
  RawPreviewFrame,
  TelemetrySnapshot,
  TrustedDeviceInfo,
  UpdateCheckResult,
  UsbTetherStatus,
  VddStatus,
  VideoCodec,
  VideoPreset,
} from '../types/nectada';

const APP_VERSION = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : '0.1.0';
const MOCK_MACROS_STORAGE_KEY = 'nectada.dock_macros.v1';

const DEFAULT_MOCK_MACROS: CustomDockMacro[] = [
  {
    id: 'default_escape',
    label: 'ESC',
    sublabel: 'KEY',
    accent: 'neutral',
    action: { kind: 'preset', preset: 'escape' },
  },
  {
    id: 'default_snip',
    label: 'SNIP',
    sublabel: 'WIN+SHIFT+S',
    accent: 'neutral',
    action: { kind: 'preset', preset: 'snip' },
  },
  {
    id: 'default_task_view',
    label: 'TASK VIEW',
    sublabel: 'WIN+TAB',
    accent: 'neutral',
    action: { kind: 'preset', preset: 'task_view' },
  },
  {
    id: 'default_emoji',
    label: 'EMOJI',
    sublabel: 'WIN+.',
    accent: 'neutral',
    action: { kind: 'preset', preset: 'emoji' },
  },
  {
    id: 'default_desktop',
    label: 'DESKTOP',
    sublabel: 'WIN+D',
    accent: 'neutral',
    action: { kind: 'preset', preset: 'show_desktop' },
  },
  {
    id: 'default_lock_pc',
    label: 'LOCK PC',
    sublabel: 'WIN+L',
    accent: 'amber',
    action: { kind: 'preset', preset: 'lock_pc' },
  },
];

function cloneMacros(macros: CustomDockMacro[]): CustomDockMacro[] {
  return macros.map((m) => ({
    ...m,
    action:
      m.action.kind === 'hotkey'
        ? { kind: 'hotkey', modifiers: [...m.action.modifiers], key: m.action.key }
        : { ...m.action },
  }));
}

function loadMockMacros(): CustomDockMacro[] {
  try {
    const raw = window.localStorage.getItem(MOCK_MACROS_STORAGE_KEY);
    if (!raw) return cloneMacros(DEFAULT_MOCK_MACROS);
    const parsed = JSON.parse(raw) as CustomDockMacro[];
    if (!Array.isArray(parsed) || parsed.length === 0) {
      return cloneMacros(DEFAULT_MOCK_MACROS);
    }
    return cloneMacros(parsed.slice(0, 8));
  } catch {
    return cloneMacros(DEFAULT_MOCK_MACROS);
  }
}

function saveMockMacros(macros: CustomDockMacro[]): void {
  try {
    window.localStorage.setItem(MOCK_MACROS_STORAGE_KEY, JSON.stringify(macros));
  } catch {
    // Ignore storage quota errors in mock browser mode
  }
}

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
  displayEnabled: false,
  displayUseVirtual: true,
  displayMonitorDeviceName: null as string | null,
  displayResolution: 'fhd16x9' as DisplayResolutionPreset,
  displayFps: 60,
  displayBitrate: 'balanced' as DisplayBitratePreset,
  displayCodec: 'h264' as VideoCodec,
  vddInstalled: true,
  runInBackground: true,
  launchOnStartup: false,
  autoConnectUsbTether: true,
  tetherGuardInstalled: true,
  tetherGuardPaused: false,
  dockMacros: null as CustomDockMacro[] | null,
  probeSeq: 100,
  frameCounter: 0,
};

function getMockDisplayMonitors(): DisplayMonitorInfo[] {
  const monitors: DisplayMonitorInfo[] = [
    {
      device_name: '\\\\.\\DISPLAY1',
      friendly_name: 'AOC 24G4 (Primary)',
      left: 0,
      top: 0,
      width: 1920,
      height: 1080,
      refresh_hz: 180,
      is_primary: true,
      is_virtual: false,
    },
  ];
  if (mockState.vddInstalled) {
    monitors.push({
      device_name: '\\\\.\\DISPLAY2',
      friendly_name: 'Parsec Virtual Display Adapter',
      left: 1920,
      top: 0,
      width: 1920,
      height: 1080,
      refresh_hz: 60,
      is_primary: false,
      is_virtual: true,
    });
  }
  return monitors;
}

function getMockVddStatus(): VddStatus {
  return {
    installed: mockState.vddInstalled,
    adapter_name: mockState.vddInstalled ? 'Parsec Virtual Display Adapter' : null,
    monitors: getMockDisplayMonitors(),
  };
}

function resolveDisplayDimensions(preset: DisplayResolutionPreset): { width: number; height: number } {
  switch (preset) {
    case 'hd16x9':
      return { width: 1280, height: 720 };
    case 'phone20x9':
      return { width: 2160, height: 1080 };
    case 'phone20x9_lite':
      return { width: 1600, height: 720 };
    case 'fhd16x9':
    default:
      return { width: 1920, height: 1080 };
  }
}

function getMockUsbTetherStatus(): UsbTetherStatus {
  const localOnly = mockState.tetherGuardInstalled && !mockState.tetherGuardPaused;
  return {
    guard_installed: mockState.tetherGuardInstalled,
    guard_paused: mockState.tetherGuardPaused,
    adapters: [
      {
        interface_index: 19,
        friendly_name: 'Ethernet 3',
        description: 'Remote NDIS based Internet Sharing Device',
        pc_ip: '192.168.42.10',
        prefix_len: 24,
        phone_ip: '192.168.42.129',
        has_default_gateway: !localOnly,
        interface_metric: localOnly ? 9999 : 25,
      },
    ],
  };
}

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
  const isUsb = mockState.linkKind === 'usb_tether';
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
  const displayActive = active && mockState.displayEnabled;
  const displayDims = resolveDisplayDimensions(mockState.displayResolution);
  const displayKbps = displayActive
    ? mockState.displayBitrate === 'high'
      ? 35000
      : mockState.displayBitrate === 'balanced'
      ? 20000
      : 10000
    : 0;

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
    tx_kbps: (spkActive ? (mockState.speakerPcm24 ? 2304 : 1536) : 0) + displayKbps,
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
    usb_tether_local_only:
      active && mockState.linkKind === 'usb_tether'
        ? mockState.tetherGuardInstalled && !mockState.tetherGuardPaused
        : null,
    app_version: APP_VERSION,
    peer_app_version: active ? APP_VERSION : null,
    version_mismatch: false,
    display_active: displayActive,
    display_fps: displayActive ? mockState.displayFps : 0,
    display_width: displayActive ? displayDims.width : 0,
    display_height: displayActive ? displayDims.height : 0,
    display_encoder: displayActive ? 'HW VCN' : null,
    vdd_installed: mockState.vddInstalled,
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
  const localOnly = mockState.tetherGuardInstalled && !mockState.tetherGuardPaused;
  return [
    {
      name: 'Infinix HOT 60 Pro+ (USB Tether)',
      host: '192.168.42.129',
      port: 49200,
      link_kind: 'usb_tether',
      serial: null,
      local_bind_ip: '192.168.42.10',
      local_only: localOnly,
    },
  ];
}

export async function connectUsbTether(
  host: string,
  port: number,
  localBindIp: string | null,
  pairingPin?: string | null
): Promise<void> {
  const cleanPin = pairingPin?.trim() ? pairingPin.trim() : null;
  if (isTauriRuntime()) {
    return invoke<void>('connect_usb_tether', { host, port, localBindIp, pairingPin: cleanPin });
  }
  mockState.connected = true;
  mockState.linkKind = 'usb_tether';
  mockState.deviceName = `${host} (USB Tether)`;
}

export async function getUsbTetherStatus(): Promise<UsbTetherStatus> {
  if (isTauriRuntime()) {
    return invoke<UsbTetherStatus>('get_usb_tether_status');
  }
  return getMockUsbTetherStatus();
}

export async function installTetherGuard(): Promise<UsbTetherStatus> {
  if (isTauriRuntime()) {
    return invoke<UsbTetherStatus>('install_tether_guard');
  }
  mockState.tetherGuardInstalled = true;
  mockState.tetherGuardPaused = false;
  return getMockUsbTetherStatus();
}

export async function uninstallTetherGuard(): Promise<UsbTetherStatus> {
  if (isTauriRuntime()) {
    return invoke<UsbTetherStatus>('uninstall_tether_guard');
  }
  mockState.tetherGuardInstalled = false;
  mockState.tetherGuardPaused = false;
  return getMockUsbTetherStatus();
}

export async function setAutoConnectUsbTether(enabled: boolean): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_auto_connect_usb_tether', { enabled });
  }
  mockState.autoConnectUsbTether = enabled;
}

export async function setTetherGuardPaused(paused: boolean): Promise<UsbTetherStatus> {
  if (isTauriRuntime()) {
    return invoke<UsbTetherStatus>('set_tether_guard_paused', { paused });
  }
  mockState.tetherGuardPaused = paused;
  return getMockUsbTetherStatus();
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

export async function getVddStatus(): Promise<VddStatus> {
  if (isTauriRuntime()) {
    return invoke<VddStatus>('get_vdd_status');
  }
  return getMockVddStatus();
}

export async function listDisplayMonitors(): Promise<DisplayMonitorInfo[]> {
  if (isTauriRuntime()) {
    return invoke<DisplayMonitorInfo[]>('list_display_monitors');
  }
  return getMockDisplayMonitors();
}

export async function installVddDriver(): Promise<VddStatus> {
  if (isTauriRuntime()) {
    return invoke<VddStatus>('install_vdd_driver');
  }
  mockState.vddInstalled = true;
  return getMockVddStatus();
}

export async function uninstallVddDriver(): Promise<VddStatus> {
  if (isTauriRuntime()) {
    return invoke<VddStatus>('uninstall_vdd_driver');
  }
  mockState.vddInstalled = false;
  return getMockVddStatus();
}

export async function setDisplayConfig(cfg: DisplayConfigState): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>('set_display_config', {
      enabled: cfg.enabled,
      useVirtualDisplay: cfg.useVirtualDisplay,
      monitorDeviceName: cfg.monitorDeviceName,
      resolution: cfg.resolution,
      fps: cfg.fps,
      bitrate: cfg.bitrate,
      codec: cfg.codec,
    });
  }
  mockState.displayEnabled = cfg.enabled;
  mockState.displayUseVirtual = cfg.useVirtualDisplay;
  mockState.displayMonitorDeviceName = cfg.monitorDeviceName;
  mockState.displayResolution = cfg.resolution;
  mockState.displayFps = cfg.fps;
  mockState.displayBitrate = cfg.bitrate;
  mockState.displayCodec = cfg.codec;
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
    display: {
      enabled: mockState.displayEnabled,
      use_virtual_display: mockState.displayUseVirtual,
      monitor_device_name: mockState.displayMonitorDeviceName,
      resolution: mockState.displayResolution,
      fps: mockState.displayFps,
      bitrate: mockState.displayBitrate,
      codec: mockState.displayCodec,
    },
    run_in_background: mockState.runInBackground,
    auto_connect_usb_tether: mockState.autoConnectUsbTether,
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
      display?: Partial<{
        enabled: boolean;
        useVirtualDisplay: boolean;
        monitorDeviceName: string | null;
        resolution: DisplayResolutionPreset;
        fps: number;
        bitrate: DisplayBitratePreset;
        codec: VideoCodec;
      }>;
      runInBackground?: boolean;
      autoConnectUsbTether?: boolean;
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
      display: {
        enabled: parsed.display?.enabled ?? fallback.display!.enabled,
        use_virtual_display:
          parsed.display?.useVirtualDisplay ?? fallback.display!.use_virtual_display,
        monitor_device_name:
          parsed.display?.monitorDeviceName ?? fallback.display!.monitor_device_name,
        resolution: parsed.display?.resolution ?? fallback.display!.resolution,
        fps: parsed.display?.fps ?? fallback.display!.fps,
        bitrate: parsed.display?.bitrate ?? fallback.display!.bitrate,
        codec: parsed.display?.codec ?? fallback.display!.codec,
      },
      run_in_background: parsed.runInBackground ?? fallback.run_in_background,
      auto_connect_usb_tether:
        parsed.autoConnectUsbTether ?? fallback.auto_connect_usb_tether,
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

export async function getDockMacros(): Promise<CustomDockMacro[]> {
  if (isTauriRuntime()) {
    return invoke<CustomDockMacro[]>('get_dock_macros');
  }
  if (!mockState.dockMacros) {
    mockState.dockMacros = loadMockMacros();
  }
  return cloneMacros(mockState.dockMacros);
}

export async function setDockMacros(macros: CustomDockMacro[]): Promise<CustomDockMacro[]> {
  if (isTauriRuntime()) {
    return invoke<CustomDockMacro[]>('set_dock_macros', { macros });
  }
  const sanitized = cloneMacros(macros.slice(0, 8)).map((m, idx) => ({
    ...m,
    id: m.id.trim() || `macro_${idx + 1}`,
    label: m.label.trim().slice(0, 18) || `MACRO ${idx + 1}`,
    sublabel: m.sublabel.trim().slice(0, 20),
  }));
  mockState.dockMacros = sanitized;
  saveMockMacros(sanitized);
  return cloneMacros(sanitized);
}

export async function resetDockMacros(): Promise<CustomDockMacro[]> {
  if (isTauriRuntime()) {
    return invoke<CustomDockMacro[]>('reset_dock_macros');
  }
  const defaults = cloneMacros(DEFAULT_MOCK_MACROS);
  mockState.dockMacros = defaults;
  saveMockMacros(defaults);
  return cloneMacros(defaults);
}

export async function browseMacroApp(): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>('browse_macro_app');
  }
  return 'C:\\Windows\\System32\\notepad.exe';
}

export async function getDiagnosticsReport(): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>('get_diagnostics_report');
  }
  const snap = getMockTelemetry();
  return [
    '=== NectAda Diagnostics Report (Simulated Browser Mode) ===',
    `Timestamp: ${new Date().toISOString()}`,
    `App Version: v${snap.app_version}`,
    `Connected: ${snap.connected}`,
    `Peer Version: ${snap.peer_app_version ?? 'N/A'}`,
    `Version Mismatch: ${snap.version_mismatch}`,
    `Link Kind: ${snap.link_kind ?? 'none'}`,
    `Tether Guard: ${mockState.tetherGuardInstalled ? (mockState.tetherGuardPaused ? 'paused' : 'installed') : 'not_installed'}`,
    `Speaker Active: ${snap.speaker_active} (${snap.sample_rate}Hz / ${snap.bit_depth}-bit)`,
    `Mic Active: ${snap.mic_active}`,
    `Camera Active: ${snap.camera_active} (VCam registered: ${snap.vcam_registered})`,
  ].join('\n');
}

export async function checkForUpdates(): Promise<UpdateCheckResult> {
  if (isTauriRuntime()) {
    return invoke<UpdateCheckResult>('check_for_updates');
  }
  return {
    current_version: APP_VERSION,
    latest_version: APP_VERSION,
    update_available: false,
    release_url: 'https://github.com/walahow/NectAda/releases/latest',
    release_notes_preview: null,
    error: null,
  };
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

export async function subscribeUsbTetherStatus(
  cb: (status: UsbTetherStatus) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<UsbTetherStatus>('usb-tether-changed', (event) => {
      cb(event.payload);
    });
  }
  return () => {};
}

export async function subscribeSettingsChanged(
  cb: (settings: AppSettings) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<AppSettings>('settings-changed', (event) => {
      cb(event.payload);
    });
  }
  return () => {};
}
