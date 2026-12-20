interface HydeSwitchProps {
  label: string;
  checked: boolean;
  disabled?: boolean;
  accent?: 'dark' | 'emerald';
  onChange: (next: boolean) => void;
}

/**
 * Architectural sharp-corner switch button with native role="switch" semantics.
 */
export function HydeSwitch({
  label,
  checked,
  disabled = false,
  accent = 'emerald',
  onChange,
}: HydeSwitchProps) {
  const activeTrack =
    accent === 'emerald'
      ? 'border-[#2eb846] bg-[#2eb846]/15'
      : 'border-zinc-900 bg-zinc-900';

  const activeKnob =
    accent === 'emerald'
      ? 'translate-x-5 bg-[#2eb846]'
      : 'translate-x-5 bg-white';

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`group relative inline-flex h-6 w-11 shrink-0 items-center rounded-none border p-0.5 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed ${
        checked
          ? activeTrack
          : 'border-zinc-300 bg-zinc-100 hover:border-zinc-400'
      }`}
    >
      <span
        aria-hidden="true"
        className={`block h-4 w-4 rounded-none transition-transform duration-150 ${
          checked ? activeKnob : 'translate-x-0 bg-zinc-500'
        }`}
      />
    </button>
  );
}
