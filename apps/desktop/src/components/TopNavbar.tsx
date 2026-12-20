import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Moon, Power, ShieldCheck, Usb, Wifi } from 'lucide-react';
import type { TelemetrySnapshot } from '../types/nectada';

interface TopNavbarProps {
  telemetry: TelemetrySnapshot;
  isMockBrowser: boolean;
  onToggleOledBlackout: (next: boolean) => void;
  onDisconnect: () => void;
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
  return (
    <span className="relative inline-flex items-center justify-center">
      <svg width="22" height="22" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <line
          x1="1"
          y1="12"
          x2="5.5"
          y2="12"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeOpacity="0.55"
        />
        <line
          x1="18.5"
          y1="12"
          x2="23"
          y2="12"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeOpacity="0.55"
        />
        <polygon
          points="12,3 21,12 12,21 3,12"
          fill={connected ? '#2eb846' : 'currentColor'}
          fillOpacity={open ? '0.24' : connected ? '0.22' : '0.12'}
        />
        <polygon
          points="12,5.2 18.8,12 12,18.8 5.2,12"
          stroke="currentColor"
          strokeWidth="1.75"
          fill="none"
        />
        <polygon
          points="12,10.5 13.5,12 12,13.5 10.5,12"
          fill={connected && !open ? '#2eb846' : 'currentColor'}
        />
      </svg>

      {connected && (
        <svg
          width="22"
          height="22"
          viewBox="0 0 24 24"
          fill="none"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 text-[#2eb846] animate-diamond-beat"
        >
          <polygon
            points="12,5.2 18.8,12 12,18.8 5.2,12"
            stroke="currentColor"
            strokeWidth="1.85"
            fill="none"
          />
        </svg>
      )}

      {beatTick > 0 && (
        <svg
          key={beatTick}
          width="22"
          height="22"
          viewBox="0 0 24 24"
          fill="none"
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 animate-diamond-explode"
        >
          <polygon
            points="12,5.2 18.8,12 12,18.8 5.2,12"
            stroke="currentColor"
            strokeWidth="1.75"
            fill="none"
          />
        </svg>
      )}
    </span>
  );
}

export function TopNavbar({
  telemetry,
  isMockBrowser,
  onToggleOledBlackout,
  onDisconnect,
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
    <header className="sticky top-0 z-40 w-full border-b border-zinc-200/80 bg-white/85 backdrop-blur-xl">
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

          {telemetry.connected && (
            <button
              type="button"
              onClick={onDisconnect}
              className="inline-flex items-center gap-1.5 h-9 px-3 rounded-none border border-red-200 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-red-600 hover:bg-red-600 hover:text-white hover:border-red-600 transition-colors cursor-pointer"
            >
              <Power size={12} aria-hidden="true" />
              <span className="hidden sm:inline">DROP</span>
            </button>
          )}

          {/* HYDE Diamond Link Node + Protocol Info Popover */}
          <div className="relative" ref={popoverWrapperRef}>
            <button
              type="button"
              onClick={() => {
                setInfoOpen((o) => !o);
                setBeatTick((t) => t + 1);
              }}
              aria-label="NectAda bridge telemetry details"
              aria-expanded={infoOpen}
              className={`relative flex items-center justify-center h-9 w-9 rounded-none border transition-colors cursor-pointer ${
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
                className="absolute left-1/2 top-full mt-2.5 w-72 rounded-none border border-zinc-300 bg-white p-4 shadow-[8px_8px_0px_0px_rgba(24,24,27,0.16)] z-50"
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
              </div>
            )}
          </div>
        </div>
      </div>
    </header>
  );
}
