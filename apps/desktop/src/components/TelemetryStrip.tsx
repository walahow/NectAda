import { useState } from 'react';
import { Activity } from 'lucide-react';
import type { TelemetrySnapshot } from '../types/nectada';

interface TelemetryStripProps {
  telemetry: TelemetrySnapshot;
  onPingImpulse: () => Promise<number>;
}

export function TelemetryStrip({ telemetry, onPingImpulse }: TelemetryStripProps) {
  const [lastProbeId, setLastProbeId] = useState<number | null>(null);
  const [probing, setProbing] = useState(false);

  const handleProbe = async () => {
    setProbing(true);
    try {
      const id = await onPingImpulse();
      setLastProbeId(id);
    } finally {
      setProbing(false);
    }
  };

  const linkLabel = !telemetry.connected
    ? 'IDLE'
    : telemetry.link_kind === 'usb'
    ? 'USB'
    : 'WI-FI';

  const audioFormat = `${(telemetry.sample_rate / 1000).toFixed(0)} KHZ / ${telemetry.bit_depth}-BIT`;

  const batteryTemp = telemetry.connected
    ? `${telemetry.phone_battery_pct}% · ${telemetry.phone_temp_c.toFixed(1)}°C`
    : '--';

  return (
    <section
      aria-label="Live link telemetry"
      className="border-b border-zinc-200 bg-white/95 backdrop-blur-sm"
    >
      <div className="mx-auto max-w-6xl px-4 md:px-6 py-2.5 flex flex-wrap items-center justify-between gap-3">
        <dl className="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-7 gap-x-5 gap-y-2 flex-1 min-w-0">
          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              LINK
            </dt>
            <dd
              className={`font-mono text-xs font-bold tabular-nums ${
                telemetry.connected ? 'text-[#2eb846]' : 'text-zinc-500'
              }`}
            >
              {linkLabel}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              RTT (MS)
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-zinc-900">
              {telemetry.connected ? telemetry.rtt_ms.toFixed(1) : '--'}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              JITTER (MS)
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-zinc-900">
              {telemetry.connected ? telemetry.jitter_ms.toFixed(1) : '--'}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              PHONE BUF (MS)
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-zinc-900">
              {telemetry.connected ? telemetry.phone_buffer_ms.toFixed(1) : '--'}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              DROPS
            </dt>
            <dd
              className={`font-mono text-xs font-bold tabular-nums ${
                telemetry.dropped_packets > 0 ? 'text-amber-600' : 'text-zinc-900'
              }`}
            >
              {telemetry.dropped_packets}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              AUDIO FORMAT
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-zinc-900 whitespace-nowrap">
              {audioFormat}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
              BATTERY / TEMP
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-zinc-900 whitespace-nowrap">
              {batteryTemp}
            </dd>
          </div>
        </dl>

        <div className="flex items-center gap-2 shrink-0">
          {lastProbeId !== null && (
            <span className="hidden xl:inline font-mono text-[10px] text-zinc-500 tabular-nums">
              PROBE #{lastProbeId}
            </span>
          )}
          <button
            type="button"
            disabled={!telemetry.connected || probing}
            onClick={handleProbe}
            className="inline-flex items-center gap-1.5 h-8 px-3 rounded-none border border-zinc-900 bg-zinc-900 text-white font-mono text-[10px] font-bold uppercase tracking-[0.14em] hover:bg-zinc-800 active:bg-black transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
          >
            <Activity size={12} aria-hidden="true" />
            {probing ? 'PROBING...' : 'PING IMPULSE'}
          </button>
        </div>
      </div>
    </section>
  );
}
