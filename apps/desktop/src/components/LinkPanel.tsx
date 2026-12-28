import { memo, useEffect, useId, useRef, useState } from 'react';
import {
  Check,
  ClipboardCopy,
  Lock,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Usb,
} from 'lucide-react';
import { getDiagnosticsReport } from '../lib/tauriApi';
import type {
  DiscoveredDevice,
  TelemetrySnapshot,
  TrustedDeviceInfo,
  UsbTetherStatus,
} from '../types/nectada';
import { DraftingFrame } from './ui/DraftingFrame';

interface LinkPanelProps {
  telemetry: TelemetrySnapshot;
  devices: DiscoveredDevice[];
  trustedDevices: TrustedDeviceInfo[];
  usbTetherStatus: UsbTetherStatus;
  autoConnectUsbTether: boolean;
  scanning: boolean;
  onScan: () => void;
  onConnectUsbTether: (
    host: string,
    port: number,
    localBindIp: string | null,
    pairingPin: string | null
  ) => Promise<void>;
  onInstallTetherGuard: () => Promise<void>;
  onToggleAutoConnectUsbTether: (enabled: boolean) => Promise<void>;
  onToggleTetherGuardPaused: (paused: boolean) => Promise<void>;
  onClearTrusted: () => Promise<void>;
}

