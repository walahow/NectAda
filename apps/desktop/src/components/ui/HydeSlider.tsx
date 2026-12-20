import { useEffect, useId, useRef, type CSSProperties, type ReactNode } from 'react';

interface HydeSliderProps {
  label: string;
  labelAction?: ReactNode;
  value: number;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  disabled?: boolean;
  onChange: (next: number) => void;
}

/**
 * Native <input type="range"> styled with HYDE's sharp square thumb and active fill CSS vars.
 */
export function HydeSlider({
  label,
  labelAction,
  value,
  min = 0,
  max = 150,
  step = 1,
  unit = '%',
  disabled = false,
  onChange,
}: HydeSliderProps) {
  const id = useId();
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.setProperty('--attr-min', String(min));
    el.style.setProperty('--attr-max', String(max));
    el.style.setProperty('--control-value', String(value));
  }, [value, min, max]);

  const formatted = `${Math.round(value)}${unit}`;

  return (
    <div className="space-y-1">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <label
            htmlFor={id}
            className="font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 whitespace-nowrap"
          >
            {label}
          </label>
          {labelAction}
        </div>
        <span className="font-mono text-[11px] font-bold tabular-nums text-zinc-900 shrink-0">
          {formatted}
        </span>
      </div>
      <input
        ref={inputRef}
        id={id}
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        aria-valuetext={formatted}
        onChange={(e) => onChange(Number(e.target.value))}
        className="hyde-slider"
        style={
          {
            '--attr-min': min,
            '--attr-max': max,
            '--control-value': value,
          } as CSSProperties
        }
      />
    </div>
  );
}
