import { useCallback, useEffect, useState } from 'react';
import { AudioPanel } from './components/AudioPanel';
import { CameraPanel } from './components/CameraPanel';
import { LinkPanel } from './components/LinkPanel';
import { TelemetryStrip } from './components/TelemetryStrip';
import { TopNavbar } from './components/TopNavbar';
import { InteractiveGridBackground } from './components/ui/InteractiveGridBackground';
import {
  connectUsb,
  connectWifi,
  disconnect,
  discoverDevices,
  getLatestPreviewFrame,
  getLocalPairingUri,
  getTelemetry,
  isTauriRuntime,
  listPlaybackDevices,
  listVbcableSinks,
  runMicTest,
  sendLatencyImpulse,
  setCameraConfig,
  setMicConfig,
  setOledBlackout,
  setSpeakerConfig,
  subscribeTelemetry,
} from './lib/tauriApi';
import type {
  AudioDeviceInfo,
  CameraConfigState,
  DiscoveredDevice,
  MicConfigState,
  SpeakerConfigState,
  TelemetrySnapshot,
} from './types/nectada';

const INITIAL_TELEMETRY: TelemetrySnapshot = {
  connected: false,
  link_kind: null,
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
};

const SETTINGS_STORAGE_KEY = 'nectada.settings.v1';

interface SavedSettings {
  speaker: SpeakerConfigState;
  mic: MicConfigState;
  camera: CameraConfigState;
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

function loadSavedSettings(): SavedSettings {
  try {
    const raw = window.localStorage.getItem(SETTINGS_STORAGE_KEY);
    if (!raw) {
      return { speaker: DEFAULT_SPEAKER, mic: DEFAULT_MIC, camera: DEFAULT_CAMERA };
    }
    const parsed = JSON.parse(raw) as Partial<SavedSettings>;
    return {
      speaker: { ...DEFAULT_SPEAKER, ...(parsed.speaker ?? {}) },
      mic: { ...DEFAULT_MIC, ...(parsed.mic ?? {}) },
      camera: { ...DEFAULT_CAMERA, ...(parsed.camera ?? {}) },
    };
  } catch {
    return { speaker: DEFAULT_SPEAKER, mic: DEFAULT_MIC, camera: DEFAULT_CAMERA };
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
  const [initialSaved] = useState<SavedSettings>(() => loadSavedSettings());
  const [telemetry, setTelemetry] = useState<TelemetrySnapshot>(INITIAL_TELEMETRY);
  const [playbackDevices, setPlaybackDevices] = useState<AudioDeviceInfo[]>([]);
  const [vbcableSinks, setVbcableSinks] = useState<AudioDeviceInfo[]>([]);
  const [devices, setDevices] = useState<DiscoveredDevice[]>([]);
  const [scanning, setScanning] = useState(false);
  const [pairingUri, setPairingUri] = useState('nectada://127.0.0.1:49200?pin=4920');
  const [ipcError, setIpcError] = useState<string | null>(null);

  const [speaker, setSpeaker] = useState<SpeakerConfigState>(initialSaved.speaker);
  const [mic, setMic] = useState<MicConfigState>(initialSaved.mic);
  const [camera, setCamera] = useState<CameraConfigState>(initialSaved.camera);

  // Automatically remember current Speaker, Mic, and Camera settings as the default on next launch.
  useEffect(() => {
    persistSettings({ speaker, mic, camera });
  }, [speaker, mic, camera]);

  const isMockBrowser = !isTauriRuntime();

  const refreshDevices = useCallback(async () => {
    setScanning(true);
    try {
      const [found, playback, sinks] = await Promise.all([
        discoverDevices(),
        listPlaybackDevices(),
        listVbcableSinks(),
      ]);
      setDevices(found);
      setPlaybackDevices(playback);
      setVbcableSinks(sinks);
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
    let unlisten: (() => void) | undefined;
    let mounted = true;

    getTelemetry()
      .then((snap) => {
        if (mounted) setTelemetry(snap);
      })
      .catch(() => {});

    subscribeTelemetry((snap) => {
      if (mounted) setTelemetry(snap);
    }).then((fn) => {
      if (mounted) unlisten = fn;
      else fn();
    });

    refreshDevices();
    // Push saved settings into Rust engine on startup so your last config applies immediately on connect.
    void setSpeakerConfig(initialSaved.speaker).catch(() => {});
    void setMicConfig(initialSaved.mic).catch(() => {
      // If saved mic sink conflicts or VB-Cable is unavailable on startup, safely revert enabled flag.
      if (initialSaved.mic.enabled) {
        setMic((prev) => ({ ...prev, enabled: false }));
      }
    });
    void setCameraConfig(initialSaved.camera).catch(() => {});
    getLocalPairingUri()
      .then((uri) => {
        if (mounted) setPairingUri(uri);
      })
      .catch(() => {});

    return () => {
      mounted = false;
      unlisten?.();
    };
  }, [refreshDevices]);

  const handleSpeakerChange = async (next: SpeakerConfigState) => {
    setSpeaker(next);
    setIpcError(null);
    try {
      await setSpeakerConfig(next);
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleMicChange = async (next: MicConfigState) => {
    const prev = mic;
    setMic(next);
    setIpcError(null);
    try {
      await setMicConfig(next);
    } catch (err) {
      setMic(prev);
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCameraChange = async (next: CameraConfigState) => {
    setCamera(next);
    setIpcError(null);
    try {
      await setCameraConfig(next);
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleConnectUsb = async (serial: string | null) => {
    setIpcError(null);
    await connectUsb(serial);
    setTelemetry(await getTelemetry());
  };

  const handleConnectWifi = async (host: string, port: number) => {
    setIpcError(null);
    await connectWifi(host, port);
    setTelemetry(await getTelemetry());
  };

  const handleDisconnect = async () => {
    setIpcError(null);
    try {
      await disconnect();
      setTelemetry(await getTelemetry());
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleToggleOled = async (next: boolean) => {
    setIpcError(null);
    try {
      await setOledBlackout(next);
      setTelemetry(await getTelemetry());
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleRunMicTest = async () => {
    setIpcError(null);
    try {
      await runMicTest();
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleOpenQr = async () => {
    try {
      setPairingUri(await getLocalPairingUri());
    } catch (err) {
      setIpcError(err instanceof Error ? err.message : String(err));
    }
  };

  const activeError = ipcError;

  return (
    <div className="relative min-h-screen flex flex-col bg-[#f5f5f7] text-[#18181b]">
      <InteractiveGridBackground />

      <div className="relative z-10 flex flex-1 flex-col">
        <TopNavbar
          telemetry={telemetry}
          isMockBrowser={isMockBrowser}
          onToggleOledBlackout={handleToggleOled}
          onDisconnect={handleDisconnect}
        />

        <TelemetryStrip telemetry={telemetry} onPingImpulse={sendLatencyImpulse} />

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
                scanning={scanning}
                pairingUri={pairingUri}
                onScan={refreshDevices}
                onConnectUsb={handleConnectUsb}
                onConnectWifi={handleConnectWifi}
                onOpenQrRequest={handleOpenQr}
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

            <div className="lg:col-span-6">
              <CameraPanel
                telemetry={telemetry}
                camera={camera}
                onCameraChange={handleCameraChange}
                fetchPreviewFrame={getLatestPreviewFrame}
              />
            </div>
          </div>
        </main>
      </div>
    </div>
  );
}

export default App;