export const LinkPanel = memo(function LinkPanel({
  telemetry,
  devices,
  trustedDevices,
  usbTetherStatus,
  autoConnectUsbTether,
  scanning,
  onScan,
  onConnectUsbTether,
  onInstallTetherGuard,
  onToggleAutoConnectUsbTether,
  onToggleTetherGuardPaused,
  onClearTrusted,
}: LinkPanelProps) {
  const [pairingPin, setPairingPin] = useState('');
  const [pinHighlighted, setPinHighlighted] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [guardBusy, setGuardBusy] = useState<'install' | 'pause' | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [diagStatus, setDiagStatus] = useState<'idle' | 'copying' | 'copied' | 'error'>('idle');

  const pinInputRef = useRef<HTMLInputElement>(null);
  const diagTimerRef = useRef<number | null>(null);
  const pinInputId = useId();

  useEffect(() => {
    return () => {
      if (diagTimerRef.current !== null) {
        window.clearTimeout(diagTimerRef.current);
      }
    };
  }, []);

  const handleCopyDiagnostics = async () => {
    setDiagStatus('copying');
    try {
      const report = await getDiagnosticsReport();
      await navigator.clipboard.writeText(report);
      setDiagStatus('copied');
    } catch {
      setDiagStatus('error');
    }
    if (diagTimerRef.current !== null) {
      window.clearTimeout(diagTimerRef.current);
    }
    diagTimerRef.current = window.setTimeout(() => {
      diagTimerRef.current = null;
      setDiagStatus('idle');
    }, 2000);
  };

  const tetherDevices = devices.filter((d) => d.link_kind === 'usb_tether');
  const hasActiveGateway = usbTetherStatus.adapters.some((a) => a.has_default_gateway);
  const primaryTetherAdapter = usbTetherStatus.adapters[0] ?? null;

  const handleConnectError = (err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    setErrorMsg(msg);
    if (msg.includes('PIN_REQUIRED') || msg.toLowerCase().includes('pairing pin')) {
      setPinHighlighted(true);
      pinInputRef.current?.focus();
    }
  };

  const handleDeviceConnect = async (dev: DiscoveredDevice, key: string) => {
    setErrorMsg(null);
    setPinHighlighted(false);
    setBusyId(key);
    try {
      const cleanPin = pairingPin.replace(/\s+/g, '') || null;
      await onConnectUsbTether(
        dev.host,
        dev.port || 49200,
        dev.local_bind_ip ?? null,
        cleanPin
      );
      setPairingPin('');
    } catch (err) {
      handleConnectError(err);
    } finally {
      setBusyId(null);
    }
  };

  const handleInstallGuard = async () => {
    setErrorMsg(null);
    setGuardBusy('install');
    try {
      await onInstallTetherGuard();
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setGuardBusy(null);
    }
  };

  const handleToggleGuardPaused = async (paused: boolean) => {
    setErrorMsg(null);
    setGuardBusy('pause');
    try {
      await onToggleTetherGuardPaused(paused);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setGuardBusy(null);
    }
  };

  return (
    <DraftingFrame>
      <section
        aria-labelledby="link-panel-heading"
        className="relative overflow-hidden border border-zinc-200 bg-white p-4"
      >
        <div className="pointer-events-none absolute right-0 bottom-0 h-20 w-24 bayer-dither-fade" />

        <div className="relative z-10 flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-zinc-100">
          <div>
            <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-zinc-400">
              // 01_USB_TETHER_LINK
            </p>
            <h2
              id="link-panel-heading"
              className="text-sm font-bold tracking-tight text-zinc-900 flex items-center gap-1.5"
            >
              <Usb size={14} className="text-zinc-700" aria-hidden="true" />
              USB Tethering Bridge
            </h2>
          </div>

          <button
            type="button"
            onClick={onScan}
            disabled={scanning}
            className="inline-flex items-center gap-1.5 h-8 px-2.5 rounded-none border border-zinc-300 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer disabled:opacity-50"
          >
            <RefreshCw
              size={12}
              aria-hidden="true"
              className={scanning ? 'animate-spin' : ''}
            />
            {scanning ? 'SCANNING' : 'SCAN'}
          </button>
        </div>

        {/* First-Time 6-Digit Pairing PIN & Trusted Device Strip */}
        <div
          className={`relative z-10 mt-3 flex flex-wrap items-center justify-between gap-2 border px-3 py-2 ${
            pinHighlighted
              ? 'border-amber-500 bg-amber-50'
              : 'border-zinc-200 bg-zinc-50/70'
          }`}
        >
          <div className="flex items-center gap-2 min-w-0">
            <Lock size={12} className="text-zinc-600 shrink-0" aria-hidden="true" />
            <label
              htmlFor={pinInputId}
              className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-700 whitespace-nowrap"
            >
              PAIRING PIN
            </label>
            <input
              ref={pinInputRef}
              id={pinInputId}
              type="text"
              inputMode="numeric"
              maxLength={7}
              value={pairingPin}
              onChange={(e) => {
                setPairingPin(e.target.value.replace(/[^0-9 ]/g, '').slice(0, 7));
                setPinHighlighted(false);
              }}
              placeholder={trustedDevices.length > 0 ? 'PAIRED (OPT)' : '6-DIGIT PIN'}
              className="h-7 w-28 rounded-none border border-zinc-300 bg-white px-2 font-mono text-xs font-bold tracking-[0.18em] text-zinc-900 placeholder:font-normal placeholder:tracking-normal placeholder:text-[10px] placeholder:text-zinc-400"
            />
          </div>
          <div className="flex items-center gap-2 font-mono text-[9px] text-zinc-500">
            <span className="inline-flex items-center gap-1 text-zinc-700">
              <ShieldCheck size={11} className="text-[#2eb846]" aria-hidden="true" />
              {trustedDevices.length} PAIRED
            </span>
            {trustedDevices.length > 0 && (
              <button
                type="button"
                onClick={() => void onClearTrusted()}
                className="border border-zinc-300 bg-white px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-red-600 hover:border-red-600 hover:bg-red-50 cursor-pointer"
              >
                RESET KEYS
              </button>
            )}
          </div>
        </div>

        {/* Local-Only USB Tether Guard Status Bar */}
        <div className="relative z-10 mt-2.5 flex flex-wrap items-center justify-between gap-2 border border-zinc-200 bg-zinc-50/70 px-3 py-2">
          <div className="flex flex-wrap items-center gap-2 min-w-0">
            {usbTetherStatus.guard_installed &&
            !usbTetherStatus.guard_paused &&
            !hasActiveGateway ? (
              <>
                <span className="inline-flex items-center gap-1.5 border border-[#2eb846]/50 bg-[#2eb846]/10 px-2 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-[#1d7a2e]">
                  <ShieldCheck size={11} aria-hidden="true" />
                  LOCAL-ONLY · 0% INTERNET
                </span>
                <button
                  type="button"
                  disabled={guardBusy !== null}
                  onClick={() => void handleToggleGuardPaused(true)}
                  className="h-6 px-2 rounded-none border border-zinc-300 bg-white font-mono text-[9px] font-bold uppercase tracking-wider text-zinc-600 hover:border-zinc-900 hover:text-zinc-900 transition-colors cursor-pointer disabled:opacity-50"
                >
                  {guardBusy === 'pause' ? '...' : 'PAUSE'}
                </button>
              </>
            ) : usbTetherStatus.guard_installed && usbTetherStatus.guard_paused ? (
              <>
                <span className="inline-flex items-center gap-1.5 border border-amber-400 bg-amber-50 px-2 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-amber-800">
                  <ShieldAlert size={11} aria-hidden="true" />
                  GUARD PAUSED · INTERNET ALLOWED
                </span>
                <button
                  type="button"
                  disabled={guardBusy !== null}
                  onClick={() => void handleToggleGuardPaused(false)}
                  className="h-6 px-2 rounded-none border border-zinc-900 bg-zinc-900 font-mono text-[9px] font-bold uppercase tracking-wider text-white hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-50"
                >
                  {guardBusy === 'pause' ? '...' : 'RESUME'}
                </button>
              </>
            ) : (
              <>
                <span className="inline-flex items-center gap-1.5 border border-amber-400 bg-amber-50 px-2 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-amber-800">
                  <ShieldAlert size={11} aria-hidden="true" />
                  {hasActiveGateway ? 'GATEWAY ACTIVE' : 'AUTO-GUARD NOT INSTALLED'}
                </span>
                <button
                  type="button"
                  disabled={guardBusy !== null}
                  onClick={() => void handleInstallGuard()}
                  className="h-6 px-2.5 rounded-none border border-zinc-900 bg-zinc-900 font-mono text-[9px] font-bold uppercase tracking-wider text-white hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-50"
                >
                  {guardBusy === 'install' ? 'INSTALLING...' : 'INSTALL AUTO-GUARD'}
                </button>
              </>
            )}
          </div>

          <button
            type="button"
            role="switch"
            aria-checked={autoConnectUsbTether}
            onClick={() => void onToggleAutoConnectUsbTether(!autoConnectUsbTether)}
            title="Automatically connect over USB Tethering when a paired phone is plugged in"
            className={`shrink-0 inline-flex items-center gap-1.5 rounded-none border px-2 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
              autoConnectUsbTether
                ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#0a4a1c] hover:bg-[#2eb846]/20'
                : 'border-zinc-300 bg-white text-zinc-500 hover:border-zinc-500 hover:text-zinc-800'
            }`}
          >
            <span
              aria-hidden="true"
              className={`relative inline-flex h-2.5 w-4 items-center border transition-colors ${
                autoConnectUsbTether
                  ? 'border-[#2eb846] bg-[#2eb846]'
                  : 'border-zinc-400 bg-zinc-200'
              }`}
            >
              <span
                className={`inline-block h-1.5 w-1.5 bg-white transition-transform ${
                  autoConnectUsbTether ? 'translate-x-2' : 'translate-x-0.5'
                }`}
              />
            </span>
            AUTO-CONNECT
          </button>
        </div>

        {/* Discovered USB Tethering Devices */}
        <div className="relative z-10 mt-3 space-y-1.5">
          {tetherDevices.length === 0 ? (
            <div className="border border-dashed border-zinc-300 bg-zinc-50/70 px-3 py-3 text-xs text-zinc-500">
              {primaryTetherAdapter ? (
                <>
                  <p className="font-mono text-[10px] font-bold text-zinc-800 truncate">
                    {primaryTetherAdapter.description || primaryTetherAdapter.friendly_name}
                  </p>
                  <p className="mt-0.5 text-xs text-zinc-500">
                    Waiting for phone USB tether IP...
                  </p>
                </>
              ) : (
                <span>
                  No USB Tethering link detected. Plug in your USB cable and enable USB Tethering on
                  your phone.
                </span>
              )}
            </div>
          ) : (
            <ul className="space-y-1.5">
              {tetherDevices.map((dev) => {
                const key = `${dev.link_kind}:${dev.host}:${dev.port}`;
                const isConnected = telemetry.connected;
                return (
                  <li
                    key={key}
                    className="flex items-center justify-between gap-2 border border-zinc-200 bg-zinc-50/60 px-3 py-2"
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <Smartphone size={14} className="text-zinc-700 shrink-0" aria-hidden="true" />
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <p className="text-xs font-semibold text-zinc-900 truncate">
                            {dev.name}
                          </p>
                          {dev.local_only != null && (
                            <span
                              className={`shrink-0 border px-1.5 py-0.5 font-mono text-[8px] font-bold uppercase tracking-wider ${
                                dev.local_only
                                  ? 'border-[#2eb846]/50 bg-[#2eb846]/10 text-[#1d7a2e]'
                                  : 'border-amber-400 bg-amber-50 text-amber-800'
                              }`}
                            >
                              {dev.local_only ? 'LOCAL-ONLY' : 'INTERNET ROUTE'}
                            </span>
                          )}
                        </div>
                        <p className="font-mono text-[10px] text-zinc-500 truncate">
                          {`${dev.host}:${dev.port}${
                            dev.local_bind_ip ? ` · VIA ${dev.local_bind_ip}` : ''
                          }`}
                        </p>
                      </div>
                    </div>
                    <button
                      type="button"
                      disabled={busyId !== null || isConnected}
                      onClick={() => handleDeviceConnect(dev, key)}
                      className={`h-7 px-3 rounded-none border font-mono text-[10px] font-bold uppercase tracking-wider transition-colors shrink-0 ${
                        isConnected
                          ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#1d7a2e] cursor-default'
                          : 'border-zinc-900 bg-zinc-900 text-white hover:bg-zinc-800 cursor-pointer disabled:opacity-50'
                      }`}
                    >
                      {busyId === key ? 'LINKING...' : isConnected ? 'CONNECTED' : 'CONNECT'}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {errorMsg && (
          <p role="alert" className="relative z-10 mt-2 font-mono text-[10px] text-red-600">
            ERR // {errorMsg}
          </p>
        )}

        {!telemetry.connected && (
          <div className="relative z-10 mt-2.5 flex items-center justify-between gap-2 border-t border-zinc-100 pt-2">
            <span className="font-mono text-[9px] text-zinc-400">
              TROUBLESHOOTING?
            </span>
            <button
              type="button"
              disabled={diagStatus === 'copying'}
              onClick={() => void handleCopyDiagnostics()}
              className={`inline-flex items-center gap-1 font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer disabled:opacity-50 ${
                diagStatus === 'copied'
                  ? 'text-[#1d7a2e]'
                  : diagStatus === 'error'
                  ? 'text-red-600'
                  : 'text-zinc-500 hover:text-zinc-900 hover:underline'
              }`}
            >
              {diagStatus === 'copied' ? (
                <>
                  <Check size={10} aria-hidden="true" />
                  COPIED ✓
                </>
              ) : diagStatus === 'error' ? (
                'COPY FAILED'
              ) : (
                <>
                  <ClipboardCopy size={10} aria-hidden="true" />
                  COPY DIAGNOSTICS
                </>
              )}
            </button>
          </div>
        )}
      </section>
    </DraftingFrame>
  );
});
