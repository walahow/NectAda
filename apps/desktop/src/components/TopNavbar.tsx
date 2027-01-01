import { memo, useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  Check,
  ClipboardCopy,
  ExternalLink,
  EyeOff,
  Keyboard,
  Power,
  RefreshCw,
  ShieldCheck,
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
  onDisconnect: () => void;
  onToggleRunInBackground: (next: boolean) => void;
  onToggleLaunchOnStartup: (next: boolean) => void;
  onInstallTetherGuard: () => Promise<void>;
  onUninstallTetherGuard: () => Promise<void>;
  onHideToTray: () => void;
}

const APP_VERSION = typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : '0.1.0';

// Exact double-diamond geometry matching apps/desktop/public/favicon.svg (viewBox 0 26 128 76)
const PC_HALO_POINTS = '40,30 74,64 40,98 6,64';
const PHONE_HALO_POINTS = '98,42 120,64 98,86 76,64';
const PC_KEYLINE_POINTS = '40,35.2 68.8,64 40,92.8 11.2,64';
const PC_FRAME_POINTS = '40,37 67,64 40,91 13,64';
const PC_WELL_POINTS = '40,43.5 60.5,64 40,84.5 19.5,64';
const PC_CORE_POINTS = '40,55.5 48.5,64 40,72.5 31.5,64';
const PHONE_KEYLINE_POINTS = '98,45.4 116.6,64 98,82.6 79.4,64';
const PHONE_FRAME_POINTS = '98,47 115,64 98,81 81,64';
const PHONE_WELL_POINTS = '98,52.4 109.6,64 98,75.6 86.4,64';
const PHONE_CORE_POINTS = '98,58.6 103.4,64 98,69.4 92.6,64';

function HydeDiamondNodeIcon({
  open,
  beatTick,
  connected,
}: {
  open: boolean;
  beatTick: number;
  connected: boolean;
}) {
  const bridgeKeylineFill = connected ? '#18181B' : open ? '#3F3F46' : '#71717A';
  const bridgeKeylineOpacity = connected ? '0.88' : '0.55';
  const bridgeCoreFill = connected ? '#2EB846' : open ? '#71717A' : '#A1A1AA';

  const phoneKeylineFill = connected ? '#18181B' : open ? '#3F3F46' : '#71717A';
  const phoneKeylineOpacity = connected ? '0.90' : '0.82';
  const phoneFrameFill = connected ? '#FAFAFB' : open ? '#71717A' : '#E4E4E7';
  const phoneWellFill = connected ? '#121215' : open ? '#27272A' : '#71717A';
  const phoneCoreFill = connected ? '#FACC15' : open ? '#52525B' : '#A1A1AA';

  return (
    <span className="relative inline-flex items-center justify-center">
      <svg width="42" height="25" viewBox="0 26 128 76" fill="none" aria-hidden="true">
        {/* Outer translucent halos: PC node is always active; Phone halo lights when connected */}
        <polygon
          points={PC_HALO_POINTS}
          fill="#2EB846"
          fillOpacity={open ? '0.32' : '0.24'}
        />
        {connected ? (
          <polygon
            points={PHONE_HALO_POINTS}
            fill="#FACC15"
            fillOpacity={open ? '0.32' : '0.26'}
          />
        ) : null}

        {/* Side terminal stubs tucked behind diamond tips */}
        <rect
          x="4"
          y="61.5"
          width="11"
          height="5"
          fill="#71717A"
          fillOpacity={open ? '0.85' : '0.72'}
        />
        <rect
          x="113"
          y="61.5"
          width="11"
          height="5"
          fill={connected ? '#71717A' : '#A1A1AA'}
          fillOpacity={connected ? (open ? '0.85' : '0.72') : '0.45'}
        />

        {/* Center link bridge */}
        <rect
          x="61"
          y="59.4"
          width="26"
          height="9.2"
          fill={bridgeKeylineFill}
          fillOpacity={bridgeKeylineOpacity}
        />
        <rect x="61" y="61" width="26" height="6" fill={bridgeCoreFill} />

        {/* Left LARGE Diamond (PC Node): always ON */}
        <polygon points={PC_KEYLINE_POINTS} fill="#18181B" fillOpacity="0.90" />
        <polygon points={PC_FRAME_POINTS} fill="#FAFAFB" />
        <polygon points={PC_WELL_POINTS} fill="#121215" />
        <polygon points={PC_CORE_POINTS} fill="#2EB846" />

        {/* Right COMPACT Diamond (Phone Node): yellow ON when connected, muted gray when standby */}
        <polygon
          points={PHONE_KEYLINE_POINTS}
          fill={phoneKeylineFill}
          fillOpacity={phoneKeylineOpacity}
        />
        <polygon points={PHONE_FRAME_POINTS} fill={phoneFrameFill} />
        <polygon points={PHONE_WELL_POINTS} fill={phoneWellFill} />
        <polygon points={PHONE_CORE_POINTS} fill={phoneCoreFill} />
      </svg>

      {connected ? (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 flex items-center justify-center animate-diamond-beat"
        >
          <svg width="42" height="25" viewBox="0 26 128 76" fill="none">
            <rect x="61" y="61.5" width="26" height="5" fill="#2EB846" />
            <polygon points={PC_FRAME_POINTS} stroke="#2EB846" strokeWidth="3.5" fill="none" />
            <polygon points={PHONE_FRAME_POINTS} stroke="#EAB308" strokeWidth="3.5" fill="none" />
          </svg>
        </span>
      ) : null}

      {beatTick > 0 ? (
        <span
          key={beatTick}
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 flex items-center justify-center animate-diamond-explode"
        >
          <svg width="42" height="25" viewBox="0 26 128 76" fill="none">
            <polygon points={PC_FRAME_POINTS} stroke="#2EB846" strokeWidth="3.5" fill="none" />
            {connected ? (
              <>
                <rect x="61" y="61.5" width="26" height="5" fill="#2EB846" />
                <polygon
                  points={PHONE_FRAME_POINTS}
                  stroke="#FACC15"
                  strokeWidth="3.5"
                  fill="none"
                />
              </>
            ) : null}
          </svg>
        </span>
      ) : null}
    </span>
  );
}

