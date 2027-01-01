import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { AlertTriangle } from 'lucide-react';
import { AudioPanel } from './components/AudioPanel';
import { CameraPanel } from './components/CameraPanel';
import { DisplayPanel } from './components/DisplayPanel';
import { LinkPanel } from './components/LinkPanel';
import { MacroEditorModal } from './components/MacroEditorModal';
import { TelemetryStrip } from './components/TelemetryStrip';
import { TopNavbar } from './components/TopNavbar';
import { InteractiveGridBackground } from './components/ui/InteractiveGridBackground';
import {
  clearTrustedDevices,
  connectUsbTether,
  disconnect,
  discoverDevices,
  getAppSettings,
  getLatestPreviewFrameRaw,
  getLaunchOnStartup,
  getTelemetry,
  getUsbTetherStatus,
  getVddStatus,
  hideToTray,
  installTetherGuard,
  installVddDriver,
  isTauriRuntime,
  listDisplayMonitors,
  listPlaybackDevices,
  listTrustedDevices,
  listVbcableSinks,
  runMicTest,
  setAutoConnectUsbTether,
  setCameraConfig,
  setDisplayConfig,
  setLaunchOnStartup,
  setMicConfig,
  setRunInBackground,
  setSpeakerConfig,
  setTetherGuardPaused,
  subscribeSettingsChanged,
  subscribeTelemetry,
  subscribeUsbTetherStatus,
  uninstallTetherGuard,
  uninstallVddDriver,
} from './lib/tauriApi';
import type {
  AppSettings,
  AudioDeviceInfo,
  CameraConfigState,
  DiscoveredDevice,
  DisplayConfigState,
  MicConfigState,
  SpeakerConfigState,
  SystemSettingsState,
  TelemetrySnapshot,
  TrustedDeviceInfo,
  UsbTetherStatus,
  VddStatus,
} from './types/nectada';

const GAIN_IPC_THROTTLE_MS = 50;
const SETTINGS_PERSIST_DEBOUNCE_MS = 250;

interface ThrottleSlot<T> {
  lastSentAt: number;
  timerId: number | null;
  pending: T | null;
}

const INITIAL_TELEMETRY: TelemetrySnapshot = {
  connected: false,
  encrypted: false,
  link_kind: null,
  device_id: null,
  device_name: null,
  android_api: null,
  rtt_ms: 0,
  jitter_ms: 0,
  tx_kbps: 0,
  rx_kbps: 0,
  dropped_packets: 0,
  speaker_active: false,
  mic_active: false,
  camera_active: false,
  speaker_peak_l: 0,
  speaker_peak_r: 0,
  mic_peak: 0,
  phone_buffer_ms: 0,
  phone_underruns: 0,
  phone_battery_pct: 0,
  phone_temp_c: 0,
  oled_blackout: false,
  video_fps: 0,
  vcam_registered: false,
  sample_rate: 48_000,
  bit_depth: 24,
  mic_test_state: 'idle',
  usb_tether_local_only: null,
  app_version: typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : '0.1.0',
  peer_app_version: null,
  version_mismatch: false,
};

const INITIAL_USB_TETHER_STATUS: UsbTetherStatus = {
  guard_installed: false,
  guard_paused: false,
  adapters: [],
};

const INITIAL_VDD_STATUS: VddStatus = {
  installed: false,
  adapter_name: null,
  monitors: [],
};

const SETTINGS_STORAGE_KEY = 'nectada.settings.v1';

interface SavedSettings {
  speaker: SpeakerConfigState;
  mic: MicConfigState;
  camera: CameraConfigState;
  display: DisplayConfigState;
  runInBackground: boolean;
  autoConnectUsbTether: boolean;
}

const DEFAULT_SPEAKER: SpeakerConfigState = {
  enabled: true,
  deviceId: null,
  pcm24bit: true,
  latencyMode: 'ultra_game',
  gain: 1.5,
  syncWindowsVolume: true,
};

const DEFAULT_MIC: MicConfigState = {
  enabled: true,
  sinkDeviceId: null,
  gain: 11.9,
  echoGuard: true,
};

const DEFAULT_CAMERA: CameraConfigState = {
  enabled: true,
  preset: 'balanced',
  codec: 'h264',
  lens: 'front',
  torch: false,
  lockAeAf: false,
};

