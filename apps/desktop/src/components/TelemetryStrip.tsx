import { memo } from 'react';
import type { TelemetrySnapshot } from '../types/nectada';

interface TelemetryStripProps {
  telemetry: TelemetrySnapshot;
}

export const TelemetryStrip = memo(function TelemetryStrip({ telemetry }: TelemetryStripProps) {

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
      className="border-b border-zinc-200 bg-white"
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
      </div>
    </section>
  );
});
