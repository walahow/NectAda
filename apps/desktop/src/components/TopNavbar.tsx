import { memo, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { EyeOff, Moon, Power, ShieldCheck, Usb, Wifi } from 'lucide-react';
import type { SystemSettingsState, TelemetrySnapshot } from '../types/nectada';

interface TopNavbarProps {
  telemetry: TelemetrySnapshot;
  isMockBrowser: boolean;
  systemSettings: SystemSettingsState;
  onToggleOledBlackout: (next: boolean) => void;
  onDisconnect: () => void;
  onToggleRunInBackground: (next: boolean) => void;
  onToggleLaunchOnStartup: (next: boolean) => void;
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
  const leftOuter = '9,4.5 16.5,12 9,19.5 1.5,12';
  const leftStroke = '9,6.2 14.8,12 9,17.8 3.2,12';
  const leftCore = '9,10.7 10.3,12 9,13.3 7.7,12';
  const rightOuter = '31,4.5 38.5,12 31,19.5 23.5,12';
  const rightStroke = '31,6.2 36.8,12 31,17.8 25.2,12';
  const rightCore = '31,10.7 32.3,12 31,13.3 29.7,12';

  return (
    <span className="relative inline-flex items-center justify-center">
      <svg width="36" height="22" viewBox="0 0 40 24" fill="none" aria-hidden="true">
        <line
          x1="0.5"
          y1="12"
          x2="3.2"
          y2="12"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeOpacity="0.45"
        />
        <line
          x1="36.8"
          y1="12"
          x2="39.5"
          y2="12"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeOpacity="0.45"
        />
        {/* Connector bridge line between PC node & Android node */}
        <line
          x1="14.8"
          y1="12"
          x2="25.2"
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
          fill={connected ? '#2eb846' : 'currentColor'}
          fillOpacity={open ? '0.24' : connected ? '0.22' : '0.12'}
        />
        <polygon points={leftStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
        <polygon points={rightStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
        <polygon
          points={leftCore}
          fill={connected && !open ? '#2eb846' : 'currentColor'}
        />
        <polygon
          points={rightCore}
          fill={connected && !open ? '#2eb846' : 'currentColor'}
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
          <line x1="14.8" y1="12" x2="25.2" y2="12" stroke="currentColor" strokeWidth="1.75" />
          <polygon points={leftStroke} stroke="currentColor" strokeWidth="1.75" fill="none" />
          <polygon points={rightStroke} stroke="currentColor" strokeWidth="1.75" fill="none" />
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
          <line x1="14.8" y1="12" x2="25.2" y2="12" stroke="currentColor" strokeWidth="1.65" />
          <polygon points={leftStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
          <polygon points={rightStroke} stroke="currentColor" strokeWidth="1.65" fill="none" />
        </svg>
      )}
    </span>
  );
}

export const TopNavbar = memo(function TopNavbar({
  telemetry,
  isMockBrowser,
  systemSettings,
  onToggleOledBlackout,
  onDisconnect,
  onToggleRunInBackground,
  onToggleLaunchOnStartup,
  onHideToTray,
}: TopNavbarProps) {
  const [infoOpen, setInfoOpen] = useState(false);
  const [beatTick, setBeatTick] = useState(0);
  const [shiftX, setShiftX] = useState(0);
  const popoverWrapperRef = useRef<HTMLDivElement>(null);
  const popoverPanelRef = useRef<HTMLDivElement>(null);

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

  const transportLabel = !telemetry.connected
    ? 'STANDBY'
    : telemetry.link_kind === 'usb'
    ? 'USB ADB'
    : 'WI-FI 5G';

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
          {telemetry.connected && telemetry.link_kind === 'usb' && (
            <Usb size={12} className="text-zinc-700" aria-hidden="true" />
          )}
          {telemetry.connected && telemetry.link_kind === 'wifi' && (
            <Wifi size={12} className="text-zinc-700" aria-hidden="true" />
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
            aria-pressed={telemetry.oled_blackout}
            disabled={!telemetry.connected}
            onClick={() => onToggleOledBlackout(!telemetry.oled_blackout)}
            className={`inline-flex items-center gap-1.5 h-9 px-3 rounded-none border font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed ${
              telemetry.oled_blackout
                ? 'bg-zinc-900 text-white border-zinc-900'
                : 'bg-white text-zinc-800 border-zinc-200 hover:bg-zinc-900 hover:text-white hover:border-zinc-900'
            }`}
          >
            <Moon size={12} aria-hidden="true" />
            <span className="hidden md:inline">OLED BLACKOUT</span>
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
                className="absolute left-1/2 top-full mt-2.5 w-80 rounded-none border border-zinc-300 bg-white p-4 shadow-[8px_8px_0px_0px_rgba(24,24,27,0.16)] z-50"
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
                  over ADB USB or DSCP EF Wi-Fi.
                </p>
                <div className="space-y-1.5 border-t border-zinc-100 pt-2.5 font-mono text-[10px] text-zinc-500">
                  <div className="flex justify-between">
                    <span>CONTROL</span>
                    <span className="font-bold text-zinc-900">TCP :49200</span>
                  </div>
                  <div className="flex justify-between">
                    <span>MEDIA</span>
                    <span className="font-bold text-zinc-900">UDP :49201 / :49202</span>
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