const DEFAULT_DISPLAY: DisplayConfigState = {
  enabled: false,
  useVirtualDisplay: true,
  monitorDeviceName: null,
  resolution: 'fhd16x9',
  fps: 60,
  bitrate: 'balanced',
  codec: 'h264',
};

function defaultSavedSettings(): SavedSettings {
  return {
    speaker: DEFAULT_SPEAKER,
    mic: DEFAULT_MIC,
    camera: DEFAULT_CAMERA,
    display: DEFAULT_DISPLAY,
    runInBackground: true,
    autoConnectUsbTether: true,
  };
}

function fromAppSettings(raw: AppSettings): SavedSettings {
  return {
    speaker: {
      enabled: raw.speaker.enabled,
      deviceId: raw.speaker.device_id,
      pcm24bit: raw.speaker.pcm_24bit,
      latencyMode: raw.speaker.latency_mode,
      gain: raw.speaker.gain,
      syncWindowsVolume: raw.speaker.sync_windows_volume,
    },
    mic: {
      enabled: raw.mic.enabled,
      sinkDeviceId: raw.mic.sink_device_id,
      gain: raw.mic.gain,
      echoGuard: raw.mic.echo_guard,
    },
    camera: {
      enabled: raw.camera.enabled,
      preset: raw.camera.preset,
      codec: raw.camera.codec,
      lens: raw.camera.lens,
      torch: raw.camera.torch,
      lockAeAf: raw.camera.lock_ae_af,
    },
    display: raw.display
      ? {
          enabled: raw.display.enabled,
          useVirtualDisplay: raw.display.use_virtual_display,
          monitorDeviceName: raw.display.monitor_device_name,
          resolution: raw.display.resolution,
          fps: raw.display.fps,
          bitrate: raw.display.bitrate,
          codec: raw.display.codec,
        }
      : DEFAULT_DISPLAY,
    runInBackground: raw.run_in_background,
    autoConnectUsbTether: raw.auto_connect_usb_tether,
  };
}

function loadSavedSettings(): SavedSettings {
  try {
    const raw = window.localStorage.getItem(SETTINGS_STORAGE_KEY);
    if (!raw) {
      return defaultSavedSettings();
    }
    const parsed = JSON.parse(raw) as Partial<SavedSettings>;
    return {
      speaker: { ...DEFAULT_SPEAKER, ...(parsed.speaker ?? {}) },
      mic: { ...DEFAULT_MIC, ...(parsed.mic ?? {}) },
      camera: { ...DEFAULT_CAMERA, ...(parsed.camera ?? {}) },
      display: { ...DEFAULT_DISPLAY, ...(parsed.display ?? {}) },
      runInBackground: parsed.runInBackground ?? true,
      autoConnectUsbTether: parsed.autoConnectUsbTether ?? true,
    };
  } catch {
    return defaultSavedSettings();
  }
}

function persistSettings(settings: SavedSettings): void {
  try {
    window.localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota / private mode failures
  }
}

