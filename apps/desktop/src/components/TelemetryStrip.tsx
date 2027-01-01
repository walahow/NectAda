import { memo } from 'react';
import type { TelemetrySnapshot } from '../types/nectada';

interface TelemetryStripProps {
  telemetry: TelemetrySnapshot;
}

export const TelemetryStrip = memo(function TelemetryStrip({ telemetry }: TelemetryStripProps) {
  const linkLabel = !telemetry.connected ? 'IDLE' : 'USB TETHER';

  const audioFormat = `${(telemetry.sample_rate / 1000).toFixed(0)} KHZ / ${telemetry.bit_depth}-BIT`;

  const batteryTemp = telemetry.connected
    ? `${telemetry.phone_battery_pct}% · ${telemetry.phone_temp_c.toFixed(1)}°C`
    : '--';

  return (
    <section
      aria-label="Live link telemetry"
      className="relative z-10 overflow-hidden border-b border-zinc-300/80 bg-[#f6f6f8]/95 backdrop-blur-xs"
    >
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-y-0 right-0 w-32 bayer-dither-fade opacity-65"
      />
      <div className="relative z-10 mx-auto max-w-6xl px-4 md:px-6 py-2.5 flex flex-wrap items-center justify-between gap-3">
        <dl className="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-7 gap-x-5 gap-y-2 flex-1 min-w-0">
          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              LINK
            </dt>
            <dd
              className={`inline-flex items-center gap-1.5 font-mono text-xs font-bold tabular-nums ${
                telemetry.connected ? 'text-[#1d7a2e]' : 'text-zinc-600'
              }`}
            >
              <span
                aria-hidden="true"
                className={`h-1.5 w-1.5 shrink-0 ${
                  telemetry.connected ? 'bg-[#2eb846]' : 'bg-zinc-400'
                }`}
              />
              {linkLabel}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              RTT (MS)
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-[#18181b]">
              {telemetry.connected ? telemetry.rtt_ms.toFixed(1) : '--'}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              JITTER (MS)
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-[#18181b]">
              {telemetry.connected ? telemetry.jitter_ms.toFixed(1) : '--'}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              PHONE BUF (MS)
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-[#18181b]">
              {telemetry.connected ? telemetry.phone_buffer_ms.toFixed(1) : '--'}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              DROPS
            </dt>
            <dd
              className={`font-mono text-xs font-bold tabular-nums ${
                telemetry.dropped_packets > 0 ? 'text-amber-700' : 'text-[#18181b]'
              }`}
            >
              {telemetry.dropped_packets}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              AUDIO FORMAT
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-[#18181b] whitespace-nowrap">
              {audioFormat}
            </dd>
          </div>

          <div>
            <dt className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-500">
              BATTERY / TEMP
            </dt>
            <dd className="font-mono text-xs font-bold tabular-nums text-[#18181b] whitespace-nowrap">
              {batteryTemp}
            </dd>
          </div>
        </dl>
      </div>
    </section>
  );
});