export const TopNavbar = memo(function TopNavbar({
  telemetry,
  isMockBrowser,
  systemSettings,
  usbTetherStatus,
  onOpenMacros,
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

  const isEncryptedLink = telemetry.connected && telemetry.encrypted;

  return (
    <header className="relative z-20 w-full border-b border-zinc-200/90 bg-[#fafafb]">
      <div className="mx-auto flex h-14 max-w-6xl items-center justify-between px-4 md:px-6 gap-3">
        {/* Left: Brand Identity + Encryption Seal */}
        <div className="flex items-center gap-2.5 min-w-0">
          <div className="flex items-baseline gap-2 min-w-0">
            <h1 className="text-lg md:text-xl font-extrabold tracking-tight text-[#18181b]">
              NECTADA
            </h1>
            <span className="hidden sm:inline text-[10px] font-mono font-light text-zinc-500 tracking-tight whitespace-nowrap">
              AV.BRIDGE // LAB
            </span>
          </div>

          <span
            aria-hidden="true"
            className="hidden sm:inline-block h-3.5 w-px bg-zinc-300/80 shrink-0"
          />

          <span
            title={
              isEncryptedLink
                ? 'End-to-end AES-256-GCM encryption active'
                : 'AES-256-GCM encryption ready on standby'
            }
            aria-label={
              isEncryptedLink
                ? 'AES-256 encryption active'
                : 'AES-256 encryption ready on standby'
            }
            className={`inline-flex items-center gap-1 border px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-[0.14em] whitespace-nowrap transition-colors ${
              isEncryptedLink
                ? 'border-[#2eb846]/45 bg-[#2eb846]/10 text-[#19712a]'
                : 'border-zinc-200/90 bg-zinc-100/80 text-zinc-600'
            }`}
          >
            <ShieldCheck
              size={11}
              aria-hidden="true"
              className={isEncryptedLink ? 'text-[#2eb846] shrink-0' : 'text-zinc-500 shrink-0'}
            />
            AES-256
          </span>

          {isMockBrowser ? (
            <span className="hidden md:inline-flex items-center border border-zinc-300 bg-zinc-100 px-1.5 py-0.5 font-mono text-[9px] font-semibold uppercase tracking-wider text-zinc-600">
              SIMULATED
            </span>
          ) : null}
        </div>

        {/* Right: Quick Controls + Double-Diamond Core Node */}
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onOpenMacros}
            className="inline-flex items-center gap-1.5 h-9 px-3 rounded-none border border-zinc-300/90 bg-[#fafafb] font-mono text-[10px] font-bold uppercase tracking-wider text-[#27272a] hover:bg-[#18181b] hover:text-[#fafafb] hover:border-[#18181b] transition-colors cursor-pointer"
          >
            <Keyboard size={12} aria-hidden="true" />
            <span className="hidden md:inline">MACROS</span>
          </button>

          {/* HYDE Double-Diamond Link Node + Protocol Info & System Settings Popover */}
          <div className="relative" ref={popoverWrapperRef}>
            <button
              type="button"
              onClick={() => {
                setInfoOpen((o) => !o);
                setBeatTick((t) => t + 1);
              }}
              title={
                telemetry.connected
                  ? 'PC ↔ Phone Connected · System Settings'
                  : 'PC Ready · Waiting for Phone · System Settings'
              }
              aria-label={
                telemetry.connected
                  ? 'NectAda core connected — open telemetry and system settings'
                  : 'NectAda PC ready, phone disconnected — open telemetry and system settings'
              }
              aria-expanded={infoOpen}
              className={`relative flex items-center justify-center h-9 px-2.5 rounded-none border transition-colors cursor-pointer ${
                infoOpen
                  ? 'bg-[#18181b] text-[#fafafb] border-[#18181b]'
                  : telemetry.connected
                  ? 'bg-[#fafafb] text-[#18181b] border-[#2eb846]/70 hover:bg-[#2eb846]/[0.06] hover:border-[#2eb846]'
                  : 'bg-[#fafafb] text-[#27272a] border-zinc-300/90 hover:bg-zinc-100/90 hover:border-[#18181b]'
              }`}
            >
              <HydeDiamondNodeIcon
                open={infoOpen}
                beatTick={beatTick}
                connected={telemetry.connected}
              />
            </button>

            {infoOpen ? (
              <div
                ref={popoverPanelRef}
                style={{ transform: `translateX(calc(-50% + ${shiftX}px))` }}
                className="absolute left-1/2 top-full mt-2.5 w-80 max-h-[calc(100vh-5rem)] overflow-y-auto rounded-none border border-zinc-300/90 bg-[#fafafb] p-4 shadow-[8px_8px_0px_0px_rgba(24,24,27,0.14)] z-50"
              >
                <span
                  aria-hidden="true"
                  style={{ left: `calc(50% - ${shiftX}px)` }}
                  className="pointer-events-none absolute -top-1.5 -translate-x-1/2 h-2.5 w-2.5 rotate-45 bg-[#18181b] border-t border-l border-[#18181b]"
                />
                <div className="absolute top-0 left-0 w-full h-1 bg-[#18181b]" />
                <div className="flex items-center gap-2 mb-2 pt-1">
                  <ShieldCheck size={15} className="text-[#23993a] shrink-0" aria-hidden="true" />
                  <p className="font-mono text-[10px] font-bold uppercase tracking-[0.2em] text-[#18181b]">
                    // NECTADA_CORE_V{APP_VERSION}
                  </p>
                </div>
                <p className="text-xs text-zinc-600 leading-relaxed mb-3">
                  Lossless 48 kHz WASAPI audio &amp; DXVA hardware-decoded 1080p30 virtual camera
                  over Local-Only USB Tethering.
                </p>
                <div className="space-y-1.5 border-t border-zinc-200/80 pt-2.5 font-mono text-[10px] text-zinc-500">
                  <div className="flex justify-between">
                    <span>CONTROL</span>
                    <span className="font-bold text-[#18181b]">TCP :49200</span>
                  </div>
                  <div className="flex justify-between">
                    <span>MEDIA</span>
                    <span className="font-bold text-[#18181b]">TCP :49201 / :49203</span>
                  </div>
                  <div className="flex justify-between">
                    <span>VIRTUAL CAM</span>
                    <span
                      className={`font-bold ${
                        telemetry.vcam_registered ? 'text-[#1d7a2e]' : 'text-amber-700'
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
                            ? 'text-amber-700'
                            : 'text-[#1d7a2e]'
                          : 'text-zinc-600'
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
                <div className="mt-3 pt-3 border-t border-zinc-200/90 space-y-2.5">
                  <p className="font-mono text-[10px] font-bold uppercase tracking-[0.2em] text-[#18181b]">
                    // SYSTEM_SETTINGS
                  </p>

                  <div className="flex items-start justify-between gap-3 border border-zinc-200/90 bg-[#f3f3f6]/80 p-2.5">
                    <div className="min-w-0">
                      <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-[#18181b]">
                        Run in Background
                      </p>
                      <p className="text-[11px] text-zinc-600 leading-snug mt-0.5">
                        Keep in system tray icons instead of taskbar when closed.
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-pressed={systemSettings.runInBackground}
                      onClick={() => onToggleRunInBackground(!systemSettings.runInBackground)}
                      className={`shrink-0 inline-flex items-center gap-1.5 border px-2.5 py-1 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                        systemSettings.runInBackground
                          ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#19712a]'
                          : 'border-zinc-300 bg-[#fafafb] text-zinc-600 hover:bg-zinc-100'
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

                  <div className="flex items-start justify-between gap-3 border border-zinc-200/90 bg-[#f3f3f6]/80 p-2.5">
                    <div className="min-w-0">
                      <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-[#18181b]">
                        Start on Startup
                      </p>
                      <p className="text-[11px] text-zinc-600 leading-snug mt-0.5">
                        Launch silently in background tray on Windows sign-in.
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-pressed={systemSettings.launchOnStartup}
                      onClick={() => onToggleLaunchOnStartup(!systemSettings.launchOnStartup)}
                      className={`shrink-0 inline-flex items-center gap-1.5 border px-2.5 py-1 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                        systemSettings.launchOnStartup
                          ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#19712a]'
                          : 'border-zinc-300 bg-[#fafafb] text-zinc-600 hover:bg-zinc-100'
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

                  <div className="flex items-start justify-between gap-3 border border-zinc-200/90 bg-[#f3f3f6]/80 p-2.5">
                    <div className="min-w-0">
                      <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-[#18181b]">
                        USB Tether Guard
                      </p>
                      <p className="text-[11px] text-zinc-600 leading-snug mt-0.5">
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
                        className="shrink-0 inline-flex items-center border border-zinc-300 bg-[#fafafb] px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider text-red-700 hover:border-red-600 hover:bg-red-50 transition-colors cursor-pointer disabled:opacity-50"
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
                        className="shrink-0 inline-flex items-center border border-[#18181b] bg-[#18181b] px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider text-[#fafafb] hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-50"
                      >
                        {guardBusy === 'install' ? '...' : 'INSTALL'}
                      </button>
                    )}
                  </div>

                  <div className="pt-1 border-t border-zinc-200/90 space-y-2">
                    <p className="font-mono text-[10px] font-bold uppercase tracking-[0.2em] text-[#18181b] pt-1">
                      // SUPPORT_&_UPDATES
                    </p>
                    <div className="grid grid-cols-2 gap-1.5">
                      <button
                        type="button"
                        disabled={diagStatus === 'copying'}
                        onClick={() => void handleCopyDiagnostics()}
                        className={`inline-flex items-center justify-center gap-1.5 h-8 px-2 border font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer disabled:opacity-50 ${
                          diagStatus === 'copied'
                            ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#19712a]'
                            : diagStatus === 'error'
                            ? 'border-red-400 bg-red-50 text-red-700'
                            : 'border-zinc-300 bg-[#fafafb] text-[#27272a] hover:bg-[#18181b] hover:text-[#fafafb] hover:border-[#18181b]'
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
                        className="inline-flex items-center justify-center gap-1.5 h-8 px-2 border border-zinc-300 bg-[#fafafb] font-mono text-[9px] font-bold uppercase tracking-wider text-[#27272a] hover:bg-[#18181b] hover:text-[#fafafb] hover:border-[#18181b] transition-colors cursor-pointer disabled:opacity-50"
                      >
                        <RefreshCw
                          size={11}
                          aria-hidden="true"
                          className={checkingUpdates ? 'animate-spin' : ''}
                        />
                        {checkingUpdates ? 'CHECKING...' : 'CHECK UPDATES'}
                      </button>
                    </div>

                    {updateResult ? (
                      <div
                        role="status"
                        className={`border px-2.5 py-2 font-mono text-[10px] leading-snug ${
                          updateResult.error
                            ? 'border-amber-300 bg-amber-50/80 text-amber-900'
                            : updateResult.update_available && updateResult.latest_version
                            ? 'border-[#2eb846]/60 bg-[#2eb846]/10 text-[#19712a]'
                            : 'border-zinc-200 bg-[#f3f3f6] text-zinc-700'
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
                                className="inline-flex items-center gap-1 font-bold underline hover:text-[#18181b] shrink-0"
                              >
                                RELEASE
                                <ExternalLink size={10} aria-hidden="true" />
                              </a>
                            </div>
                            {updateResult.release_notes_preview ? (
                              <p className="text-[9px] text-zinc-700 line-clamp-2 font-sans">
                                {updateResult.release_notes_preview}
                              </p>
                            ) : null}
                          </div>
                        ) : (
                          <span className="font-bold text-[#1d7a2e]">
                            UP TO DATE · v{updateResult.current_version}
                          </span>
                        )}
                      </div>
                    ) : null}
                  </div>

                  <div className="pt-1 flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        setInfoOpen(false);
                        onHideToTray();
                      }}
                      className="flex-1 inline-flex items-center justify-center gap-1.5 h-8 px-2.5 border border-zinc-300 bg-[#fafafb] font-mono text-[10px] font-bold uppercase tracking-wider text-[#27272a] hover:bg-[#18181b] hover:text-[#fafafb] hover:border-[#18181b] transition-colors cursor-pointer"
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
                      className="inline-flex items-center justify-center gap-1.5 h-8 px-3 border border-red-300/90 bg-[#fafafb] font-mono text-[10px] font-bold uppercase tracking-wider text-red-700 hover:bg-red-600 hover:text-[#fafafb] hover:border-red-600 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                    >
                      <Power size={12} aria-hidden="true" />
                      DROP
                    </button>
                  </div>
                </div>
              </div>
            ) : null}
          </div>
        </div>
      </div>
    </header>
  );
});