export function App() {
  const isMockBrowser = !isTauriRuntime();
  const [initialSaved] = useState<SavedSettings>(() =>
    isMockBrowser ? loadSavedSettings() : defaultSavedSettings()
  );
  const [telemetry, setTelemetry] = useState<TelemetrySnapshot>(INITIAL_TELEMETRY);
  const [playbackDevices, setPlaybackDevices] = useState<AudioDeviceInfo[]>([]);
  const [vbcableSinks, setVbcableSinks] = useState<AudioDeviceInfo[]>([]);
  const [devices, setDevices] = useState<DiscoveredDevice[]>([]);
  const [trustedDevices, setTrustedDevices] = useState<TrustedDeviceInfo[]>([]);
  const [usbTetherStatus, setUsbTetherStatus] = useState<UsbTetherStatus>(
    INITIAL_USB_TETHER_STATUS
  );
  const [vddStatus, setVddStatus] = useState<VddStatus>(INITIAL_VDD_STATUS);
  const [scanning, setScanning] = useState(false);
  const [ipcError, setIpcError] = useState<string | null>(null);
  const [macroEditorOpen, setMacroEditorOpen] = useState(false);
  const [versionMismatchDismissed, setVersionMismatchDismissed] = useState(false);

  const [speaker, setSpeaker] = useState<SpeakerConfigState>(initialSaved.speaker);
  const [mic, setMic] = useState<MicConfigState>(initialSaved.mic);
  const [camera, setCamera] = useState<CameraConfigState>(initialSaved.camera);
  const [display, setDisplay] = useState<DisplayConfigState>(initialSaved.display);
  const [runInBackground, setRunInBackgroundState] = useState<boolean>(
    initialSaved.runInBackground
  );
  const [autoConnectUsbTether, setAutoConnectUsbTetherState] = useState<boolean>(
    initialSaved.autoConnectUsbTether
  );
  const [launchOnStartup, setLaunchOnStartupState] = useState<boolean>(false);
  const [windowActive, setWindowActive] = useState<boolean>(
    () => typeof document === 'undefined' || (!document.hidden && document.hasFocus())
  );

  const speakerRef = useRef<SpeakerConfigState>(speaker);
  const micRef = useRef<MicConfigState>(mic);
  const launchOnStartupRef = useRef<boolean>(launchOnStartup);
  const autoConnectUsbTetherRef = useRef<boolean>(autoConnectUsbTether);
  const speakerThrottleRef = useRef<ThrottleSlot<SpeakerConfigState>>({
    lastSentAt: 0,
    timerId: null,
    pending: null,
  });
  const micThrottleRef = useRef<ThrottleSlot<MicConfigState>>({
    lastSentAt: 0,
    timerId: null,
    pending: null,
  });
  const isFirstPersistRef = useRef(true);
  const prevConnectedRef = useRef(false);

  // Reset version mismatch dismissal whenever the device disconnects or reconnects.
  useEffect(() => {
    if (!telemetry.connected || (telemetry.connected && !prevConnectedRef.current)) {
      setVersionMismatchDismissed(false);
    }
    prevConnectedRef.current = telemetry.connected;
  }, [telemetry.connected, telemetry.device_id, telemetry.peer_app_version]);

  useEffect(() => {
    speakerRef.current = speaker;
  }, [speaker]);

  useEffect(() => {
    micRef.current = mic;
  }, [mic]);

  useEffect(() => {
    launchOnStartupRef.current = launchOnStartup;
  }, [launchOnStartup]);

  useEffect(() => {
    autoConnectUsbTetherRef.current = autoConnectUsbTether;
  }, [autoConnectUsbTether]);

  // Pause CSS animations whenever the window loses focus or is hidden (0% idle GPU work in games).
  useEffect(() => {
    const syncActivity = () => {
      setWindowActive(!document.hidden && document.hasFocus());
    };
    window.addEventListener('focus', syncActivity);
    window.addEventListener('blur', syncActivity);
    document.addEventListener('visibilitychange', syncActivity);
    return () => {
      window.removeEventListener('focus', syncActivity);
      window.removeEventListener('blur', syncActivity);
      document.removeEventListener('visibilitychange', syncActivity);
    };
  }, []);

  // Cleanup any pending gain throttle timers on unmount.
  useEffect(() => {
    const spkSlot = speakerThrottleRef.current;
    const micSlot = micThrottleRef.current;
    return () => {
      if (spkSlot.timerId !== null) window.clearTimeout(spkSlot.timerId);
      if (micSlot.timerId !== null) window.clearTimeout(micSlot.timerId);
    };
  }, []);

  // Browser-preview-only localStorage fallback (in Tauri mode, Rust persists settings atomically).
  useEffect(() => {
    if (!isMockBrowser) return;
    if (isFirstPersistRef.current) {
      isFirstPersistRef.current = false;
      return;
    }
    const timer = window.setTimeout(() => {
      persistSettings({ speaker, mic, camera, display, runInBackground, autoConnectUsbTether });
    }, SETTINGS_PERSIST_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [isMockBrowser, speaker, mic, camera, display, runInBackground, autoConnectUsbTether]);

  const refreshDevices = useCallback(async () => {
    setScanning(true);
    try {
      const [found, playback, sinks, trusted, tetherStatus, vdd] = await Promise.all([
        discoverDevices(),
        listPlaybackDevices(),
        listVbcableSinks(),
        listTrustedDevices(),
        getUsbTetherStatus(),
        getVddStatus(),
      ]);
      setDevices(found);
      setPlaybackDevices(playback);
      setVbcableSinks(sinks);
      setTrustedDevices(trusted);
      setUsbTetherStatus(tetherStatus);
      setVddStatus(vdd);
      setMic((prev) => {
        if (sinks.length === 0) return prev;
        const stillValid = prev.sinkDeviceId && sinks.some((s) => s.id === prev.sinkDeviceId);
        return stillValid ? prev : { ...prev, sinkDeviceId: sinks[0].id };
      });
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    } finally {
      setScanning(false);
    }
  }, []);

  useEffect(() => {
    let unlistenTelemetry: (() => void) | undefined;
    let unlistenUsbTether: (() => void) | undefined;
    let unlistenSettings: (() => void) | undefined;
    let mounted = true;

    subscribeTelemetry((snap) => {
      if (mounted) setTelemetry(snap);
    }).then((fn) => {
      if (mounted) unlistenTelemetry = fn;
      else fn();
    });

    subscribeSettingsChanged((raw) => {
      if (!mounted) return;
      const hydrated = fromAppSettings(raw);
      speakerRef.current = hydrated.speaker;
      micRef.current = hydrated.mic;
      autoConnectUsbTetherRef.current = hydrated.autoConnectUsbTether;
      setSpeaker(hydrated.speaker);
      setMic(hydrated.mic);
      setCamera(hydrated.camera);
      setDisplay(hydrated.display);
      setRunInBackgroundState(hydrated.runInBackground);
      setAutoConnectUsbTetherState(hydrated.autoConnectUsbTether);
    }).then((fn) => {
      if (mounted) unlistenSettings = fn;
      else fn();
    });

    subscribeUsbTetherStatus((status) => {
      if (!mounted) return;
      setUsbTetherStatus(status);
      void discoverDevices()
        .then((found) => {
          if (mounted) setDevices(found);
        })
        .catch(() => {});
    }).then((fn) => {
      if (mounted) unlistenUsbTether = fn;
      else fn();
    });

    if (isTauriRuntime()) {
      // Rust engine is the single source of truth so reopening a destroyed tray window
      // reflects live persisted settings immediately without stale localStorage state.
      getAppSettings()
        .then((raw) => {
          if (!mounted) return;
          const hydrated = fromAppSettings(raw);
          speakerRef.current = hydrated.speaker;
          micRef.current = hydrated.mic;
          autoConnectUsbTetherRef.current = hydrated.autoConnectUsbTether;
          setSpeaker(hydrated.speaker);
          setMic(hydrated.mic);
          setCamera(hydrated.camera);
          setDisplay(hydrated.display);
          setRunInBackgroundState(hydrated.runInBackground);
          setAutoConnectUsbTetherState(hydrated.autoConnectUsbTether);
        })
        .catch(() => {});
    } else {
      // Browser-preview mock mode: hydrate mock engine from localStorage.
      void setSpeakerConfig(initialSaved.speaker).catch(() => {});
      void setMicConfig(initialSaved.mic).catch(() => {
        if (initialSaved.mic.enabled) {
          setMic((prev) => ({ ...prev, enabled: false }));
        }
      });
      void setCameraConfig(initialSaved.camera).catch(() => {});
      void setDisplayConfig(initialSaved.display).catch(() => {});
      void setRunInBackground(initialSaved.runInBackground).catch(() => {});
      void setAutoConnectUsbTether(initialSaved.autoConnectUsbTether).catch(() => {});
    }

    getUsbTetherStatus()
      .then((status) => {
        if (mounted) setUsbTetherStatus(status);
      })
      .catch(() => {});

    getVddStatus()
      .then((status) => {
        if (mounted) setVddStatus(status);
      })
      .catch(() => {});

    getTelemetry()
      .then((snap) => {
        if (!mounted) return;
        setTelemetry(snap);
        if (!snap.connected) {
          void refreshDevices();
        } else {
          // Already connected (e.g. reopened tray UI while gaming): skip adb.exe + 800 ms mDNS scan.
          void Promise.all([
            listPlaybackDevices(),
            listVbcableSinks(),
            listTrustedDevices(),
          ])
            .then(([playback, sinks, trusted]) => {
              if (!mounted) return;
              setPlaybackDevices(playback);
              setVbcableSinks(sinks);
              setTrustedDevices(trusted);
            })
            .catch(() => {});
        }
      })
      .catch(() => {
        if (mounted) void refreshDevices();
      });

    getLaunchOnStartup()
      .then((enabled) => {
        if (mounted) setLaunchOnStartupState(enabled);
      })
      .catch(() => {});

    return () => {
      mounted = false;
      unlistenTelemetry?.();
      unlistenUsbTether?.();
      unlistenSettings?.();
    };
  }, [initialSaved, refreshDevices]);

  const handleSpeakerChange = useCallback((next: SpeakerConfigState) => {
    const prev = speakerRef.current;
    speakerRef.current = next;
    setSpeaker(next);
    setIpcError(null);

    const gainOnly =
      prev.enabled === next.enabled &&
      prev.deviceId === next.deviceId &&
      prev.pcm24bit === next.pcm24bit &&
      prev.latencyMode === next.latencyMode &&
      prev.syncWindowsVolume === next.syncWindowsVolume &&
      prev.gain !== next.gain;

    const slot = speakerThrottleRef.current;
    const sendNow = (cfg: SpeakerConfigState) => {
      slot.lastSentAt = performance.now();
      void setSpeakerConfig(cfg).catch((err) => {
        setIpcError(err instanceof Error ? err.message : String(err));
      });
    };

    if (!gainOnly) {
      if (slot.timerId !== null) {
        window.clearTimeout(slot.timerId);
        slot.timerId = null;
      }
      slot.pending = null;
      sendNow(next);
      return;
    }

    const elapsed = performance.now() - slot.lastSentAt;
    if (elapsed >= GAIN_IPC_THROTTLE_MS && slot.timerId === null) {
      sendNow(next);
    } else {
      slot.pending = next;
      if (slot.timerId === null) {
        const delay = Math.max(0, GAIN_IPC_THROTTLE_MS - elapsed);
        slot.timerId = window.setTimeout(() => {
          slot.timerId = null;
          const cfg = slot.pending;
          slot.pending = null;
          if (cfg) sendNow(cfg);
        }, delay);
      }
    }
  }, []);

  const handleMicChange = useCallback((next: MicConfigState) => {
    const prev = micRef.current;
    micRef.current = next;
    setMic(next);
    setIpcError(null);

    const gainOnly =
      prev.enabled === next.enabled &&
      prev.sinkDeviceId === next.sinkDeviceId &&
      prev.echoGuard === next.echoGuard &&
      prev.gain !== next.gain;

    const slot = micThrottleRef.current;
    const sendNow = (cfg: MicConfigState, rollbackTo: MicConfigState | null) => {
      slot.lastSentAt = performance.now();
      void setMicConfig(cfg).catch((err) => {
        if (rollbackTo) {
          micRef.current = rollbackTo;
          setMic(rollbackTo);
        }
        setIpcError(err instanceof Error ? err.message : String(err));
      });
    };

    if (!gainOnly) {
      if (slot.timerId !== null) {
        window.clearTimeout(slot.timerId);
        slot.timerId = null;
      }
      slot.pending = null;
      sendNow(next, prev);
      return;
    }

    const elapsed = performance.now() - slot.lastSentAt;
    if (elapsed >= GAIN_IPC_THROTTLE_MS && slot.timerId === null) {
      sendNow(next, null);
    } else {
      slot.pending = next;
      if (slot.timerId === null) {
        const delay = Math.max(0, GAIN_IPC_THROTTLE_MS - elapsed);
        slot.timerId = window.setTimeout(() => {
          slot.timerId = null;
          const cfg = slot.pending;
          slot.pending = null;
          if (cfg) sendNow(cfg, null);
        }, delay);
      }
    }
  }, []);

  const handleCameraChange = useCallback(async (next: CameraConfigState) => {
    setCamera(next);
    setIpcError(null);
    try {
      await setCameraConfig(next);
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleDisplayChange = useCallback(async (next: DisplayConfigState) => {
    setDisplay(next);
    setIpcError(null);
    try {
      await setDisplayConfig(next);
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleInstallVdd = useCallback(async () => {
    setIpcError(null);
    try {
      const status = await installVddDriver();
      setVddStatus(status);
      setTelemetry(await getTelemetry());
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setIpcError(msg);
      throw err;
    }
  }, []);

  const handleUninstallVdd = useCallback(async () => {
    setIpcError(null);
    try {
      const status = await uninstallVddDriver();
      setVddStatus(status);
      setTelemetry(await getTelemetry());
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setIpcError(msg);
      throw err;
    }
  }, []);

  const handleRefreshMonitors = useCallback(async () => {
    setIpcError(null);
    try {
      const monitors = await listDisplayMonitors();
      setVddStatus((prev) => ({ ...prev, monitors }));
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setIpcError(msg);
      throw err;
    }
  }, []);

  const handleConnectUsbTether = useCallback(
    async (
      host: string,
      port: number,
      localBindIp: string | null,
      pairingPin: string | null
    ) => {
      setIpcError(null);
      await connectUsbTether(host, port, localBindIp, pairingPin);
      setTelemetry(await getTelemetry());
      setTrustedDevices(await listTrustedDevices());
    },
    []
  );

  const handleInstallTetherGuard = useCallback(async () => {
    setIpcError(null);
    try {
      const status = await installTetherGuard();
      setUsbTetherStatus(status);
      const [found, snap] = await Promise.all([discoverDevices(), getTelemetry()]);
      setDevices(found);
      setTelemetry(snap);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setIpcError(msg);
      throw err;
    }
  }, []);

  const handleUninstallTetherGuard = useCallback(async () => {
    setIpcError(null);
    try {
      const status = await uninstallTetherGuard();
      setUsbTetherStatus(status);
      const [found, snap] = await Promise.all([discoverDevices(), getTelemetry()]);
      setDevices(found);
      setTelemetry(snap);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setIpcError(msg);
      throw err;
    }
  }, []);

  const handleToggleAutoConnectUsbTether = useCallback(async (enabled: boolean) => {
    const prev = autoConnectUsbTetherRef.current;
    autoConnectUsbTetherRef.current = enabled;
    setAutoConnectUsbTetherState(enabled);
    setIpcError(null);
    try {
      await setAutoConnectUsbTether(enabled);
    } catch (err) {
      autoConnectUsbTetherRef.current = prev;
      setAutoConnectUsbTetherState(prev);
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleToggleTetherGuardPaused = useCallback(async (paused: boolean) => {
    setIpcError(null);
    const status = await setTetherGuardPaused(paused);
    setUsbTetherStatus(status);
    const [found, snap] = await Promise.all([discoverDevices(), getTelemetry()]);
    setDevices(found);
    setTelemetry(snap);
  }, []);

  const handleClearTrusted = useCallback(async () => {
    setIpcError(null);
    try {
      await clearTrustedDevices();
      setTrustedDevices([]);
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleDisconnect = useCallback(async () => {
    setIpcError(null);
    try {
      await disconnect();
      setTelemetry(await getTelemetry());
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleOpenMacros = useCallback(() => {
    setMacroEditorOpen(true);
  }, []);

  const handleCloseMacros = useCallback(() => {
    setMacroEditorOpen(false);
  }, []);

  const handleRunMicTest = useCallback(async () => {
    setIpcError(null);
    try {
      await runMicTest();
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleToggleRunInBackground = useCallback(async (next: boolean) => {
    setRunInBackgroundState(next);
    setIpcError(null);
    try {
      await setRunInBackground(next);
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleToggleLaunchOnStartup = useCallback(async (next: boolean) => {
    const prev = launchOnStartupRef.current;
    launchOnStartupRef.current = next;
    setLaunchOnStartupState(next);
    setIpcError(null);
    try {
      await setLaunchOnStartup(next);
    } catch (err) {
      launchOnStartupRef.current = prev;
      setLaunchOnStartupState(prev);
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const handleHideToTray = useCallback(async () => {
    try {
      await hideToTray();
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  }, []);

  const systemSettings: SystemSettingsState = useMemo(
    () => ({
      runInBackground,
      launchOnStartup,
    }),
    [runInBackground, launchOnStartup]
  );

  const activeError = ipcError;

  return (
    <div
      className={`relative min-h-screen flex flex-col bg-[#f3f3f6] text-[#18181b]${
        windowActive ? '' : ' window-inactive'
      }`}
    >
      <InteractiveGridBackground />

      <div className="relative z-10 flex flex-1 flex-col">
        <div className="sticky-top-deck">
          <div className="sticky-top-deck-surface">
            <TopNavbar
              telemetry={telemetry}
              isMockBrowser={isMockBrowser}
              systemSettings={systemSettings}
              usbTetherStatus={usbTetherStatus}
              onOpenMacros={handleOpenMacros}
              onDisconnect={handleDisconnect}
              onToggleRunInBackground={handleToggleRunInBackground}
              onToggleLaunchOnStartup={handleToggleLaunchOnStartup}
              onInstallTetherGuard={handleInstallTetherGuard}
              onUninstallTetherGuard={handleUninstallTetherGuard}
              onHideToTray={handleHideToTray}
            />

            {telemetry.connected && telemetry.version_mismatch && !versionMismatchDismissed ? (
              <div
                role="status"
                className="relative z-10 w-full border-b border-amber-300/90 bg-amber-50/95 text-amber-950"
              >
                <div className="mx-auto flex max-w-6xl items-center justify-between gap-3 px-4 md:px-6 py-2">
                  <div className="flex items-center gap-2 min-w-0 font-mono text-[10px] sm:text-[11px] font-semibold tracking-wide leading-snug">
                    <AlertTriangle size={13} className="shrink-0 text-amber-700" aria-hidden="true" />
                    <span>
                      VERSION MISMATCH · PC v{telemetry.app_version} ↔ PHONE v
                      {telemetry.peer_app_version ?? '?'} — Update both apps for full compatibility
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setVersionMismatchDismissed(true)}
                    aria-label="Dismiss version mismatch warning"
                    className="shrink-0 inline-flex h-6 w-6 items-center justify-center border border-amber-400/80 bg-amber-100/80 font-mono text-xs font-bold text-amber-900 hover:bg-amber-200 hover:border-amber-600 transition-colors cursor-pointer"
                  >
                    ×
                  </button>
                </div>
              </div>
            ) : null}

            <TelemetryStrip telemetry={telemetry} />
          </div>
        </div>

        {activeError && (
          <div
            role="alert"
            className="mx-auto mt-3 w-full max-w-6xl px-4 md:px-6"
          >
            <div className="flex items-center justify-between gap-3 border border-red-300 bg-red-50 px-3 py-2 font-mono text-[11px] text-red-700">
              <span>ERR // {activeError}</span>
              <button
                type="button"
                onClick={() => setIpcError(null)}
                className="font-bold uppercase tracking-wider text-red-800 hover:underline cursor-pointer"
              >
                DISMISS
              </button>
            </div>
          </div>
        )}

        <main className="mx-auto w-full max-w-6xl flex-1 px-4 md:px-6 py-6">
          <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
            <div className="lg:col-span-6 space-y-5">
              <LinkPanel
                telemetry={telemetry}
                devices={devices}
                trustedDevices={trustedDevices}
                usbTetherStatus={usbTetherStatus}
                autoConnectUsbTether={autoConnectUsbTether}
                scanning={scanning}
                onScan={refreshDevices}
                onConnectUsbTether={handleConnectUsbTether}
                onInstallTetherGuard={handleInstallTetherGuard}
                onToggleAutoConnectUsbTether={handleToggleAutoConnectUsbTether}
                onToggleTetherGuardPaused={handleToggleTetherGuardPaused}
                onClearTrusted={handleClearTrusted}
              />

              <AudioPanel
                telemetry={telemetry}
                playbackDevices={playbackDevices}
                vbcableSinks={vbcableSinks}
                speaker={speaker}
                mic={mic}
                onSpeakerChange={handleSpeakerChange}
                onMicChange={handleMicChange}
                onRunMicTest={handleRunMicTest}
              />
            </div>

            <div className="lg:col-span-6 space-y-5">
              <CameraPanel
                telemetry={telemetry}
                camera={camera}
                onCameraChange={handleCameraChange}
                fetchPreviewFrame={getLatestPreviewFrameRaw}
              />

              <DisplayPanel
                telemetry={telemetry}
                vddStatus={vddStatus}
                display={display}
                onDisplayChange={handleDisplayChange}
                onInstallVdd={handleInstallVdd}
                onUninstallVdd={handleUninstallVdd}
                onRefreshMonitors={handleRefreshMonitors}
              />
            </div>
          </div>
        </main>
      </div>

      <MacroEditorModal
        open={macroEditorOpen}
        connected={telemetry.connected}
        onClose={handleCloseMacros}
      />
    </div>
  );
}

export default App;
