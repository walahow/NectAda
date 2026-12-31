import { memo, useId, useState } from 'react';
import { Download, Monitor, RefreshCw, Trash2 } from 'lucide-react';
import type {
  DisplayBitratePreset,
  DisplayConfigState,
  DisplayResolutionPreset,
  TelemetrySnapshot,
  VddStatus,
  VideoCodec,
} from '../types/nectada';
import { DraftingFrame } from './ui/DraftingFrame';
import { HydeSwitch } from './ui/HydeSwitch';

interface DisplayPanelProps {
  telemetry: TelemetrySnapshot;
  vddStatus: VddStatus;
  display: DisplayConfigState;
  onDisplayChange: (next: DisplayConfigState) => void;
  onInstallVdd: () => Promise<void>;
  onUninstallVdd: () => Promise<void>;
  onRefreshMonitors: () => Promise<void>;
}

const RESOLUTIONS: { value: DisplayResolutionPreset; label: string; sub: string }[] = [
  { value: 'fhd16x9', label: '1080P 16:9', sub: '1920×1080' },
  { value: 'hd16x9', label: '720P 16:9', sub: '1280×720' },
  { value: 'phone20x9', label: '2400×1080 20:9', sub: 'Phone Full' },
  { value: 'phone20x9_lite', label: '1600×720 20:9', sub: 'Phone Lite' },
];

const FPS_OPTIONS: { value: number; label: string }[] = [
  { value: 60, label: '60 FPS' },
  { value: 30, label: '30 FPS' },
];

const BITRATES: { value: DisplayBitratePreset; label: string }[] = [
  { value: 'lite', label: '10M' },
  { value: 'balanced', label: '20M' },
  { value: 'high', label: '35M' },
];

const CODECS: { value: VideoCodec; label: string }[] = [
  { value: 'h264', label: 'H.264' },
  { value: 'hevc', label: 'HEVC' },
];

