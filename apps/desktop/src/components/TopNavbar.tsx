import { memo, useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  Check,
  ClipboardCopy,
  ExternalLink,
  EyeOff,
  Keyboard,
  LayoutGrid,
  Power,
  RefreshCw,
  ShieldCheck,
  Usb,
} from 'lucide-react';
import { checkForUpdates, getDiagnosticsReport } from '../lib/tauriApi';
import type {
  SystemSettingsState,
  TelemetrySnapshot,
  UpdateCheckResult,
  UsbTetherStatus,
} from '../types/nectada';

interface TopNavbarProps {
  telemetry: TelemetrySnapshot;
  isMockBrowser: boolean;
  systemSettings: SystemSettingsState;
  usbTetherStatus: UsbTetherStatus;
  onOpenMacros: () => void;
  onToggleOledBlackout: (next: boolean) => void;
  onDisconnect: () => void;
  onToggleRunInBackground: (next: boolean) => void;
  onToggleLaunchOnStartup: (next: boolean) => void;
  onInstallTetherGuard: () => Promise<void>;
  onUninstallTetherGuard: () => Promise<void>;
  onHideToTray: () => void;
}

const APP_VERSION = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : '0.1.0';

function HydeDiamondNodeIcon({
  open,
  beatTick,
  connected,
}: {
  open: boolean;
  beatTick: number;
  connected: boolean;
}) {
  // Asymmetric PC (large left node) ↔ Phone (compact right node) double-diamond mark
  const leftOuter = '12,3.6 20.4,12 12,20.4 3.6,12';
  const leftStroke = '12,5.4 18.6,12 12,18.6 5.4,12';
  const leftCore = '12,10.2 13.8,12 12,13.8 10.2,12';
  const rightOuter = '31,6.4 36.6,12 31,17.6 25.4,12';
  const rightStroke = '31,7.8 35.2,12 31,16.2 26.8,12';
  const rightCore = '31,10.75 32.25,12 31,13.25 29.75,12';

  return (
    <span className="relative inline-flex items-center justify-center">
      <svg width="36" height="22" viewBox="0 0 40 24" fill="none" aria-hidden="true">
        <line
          x1="1.2"
          y1="12"
          x2="5.4"
          y2="12"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeOpacity="0.45"
        />
        <line
          x1="35.2"
          y1="12"
          x2="38.8"
          y2="12"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeOpacity="0.45"
        />
        {/* Connector bridge line between PC node & Android phone node */}
        <line
          x1="18.6"
          y1="12"
          x2="26.8"
          y2="12"
          stroke={connected && !open ? '#2eb846' : 'currentColor'}
          strokeWidth="1.75"
        />
        <polygon
          points={leftOuter}
          fill={connected ? '#2eb846' : 'currentColor'}
          fillOpacity={open ? '0.24' : connected ? '0.22' : '0.12'}
        />
        <polygon
          points={rightOuter}
          fill={connected ? '#eab308' : 'currentColor'}
          fillOpacity={open ? '0.26' : connected ? '0.24' : '0.12'}
        />
        <polygon points={leftStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
        <polygon points={rightStroke} stroke="currentColor" strokeWidth="1.55" fill="none" />
        <polygon
          points={leftCore}
          fill={connected && !open ? '#2eb846' : 'currentColor'}
        />
        <polygon
          points={rightCore}
          fill={connected && !open ? '#eab308' : 'currentColor'}
        />
      </svg>

      {connected && (
        <svg
          width="36"
          height="22"
          viewBox="0 0 40 24"
          fill="none"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 text-[#2eb846] animate-diamond-beat"
        >
          <line x1="18.6" y1="12" x2="26.8" y2="12" stroke="currentColor" strokeWidth="1.75" />
          <polygon points={leftStroke} stroke="currentColor" strokeWidth="1.75" fill="none" />
          <polygon points={rightStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
        </svg>
      )}

      {beatTick > 0 && (
        <svg
          key={beatTick}
          width="36"
          height="22"
          viewBox="0 0 40 24"
          fill="none"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 animate-diamond-explode"
        >
          <line x1="18.6" y1="12" x2="26.8" y2="12" stroke="currentColor" strokeWidth="1.65" />
          <polygon points={leftStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
          <polygon points={rightStroke} stroke="currentColor" strokeWidth="1.55" fill="none" />
        </svg>
      )}
    </span>
  );
}

export const TopNavbar = memo(function TopNavbar({
  telemetry,
  isMockBrowser,
  systemSettings,
  usbTetherStatus,
  onOpenMacros,
  onToggleOledBlackout,
  onDisconnect,
  onToggleRunInBackground,
  onToggleLaunchOnStartup,
  onInstallTetherGuard,
  onUninstallTetherGuard,
  onHideToTray,
}: TopNavbarProps) {
  const [infoOpen, setInfoOpen] = useState(false);
  const [guardBusy, setGuardBusy] = useState<'install' | 'uninstall' | null>(null);
  const [beatTick, setBeatTick] = useState(0);
  const [shiftX, setShiftX] = useState(0);
  const [diagStatus, setDiagStatus] = useState<'idle' | 'copying' | 'copied' | 'error'>('idle');
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);
  const popoverWrapperRef = useRef<HTMLDivElement>(null);
  const popoverPanelRef = useRef<HTMLDivElement>(null);
  const diagTimerRef = useRef<number | null>(null);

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

  const handleCheckUpdates = async () => {
    setCheckingUpdates(true);
    try {
      const res = await checkForUpdates();
      setUpdateResult(res);
    } catch (err) {
      setUpdateResult({
        current_version: telemetry.app_version || APP_VERSION,
        latest_version: null,
        update_available: false,
        release_url: 'https://github.com/walahow/NectAda/releases/latest',
        release_notes_preview: null,
        error: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setCheckingUpdates(false);
    }
  };

  useEffect(() => {
    if (!infoOpen) return;
    const onOutside = (e: MouseEvent) => {
      if (popoverWrapperRef.current && !popoverWrapperRef.current.contains(e.target as Node)) {
        setInfoOpen(false);
      }
    };
    const onEscape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setInfoOpen(false);
    };
    document.addEventListener('mousedown', onOutside);
    window.addEventListener('keydown', onEscape);
    return () => {
      document.removeEventListener('mousedown', onOutside);
      window.removeEventListener('keydown', onEscape);
    };
  }, [infoOpen]);

  useLayoutEffect(() => {
    if (!infoOpen) {
      setShiftX(0);
      return;
    }

    const updatePosition = () => {
      const trigger = popoverWrapperRef.current;
      const panel = popoverPanelRef.current;
      if (!trigger || !panel) return;
      const triggerRect = trigger.getBoundingClientRect();
      const panelWidth = panel.offsetWidth;
      const center = triggerRect.left + triggerRect.width / 2;
      const margin = 12;
      const rawLeft = center - panelWidth / 2;
      const rawRight = center + panelWidth / 2;

      let nextShift = 0;
      if (rawRight > window.innerWidth - margin) {
        nextShift = window.innerWidth - margin - rawRight;
      } else if (rawLeft < margin) {
        nextShift = margin - rawLeft;
      }
      setShiftX(Math.round(nextShift));
    };

    updatePosition();
    window.addEventListener('resize', updatePosition);
    return () => window.removeEventListener('resize', updatePosition);
  }, [infoOpen]);

  const transportLabel = !telemetry.connected ? 'STANDBY' : 'USB TETHER';

  return (
    <header className="sticky top-0 z-40 w-full border-b border-zinc-200 bg-white">
      <div className="mx-auto flex h-14 max-w-6xl items-center justify-between px-4 md:px-6 gap-3">
        {/* Left: Brand Identity */}
        <div className="flex items-baseline gap-2 min-w-0">
          <h1 className="text-lg md:text-xl font-extrabold tracking-tight text-zinc-900">
            NECTADA
          </h1>
          <span className="hidden sm:inline text-[10px] font-mono font-light text-zinc-400 tracking-tight whitespace-nowrap">
            AV.BRIDGE // LAB
          </span>
          {isMockBrowser && (
            <span className="hidden md:inline-flex items-center border border-zinc-300 bg-zinc-100 px-1.5 py-0.5 font-mono text-[9px] font-semibold uppercase tracking-wider text-zinc-600">
              SIMULATED
            </span>
          )}
        </div>

        {/* Center: Link Status Badge */}
        <div className="hidden sm:flex items-center gap-2 border border-zinc-200 bg-zinc-50 px-3 h-8">
          <span
            aria-hidden="true"
            className={`h-2 w-2 rounded-none ${
              telemetry.connected ? 'bg-[#2eb846]' : 'bg-zinc-400'
            }`}
          />
          {telemetry.connected && (
            <Usb size={12} className="text-zinc-700" aria-hidden="true" />
          )}
          <span className="font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-900">
            {transportLabel}
          </span>
          {telemetry.connected && telemetry.encrypted && (
            <span className="inline-flex items-center gap-1 border border-[#2eb846]/40 bg-[#2eb846]/10 px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-[#1d7a2e]">
              <ShieldCheck size={10} aria-hidden="true" />
              AES-256
            </span>
          )}
          {telemetry.connected &&
            telemetry.link_kind === 'usb_tether' &&
            telemetry.usb_tether_local_only === true && (
              <span className="inline-flex items-center border border-[#2eb846]/40 bg-[#2eb846]/10 px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-[#1d7a2e]">
                LOCAL-ONLY
              </span>
            )}
          {telemetry.connected &&
            telemetry.link_kind === 'usb_tether' &&
            telemetry.usb_tether_local_only === false && (
              <span className="inline-flex items-center border border-amber-400 bg-amber-50 px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-amber-800">
                NET ROUTE
              </span>
            )}
          {telemetry.connected && telemetry.device_name && (
            <span className="border-l border-zinc-300 pl-2 font-mono text-[10px] text-zinc-500 max-w-[180px] truncate">
              {telemetry.device_name}
            </span>
          )}
        </div>

        {/* Right: Quick Controls + Diamond Link Indicator */}
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onOpenMacros}
            className="inline-flex items-center gap-1.5 h-9 px-3 rounded-none border border-zinc-200 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer"
          >
            <Keyboard size={12} aria-hidden="true" />
            <span className="hidden md:inline">MACROS</span>
          </button>

          <button
            type="button"
            aria-pressed={telemetry.oled_blackout}
            disabled={!telemetry.connected}
            onClick={() => onToggleOledBlackout(!telemetry.oled_blackout)}
            className={`inline-flex items-center gap-1.5 h-9 px-3 rounded-none border font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed ${
              telemetry.oled_blackout
                ? 'bg-zinc-900 text-white border-zinc-900'
                : 'bg-white text-zinc-800 border-zinc-200 hover:bg-zinc-900 hover:text-white hover:border-zinc-900'
            }`}
          >
            <LayoutGrid size={12} aria-hidden="true" />
            <span className="hidden md:inline">OLED DOCK</span>
          </button>

          {/* HYDE Diamond Link Node + Protocol Info & System Settings Popover */}
          <div className="relative" ref={popoverWrapperRef}>
            <button
              type="button"
              onClick={() => {
                setInfoOpen((o) => !o);
                setBeatTick((t) => t + 1);
              }}
              aria-label="NectAda core telemetry and system settings"
              aria-expanded={infoOpen}
              className={`relative flex items-center justify-center h-9 px-2 rounded-none border transition-colors cursor-pointer ${
                infoOpen
                  ? 'bg-zinc-900 text-white border-zinc-900'
                  : telemetry.connected
                  ? 'bg-white text-zinc-900 border-[#2eb846] hover:bg-zinc-900 hover:text-white hover:border-zinc-900'
                  : 'bg-white text-zinc-800 border-zinc-200 hover:bg-zinc-900 hover:text-white hover:border-zinc-900'
              }`}
            >
              <HydeDiamondNodeIcon
                open={infoOpen}
                beatTick={beatTick}
                connected={telemetry.connected}
              />
            </button>

            {infoOpen && (
              <div
                ref={popoverPanelRef}
                style={{ transform: `translateX(calc(-50% + ${shiftX}px))` }}
                className="absolute left-1/2 top-full mt-2.5 w-80 max-h-[calc(100vh-5rem)] overflow-y-auto rounded-none border border-zinc-300 bg-white p-4 shadow-[8px_8px_0px_0px_rgba(24,24,27,0.16)] z-50"
              >
                <span
                  aria-hidden="true"
                  style={{ left: `calc(50% - ${shiftX}px)` }}
                  className="pointer-events-none absolute -top-1.5 -translate-x-1/2 h-2.5 w-2.5 rotate-45 bg-zinc-900 border-t border-l border-zinc-900"
                />
                <div className="absolute top-0 left-0 w-full h-1 bg-zinc-900" />
                <div className="flex items-center gap-2 mb-2 pt-1">
                  <ShieldCheck size={15} className="text-[#2eb846] shrink-0" aria-hidden="true" />
                  <p className="font-mono text-[10px] font-bold uppercase tracking-[0.2em] text-zinc-900">
                    // NECTADA_CORE_V{APP_VERSION}
                  </p>
                </div>
                <p className="text-xs text-zinc-600 leading-relaxed mb-3">
                  Lossless 48 kHz WASAPI audio &amp; DXVA hardware-decoded 1080p30 virtual camera
                  over Local-Only USB Tethering.
                </p>
                <div className="space-y-1.5 border-t border-zinc-100 pt-2.5 font-mono text-[10px] text-zinc-500">
                  <div className="flex justify-between">
                    <span>CONTROL</span>
                    <span className="font-bold text-zinc-900">TCP :49200</span>
                  </div>
                  <div className="flex justify-between">
                    <span>MEDIA</span>
                    <span className="font-bold text-zinc-900">TCP :49201 / :49203</span>
                  </div>
                  <div className="flex justify-between">
                    <span>VIRTUAL CAM</span>
                    <span
                      className={`font-bold ${
                        telemetry.vcam_registered ? 'text-[#2eb846]' : 'text-amber-600'
                      }`}
                    >
                      {telemetry.vcam_registered ? 'REGISTERED' : 'NOT REGISTERED'}
                    </span>
                  </div>
                  <div className="flex justify-between">
                    <span>TETHER GUARD</span>
                    <span
                      className={`font-bold ${
                        usbTetherStatus.guard_installed
                          ? usbTetherStatus.guard_paused
                            ? 'text-amber-600'
                            : 'text-[#2eb846]'
                          : 'text-zinc-500'
                      }`}
                    >
                      {usbTetherStatus.guard_installed
                        ? usbTetherStatus.guard_paused
                          ? 'PAUSED'
                          : 'INSTALLED'
                        : 'NOT INSTALLED'}
                    </span>
                  </div>
                </div>

                {/* System Settings inside App Logo Popover */}
                <div className="mt-3 pt-3 border-t border-zinc-200 space-y-2.5">
                  <p className="font-mono text-[10px] font-bold uppercase tracking-[0.2em] text-zinc-900">
                    // SYSTEM_SETTINGS
                  </p>

                  <div className="flex items-start justify-between gap-3 border border-zinc-200 bg-zinc-50/70 p-2.5">
                    <div className="min-w-0">
                      <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-900">
                        Run in Background
                      </p>
                      <p className="text-[11px] text-zinc-500 leading-snug mt-0.5">
                        Keep in system tray icons instead of taskbar when closed.
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-pressed={systemSettings.runInBackground}
                      onClick={() => onToggleRunInBackground(!systemSettings.runInBackground)}
                      className={`shrink-0 inline-flex items-center gap-1.5 border px-2.5 py-1 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                        systemSettings.runInBackground
                          ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#0a4a1c]'
                          : 'border-zinc-300 bg-white text-zinc-500 hover:bg-zinc-100'
                      }`}
                    >
                      <span
                        className={`h-1.5 w-1.5 ${
                          systemSettings.runInBackground ? 'bg-[#2eb846]' : 'bg-zinc-400'
                        }`}
                      />
                      {systemSettings.runInBackground ? 'ON' : 'OFF'}
                    </button>
                  </div>

                  <div className="flex items-start justify-between gap-3 border border-zinc-200 bg-zinc-50/70 p-2.5">
                    <div className="min-w-0">
                      <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-900">
                        Start on Startup
                      </p>
                      <p className="text-[11px] text-zinc-500 leading-snug mt-0.5">
                        Launch silently in background tray on Windows sign-in.
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-pressed={systemSettings.launchOnStartup}
                      onClick={() => onToggleLaunchOnStartup(!systemSettings.launchOnStartup)}
                      className={`shrink-0 inline-flex items-center gap-1.5 border px-2.5 py-1 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                        systemSettings.launchOnStartup
                          ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#0a4a1c]'
                          : 'border-zinc-300 bg-white text-zinc-500 hover:bg-zinc-100'
                      }`}
                    >
                      <span
                        className={`h-1.5 w-1.5 ${
                          systemSettings.launchOnStartup ? 'bg-[#2eb846]' : 'bg-zinc-400'
                        }`}
                      />
                      {systemSettings.launchOnStartup ? 'ON' : 'OFF'}
                    </button>
                  </div>

                  <div className="flex items-start justify-between gap-3 border border-zinc-200 bg-zinc-50/70 p-2.5">
                    <div className="min-w-0">
                      <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-900">
                        USB Tether Guard
                      </p>
                      <p className="text-[11px] text-zinc-500 leading-snug mt-0.5">
                        Blocks Windows internet routing over Android USB Tethering.
                      </p>
                    </div>
                    {usbTetherStatus.guard_installed ? (
                      <button
                        type="button"
                        disabled={guardBusy !== null}
                        onClick={() => {
                          setGuardBusy('uninstall');
                          void onUninstallTetherGuard()
                            .catch(() => {})
                            .finally(() => setGuardBusy(null));
                        }}
                        className="shrink-0 inline-flex items-center border border-zinc-300 bg-white px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider text-red-600 hover:border-red-600 hover:bg-red-50 transition-colors cursor-pointer disabled:opacity-50"
                      >
                        {guardBusy === 'uninstall' ? '...' : 'UNINSTALL'}
                      </button>
                    ) : (
                      <button
                        type="button"
                        disabled={guardBusy !== null}
                        onClick={() => {
                          setGuardBusy('install');
                          void onInstallTetherGuard()
                            .catch(() => {})
                            .finally(() => setGuardBusy(null));
                        }}
                        className="shrink-0 inline-flex items-center border border-zinc-900 bg-zinc-900 px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider text-white hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-50"
                      >
                        {guardBusy === 'install' ? '...' : 'INSTALL'}
                      </button>
                    )}
                  </div>

                  <div className="pt-1 border-t border-zinc-200 space-y-2">
                    <p className="font-mono text-[10px] font-bold uppercase tracking-[0.2em] text-zinc-900 pt-1">
                      // SUPPORT_&_UPDATES
                    </p>
                    <div className="grid grid-cols-2 gap-1.5">
                      <button
                        type="button"
                        disabled={diagStatus === 'copying'}
                        onClick={() => void handleCopyDiagnostics()}
                        className={`inline-flex items-center justify-center gap-1.5 h-8 px-2 border font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer disabled:opacity-50 ${
                          diagStatus === 'copied'
                            ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#0a4a1c]'
                            : diagStatus === 'error'
                            ? 'border-red-400 bg-red-50 text-red-700'
                            : 'border-zinc-300 bg-white text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900'
                        }`}
                      >
                        {diagStatus === 'copied' ? (
                          <>
                            <Check size={11} aria-hidden="true" />
                            COPIED ✓
                          </>
                        ) : diagStatus === 'error' ? (
                          'COPY FAILED'
                        ) : (
                          <>
                            <ClipboardCopy size={11} aria-hidden="true" />
                            COPY DIAGNOSTICS
                          </>
                        )}
                      </button>

                      <button
                        type="button"
                        disabled={checkingUpdates}
                        onClick={() => void handleCheckUpdates()}
                        className="inline-flex items-center justify-center gap-1.5 h-8 px-2 border border-zinc-300 bg-white font-mono text-[9px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer disabled:opacity-50"
                      >
                        <RefreshCw
                          size={11}
                          aria-hidden="true"
                          className={checkingUpdates ? 'animate-spin' : ''}
                        />
                        {checkingUpdates ? 'CHECKING...' : 'CHECK UPDATES'}
                      </button>
                    </div>

                    {updateResult && (
                      <div
                        role="status"
                        className={`border px-2.5 py-2 font-mono text-[10px] leading-snug ${
                          updateResult.error
                            ? 'border-amber-300 bg-amber-50/80 text-amber-900'
                            : updateResult.update_available && updateResult.latest_version
                            ? 'border-[#2eb846]/60 bg-[#2eb846]/10 text-[#0a4a1c]'
                            : 'border-zinc-200 bg-zinc-50 text-zinc-700'
                        }`}
                      >
                        {updateResult.error ? (
                          <p className="break-words">{updateResult.error}</p>
                        ) : updateResult.update_available && updateResult.latest_version ? (
                          <div className="space-y-1">
                            <div className="flex items-center justify-between gap-2">
                              <span className="font-bold">
                                v{updateResult.latest_version} AVAILABLE
                              </span>
                              <a
                                href={updateResult.release_url}
                                target="_blank"
                                rel="noopener noreferrer"
                                className="inline-flex items-center gap-1 font-bold underline hover:text-zinc-900 shrink-0"
                              >
                                RELEASE
                                <ExternalLink size={10} aria-hidden="true" />
                              </a>
                            </div>
                            {updateResult.release_notes_preview && (
                              <p className="text-[9px] text-zinc-700 line-clamp-2 font-sans">
                                {updateResult.release_notes_preview}
                              </p>
                            )}
                          </div>
                        ) : (
                          <span className="font-bold text-[#1d7a2e]">
                            UP TO DATE · v{updateResult.current_version}
                          </span>
                        )}
                      </div>
                    )}
                  </div>

                  <div className="pt-1 flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        setInfoOpen(false);
                        onHideToTray();
                      }}
                      className="flex-1 inline-flex items-center justify-center gap-1.5 h-8 px-2.5 border border-zinc-300 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer"
                    >
                      <EyeOff size={12} aria-hidden="true" />
                      HIDE TO TRAY
                    </button>
                    <button
                      type="button"
                      disabled={!telemetry.connected}
                      onClick={() => {
                        setInfoOpen(false);
                        onDisconnect();
                      }}
                      className="inline-flex items-center justify-center gap-1.5 h-8 px-3 border border-red-200 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-red-600 hover:bg-red-600 hover:text-white hover:border-red-600 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                    >
                      <Power size={12} aria-hidden="true" />
                      DROP
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </header>
  );
});
