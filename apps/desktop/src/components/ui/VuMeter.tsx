import { memo } from 'react';

interface VuMeterProps {
  label: string;
  level: number; // linear peak 0.0 to 1.0
  segments?: number;
  active?: boolean;
}

const MIN_DB = -54;
const DEFAULT_SEGMENTS = Array.from({ length: 24 }, (_, i) => i);
const SEGMENT_CACHE = new Map<number, number[]>([[24, DEFAULT_SEGMENTS]]);

function getSegmentIndices(count: number): number[] {
  let cached = SEGMENT_CACHE.get(count);
  if (!cached) {
    cached = Array.from({ length: count }, (_, i) => i);
    SEGMENT_CACHE.set(count, cached);
  }
  return cached;
}

/**
 * Segmented architectural VU meter scaled logarithmically in dBFS (-54 dB .. 0 dB)
 * with emerald nominal zone, amber hot zone (-12..-3 dB), and red peak zone (> -3 dB).
 */
export const VuMeter = memo(function VuMeter({
  label,
  level,
  segments = 24,
  active = true,
}: VuMeterProps) {
  const linear = Math.max(0, Math.min(1, active ? level : 0));
  const db = linear > 1e-5 ? 20 * Math.log10(linear) : MIN_DB;
  const norm = Math.max(0, Math.min(1, (db - MIN_DB) / -MIN_DB));
  const litCount = Math.round(norm * segments);
  const pct = Math.round(norm * 100);
  const readout = !active ? 'MUTE' : linear <= 1e-4 ? '-∞' : `${Math.round(db)}dB`;
  const indices = segments === 24 ? DEFAULT_SEGMENTS : getSegmentIndices(segments);

  return (
    <div className="flex items-center gap-2">
      <span className="w-5 shrink-0 font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-500">
        {label}
      </span>
      <div
        role="meter"
        aria-label={`${label} audio level`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        aria-valuetext={readout}
        className="grid flex-1 gap-[2px] border border-zinc-200 bg-zinc-100 p-[2px]"
        style={{ gridTemplateColumns: `repeat(${segments}, minmax(0, 1fr))` }}
      >
        {indices.map((i) => {
          const lit = i < litCount;
          const ratio = (i + 1) / segments;
          let color = 'bg-zinc-200';
          if (lit) {
            if (ratio > 0.92) color = 'bg-red-600';
            else if (ratio > 0.76) color = 'bg-amber-500';
            else color = 'bg-[#2eb846]';
          }
          return <span key={i} className={`h-2.5 rounded-none ${color}`} />;
        })}
      </div>
      <span className="w-10 shrink-0 text-right font-mono text-[10px] tabular-nums text-zinc-500">
        {readout}
      </span>
    </div>
  );
});