export const DisplayPanel = memo(function DisplayPanel({
  telemetry,
  vddStatus,
  display,
  onDisplayChange,
  onInstallVdd,
  onUninstallVdd,
  onRefreshMonitors,
}: DisplayPanelProps) {
  const [vddBusy, setVddBusy] = useState<'install' | 'uninstall' | null>(null);
  const [refreshingMonitors, setRefreshingMonitors] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const monitorSelectId = useId();

  const isDisplayLive = Boolean(telemetry.connected && telemetry.display_active);
  const showMonitorSelector = !display.useVirtualDisplay || !vddStatus.installed;

  const liveFps = Math.round(telemetry.display_fps ?? display.fps);
  const liveEncoder = telemetry.display_encoder?.trim() || null;

  const statusPill = isDisplayLive
    ? {
        label: `LIVE · ${liveFps} FPS${liveEncoder ? ` · ${liveEncoder}` : ''}`,
        badgeClass: 'border-[#2eb846]/50 bg-[#2eb846]/10 text-[#1d7a2e]',
        dotClass: 'bg-[#2eb846]',
      }
    : telemetry.connected
    ? {
        label: 'STANDBY',
        badgeClass: 'border-zinc-300 bg-zinc-50 text-zinc-600',
        dotClass: 'bg-zinc-400',
      }
    : {
        label: 'OFFLINE',
        badgeClass: 'border-zinc-200 bg-zinc-50 text-zinc-400',
        dotClass: 'bg-zinc-300',
      };

  const handleInstall = async () => {
    setErrorMsg(null);
    setVddBusy('install');
    try {
      await onInstallVdd();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setVddBusy(null);
    }
  };

  const handleUninstall = async () => {
    setErrorMsg(null);
    setVddBusy('uninstall');
    try {
      await onUninstallVdd();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setVddBusy(null);
    }
  };

  const handleRefreshMonitors = async () => {
    setErrorMsg(null);
    setRefreshingMonitors(true);
    try {
      await onRefreshMonitors();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setRefreshingMonitors(false);
    }
  };

  return (
    <DraftingFrame>
      <section
        aria-labelledby="display-panel-heading"
        className="relative overflow-hidden border border-zinc-200 bg-white p-4 space-y-4"
      >
        <div className="pointer-events-none absolute right-0 bottom-0 h-20 w-24 bayer-dither-fade" />

        {/* Header */}
        <div className="relative z-10 flex items-start justify-between gap-3 pb-3 border-b border-zinc-100">
          <div className="flex items-start gap-2.5">
            <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center border border-zinc-200 bg-zinc-50 text-zinc-900">
              <Monitor size={14} aria-hidden="true" />
            </div>
            <div>
              <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-zinc-400">
                // PHASE_04 · DXGI_VDD
              </p>
              <h2
                id="display-panel-heading"
                className="text-sm font-bold tracking-tight text-zinc-900"
              >
                EXTENDED DISPLAY // USB
              </h2>
            </div>
          </div>

          <div className="flex items-center gap-2.5">
            <span
              className={`hidden sm:inline-flex items-center gap-1.5 border px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider tabular-nums ${statusPill.badgeClass}`}
            >
              <span aria-hidden="true" className={`h-1.5 w-1.5 ${statusPill.dotClass}`} />
              {statusPill.label}
            </span>
            <HydeSwitch
              label="Enable USB extended display"
              checked={display.enabled}
              onChange={(enabled) => onDisplayChange({ ...display, enabled })}
            />
          </div>
        </div>

        {/* Virtual Display Driver (Parsec VDD) Card */}
        <div className="relative z-10 border border-zinc-200 bg-zinc-50/70 px-3 py-2.5 space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            {vddStatus.installed ? (
              <>
                <span className="inline-flex items-center gap-1.5 border border-[#2eb846]/50 bg-[#2eb846]/10 px-2 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-[#1d7a2e]">
                  <span aria-hidden="true" className="h-1.5 w-1.5 bg-[#2eb846]" />
                  PARSEC VDD READY · AUTO HOT-PLUG
                </span>
                <button
                  type="button"
                  disabled={vddBusy !== null}
                  onClick={() => void handleUninstall()}
                  className="inline-flex items-center gap-1.5 h-6 px-2 rounded-none border border-zinc-300 bg-white font-mono text-[9px] font-bold uppercase tracking-wider text-zinc-600 hover:border-red-600 hover:bg-red-50 hover:text-red-700 transition-colors cursor-pointer disabled:opacity-50"
                >
                  <Trash2 size={10} aria-hidden="true" />
                  {vddBusy === 'uninstall' ? 'REMOVING...' : 'UNINSTALL VDD'}
                </button>
              </>
            ) : (
              <>
                <span className="inline-flex items-center gap-1.5 border border-amber-400 bg-amber-50 px-2 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-amber-800">
                  <span aria-hidden="true" className="h-1.5 w-1.5 bg-amber-500" />
                  VIRTUAL MONITOR DRIVER NOT INSTALLED (MIRROR FALLBACK READY)
                </span>
                <button
                  type="button"
                  disabled={vddBusy !== null}
                  onClick={() => void handleInstall()}
                  className="inline-flex items-center gap-1.5 h-7 px-2.5 rounded-none border border-zinc-900 bg-zinc-900 font-mono text-[9px] font-bold uppercase tracking-wider text-white hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-50"
                >
                  <Download size={11} aria-hidden="true" />
                  {vddBusy === 'install' ? 'INSTALLING...' : 'INSTALL VDD (UAC)'}
                </button>
              </>
            )}
          </div>

          {vddStatus.installed && (
            <div className="grid grid-cols-2 border border-zinc-300 bg-white">
              <button
                type="button"
                aria-pressed={display.useVirtualDisplay}
                onClick={() => onDisplayChange({ ...display, useVirtualDisplay: true })}
                className={`h-7 px-2 font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                  display.useVirtualDisplay
                    ? 'bg-zinc-900 text-white'
                    : 'text-zinc-600 hover:bg-zinc-50 hover:text-zinc-900'
                }`}
              >
                EXTEND (AUTO VIRTUAL)
              </button>
              <button
                type="button"
                aria-pressed={!display.useVirtualDisplay}
                onClick={() => onDisplayChange({ ...display, useVirtualDisplay: false })}
                className={`h-7 px-2 border-l border-zinc-300 font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                  !display.useVirtualDisplay
                    ? 'bg-zinc-900 text-white'
                    : 'text-zinc-600 hover:bg-zinc-50 hover:text-zinc-900'
                }`}
              >
                CAPTURE EXISTING MONITOR
              </button>
            </div>
          )}

          {errorMsg && (
            <p role="alert" className="font-mono text-[10px] text-red-600">
              ERR // {errorMsg}
            </p>
          )}
        </div>

        {/* Target Monitor Selector (when mirroring or capturing existing monitor) */}
        {showMonitorSelector && (
          <div className="relative z-10 space-y-1.5">
            <label
              htmlFor={monitorSelectId}
              className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500"
            >
              Target Monitor
            </label>
            <div className="flex items-center gap-2">
              <select
                id={monitorSelectId}
                value={display.monitorDeviceName ?? ''}
                onChange={(e) =>
                  onDisplayChange({
                    ...display,
                    monitorDeviceName: e.target.value || null,
                  })
                }
                className="h-9 min-w-0 flex-1 rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[11px] text-zinc-900"
              >
                <option value="">Auto-Select Primary Display</option>
                {vddStatus.monitors.map((m) => (
                  <option key={m.device_name} value={m.device_name}>
                    {`${m.friendly_name || m.device_name} (${m.width}×${m.height} @ ${m.refresh_hz}Hz${
                      m.is_primary ? ' · PRIMARY' : ''
                    }${m.is_virtual ? ' · VIRTUAL' : ''})`}
                  </option>
                ))}
              </select>
              <button
                type="button"
                disabled={refreshingMonitors}
                onClick={() => void handleRefreshMonitors()}
                title="Refresh connected Windows monitors"
                aria-label="Refresh connected Windows monitors"
                className="inline-flex h-9 shrink-0 items-center justify-center gap-1.5 rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-700 hover:border-zinc-900 hover:bg-zinc-900 hover:text-white transition-colors cursor-pointer disabled:opacity-50"
              >
                <RefreshCw
                  size={12}
                  aria-hidden="true"
                  className={refreshingMonitors ? 'animate-spin' : ''}
                />
                <span className="hidden sm:inline">REFRESH</span>
              </button>
            </div>
          </div>
        )}

        {/* Resolution Presets */}
        <div className="relative z-10 space-y-1.5">
          <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500">
            Resolution Preset
          </span>
          <div className="grid grid-cols-2 sm:grid-cols-4 border border-zinc-300 bg-zinc-50">
            {RESOLUTIONS.map((r, idx) => {
              const selected = display.resolution === r.value;
              return (
                <button
                  key={r.value}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => onDisplayChange({ ...display, resolution: r.value })}
                  className={`py-2 px-1.5 text-center transition-colors cursor-pointer ${
                    idx % 2 === 1 ? 'border-l border-zinc-300' : ''
                  } ${idx >= 2 ? 'border-t sm:border-t-0 sm:border-l border-zinc-300' : ''} ${
                    selected
                      ? 'bg-zinc-900 text-white'
                      : 'text-zinc-700 hover:bg-white hover:text-zinc-900'
                  }`}
                >
                  <span className="block font-mono text-[10px] font-bold tracking-wider">
                    {r.label}
                  </span>
                  <span
                    className={`block font-mono text-[9px] mt-0.5 ${
                      selected ? 'text-zinc-300' : 'text-zinc-400'
                    }`}
                  >
                    {r.sub}
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* FPS / Bitrate / Codec Compact Row */}
        <div className="relative z-10 grid grid-cols-1 sm:grid-cols-3 gap-3">
          <div>
            <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
              Refresh Rate
            </span>
            <div className="grid grid-cols-2 border border-zinc-300 bg-zinc-50">
              {FPS_OPTIONS.map((opt, idx) => {
                const selected = display.fps === opt.value;
                return (
                  <button
                    key={opt.value}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => onDisplayChange({ ...display, fps: opt.value })}
                    className={`h-8 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                      idx > 0 ? 'border-l border-zinc-300' : ''
                    } ${
                      selected
                        ? 'bg-zinc-900 text-white'
                        : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
                    }`}
                  >
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>

          <div>
            <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
              Bitrate
            </span>
            <div className="grid grid-cols-3 border border-zinc-300 bg-zinc-50">
              {BITRATES.map((b, idx) => {
                const selected = display.bitrate === b.value;
                return (
                  <button
                    key={b.value}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => onDisplayChange({ ...display, bitrate: b.value })}
                    className={`h-8 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                      idx > 0 ? 'border-l border-zinc-300' : ''
                    } ${
                      selected
                        ? 'bg-zinc-900 text-white'
                        : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
                    }`}
                  >
                    {b.label}
                  </button>
                );
              })}
            </div>
          </div>

          <div>
            <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
              Codec
            </span>
            <div className="grid grid-cols-2 border border-zinc-300 bg-zinc-50">
              {CODECS.map((c, idx) => {
                const selected = display.codec === c.value;
                return (
                  <button
                    key={c.value}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => onDisplayChange({ ...display, codec: c.value })}
                    className={`h-8 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                      idx > 0 ? 'border-l border-zinc-300' : ''
                    } ${
                      selected
                        ? 'bg-zinc-900 text-white'
                        : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
                    }`}
                  >
                    {c.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      </section>
    </DraftingFrame>
  );
});
