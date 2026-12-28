import { memo, useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  FolderOpen,
  Keyboard,
  Plus,
  RotateCcw,
  Save,
  Trash2,
  X,
} from 'lucide-react';
import {
  browseMacroApp,
  getDockMacros,
  resetDockMacros,
  setDockMacros,
} from '../lib/tauriApi';
import type {
  CustomDockMacro,
  CustomMacroAction,
  DockMacroAccent,
} from '../types/nectada';

interface MacroEditorModalProps {
  open: boolean;
  connected: boolean;
  onClose: () => void;
}

const MAX_MACROS = 8;

const ACCENT_OPTIONS: {
  value: DockMacroAccent;
  label: string;
  swatch: string;
  activeClass: string;
}[] = [
  {
    value: 'neutral',
    label: 'NEUTRAL',
    swatch: 'bg-zinc-400',
    activeClass: 'border-zinc-900 bg-zinc-900 text-white',
  },
  {
    value: 'live',
    label: 'LIVE',
    swatch: 'bg-[#2eb846]',
    activeClass: 'border-[#2eb846] bg-[#2eb846]/15 text-[#0a4a1c]',
  },
  {
    value: 'amber',
    label: 'AMBER',
    swatch: 'bg-amber-500',
    activeClass: 'border-amber-500 bg-amber-50 text-amber-900',
  },
  {
    value: 'gold',
    label: 'GOLD',
    swatch: 'bg-yellow-500',
    activeClass: 'border-yellow-600 bg-yellow-50 text-yellow-950',
  },
];

const ACTION_KINDS: { value: CustomMacroAction['kind']; label: string }[] = [
  { value: 'hotkey', label: 'HOTKEY' },
  { value: 'preset', label: 'PRESET' },
  { value: 'nectada_toggle', label: 'TOGGLE' },
  { value: 'app_launch', label: 'APP LAUNCH' },
];

const MODIFIER_OPTIONS: { id: string; label: string }[] = [
  { id: 'ctrl', label: 'CTRL' },
  { id: 'shift', label: 'SHIFT' },
  { id: 'alt', label: 'ALT' },
  { id: 'win', label: 'WIN' },
];

const PRESET_OPTIONS: { value: string; label: string; defaultSublabel: string }[] = [
  { value: 'escape', label: 'ESC', defaultSublabel: 'KEY' },
  { value: 'snip', label: 'SNIP (Win+Shift+S)', defaultSublabel: 'WIN+SHIFT+S' },
  { value: 'task_view', label: 'TASK VIEW (Win+Tab)', defaultSublabel: 'WIN+TAB' },
  { value: 'emoji', label: 'EMOJI (Win+.)', defaultSublabel: 'WIN+.' },
  { value: 'show_desktop', label: 'DESKTOP (Win+D)', defaultSublabel: 'WIN+D' },
  { value: 'lock_pc', label: 'LOCK PC (Win+L)', defaultSublabel: 'WIN+L' },
  { value: 'mute_pc', label: 'MUTE PC', defaultSublabel: 'AUDIO MUTE' },
  { value: 'vol_up', label: 'VOL +', defaultSublabel: 'VOLUME UP' },
  { value: 'vol_down', label: 'VOL -', defaultSublabel: 'VOLUME DOWN' },
  { value: 'media_play_pause', label: 'PLAY / PAUSE', defaultSublabel: 'MEDIA' },
  { value: 'media_next', label: 'NEXT TRACK', defaultSublabel: 'MEDIA NEXT' },
  { value: 'media_prev', label: 'PREV TRACK', defaultSublabel: 'MEDIA PREV' },
];

const TOGGLE_OPTIONS: { value: string; label: string; defaultSublabel: string }[] = [
  { value: 'speaker', label: 'SPEAKER', defaultSublabel: 'TOGGLE SPK' },
  { value: 'mic', label: 'MIC', defaultSublabel: 'TOGGLE MIC' },
  { value: 'camera', label: 'CAMERA', defaultSublabel: 'TOGGLE CAM' },
  { value: 'lens', label: 'SWITCH LENS', defaultSublabel: 'CYCLE LENS' },
  { value: 'torch', label: 'TORCH', defaultSublabel: 'FLASHLIGHT' },
];

const QUICK_APP_CHIPS: { label: string; macroLabel: string; path: string; sublabel: string }[] = [
  { label: 'Terminal', macroLabel: 'TERMINAL', path: 'wt.exe', sublabel: 'WT.EXE' },
  { label: 'Notepad', macroLabel: 'NOTEPAD', path: 'notepad.exe', sublabel: 'NOTEPAD.EXE' },
  { label: 'Calculator', macroLabel: 'CALC', path: 'calc.exe', sublabel: 'CALC.EXE' },
  { label: 'Explorer', macroLabel: 'FILES', path: 'explorer.exe', sublabel: 'EXPLORER.EXE' },
];

const HOTKEY_KEY_GROUPS: { group: string; keys: { value: string; label: string }[] }[] = [
  {
    group: 'Letters',
    keys: 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map((k) => ({ value: k, label: k })),
  },
  {
    group: 'Digits',
    keys: '0123456789'.split('').map((k) => ({ value: k, label: k })),
  },
  {
    group: 'Function Keys',
    keys: Array.from({ length: 24 }, (_, idx) => {
      const k = `F${idx + 1}`;
      return { value: k, label: k };
    }),
  },
  {
    group: 'Navigation & Control',
    keys: [
      { value: 'ESC', label: 'ESC' },
      { value: 'TAB', label: 'TAB' },
      { value: 'ENTER', label: 'ENTER' },
      { value: 'SPACE', label: 'SPACE' },
      { value: 'BACKSPACE', label: 'BACKSPACE' },
      { value: 'DELETE', label: 'DELETE' },
      { value: 'INSERT', label: 'INSERT' },
      { value: 'HOME', label: 'HOME' },
      { value: 'END', label: 'END' },
      { value: 'PGUP', label: 'PGUP' },
      { value: 'PGDN', label: 'PGDN' },
      { value: 'UP', label: 'UP' },
      { value: 'DOWN', label: 'DOWN' },
      { value: 'LEFT', label: 'LEFT' },
      { value: 'RIGHT', label: 'RIGHT' },
      { value: 'PRTSC', label: 'PRTSC' },
    ],
  },
  {
    group: 'Punctuation',
    keys: [
      { value: 'PERIOD', label: '. (PERIOD)' },
      { value: 'COMMA', label: ', (COMMA)' },
      { value: 'MINUS', label: '- (MINUS)' },
      { value: 'EQUAL', label: '= (EQUAL)' },
    ],
  },
];

const SUPPORTED_KEYS_SET = new Set(
  HOTKEY_KEY_GROUPS.flatMap((g) => g.keys.map((k) => k.value))
);

function sortModifiers(mods: string[]): string[] {
  const order = ['ctrl', 'shift', 'alt', 'win'];
  const normalized = new Set(mods.map((m) => m.trim().toLowerCase()));
  return order.filter((m) => normalized.has(m));
}

function formatHotkeySublabel(modifiers: string[], key: string): string {
  const ordered = sortModifiers(modifiers).map((m) => m.toUpperCase());
  const cleanKey = key.trim().toUpperCase();
  const parts = cleanKey ? [...ordered, cleanKey] : ordered;
  return parts.join('+').slice(0, 20);
}

function deriveActionSublabel(action: CustomMacroAction): string {
  switch (action.kind) {
    case 'hotkey':
      return formatHotkeySublabel(action.modifiers, action.key);
    case 'preset': {
      const found = PRESET_OPTIONS.find((p) => p.value === action.preset);
      return found ? found.defaultSublabel : action.preset.toUpperCase().slice(0, 20);
    }
    case 'nectada_toggle': {
      const found = TOGGLE_OPTIONS.find((t) => t.value === action.target);
      return found ? found.defaultSublabel : action.target.toUpperCase().slice(0, 20);
    }
    case 'app_launch': {
      const base = action.path.trim().split(/[\\/]/).pop() ?? '';
      return base ? base.toUpperCase().slice(0, 20) : 'APP';
    }
  }
}

function mapKeyboardEventToKey(e: KeyboardEvent): string | null {
  const code = e.code;
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;

  switch (code) {
    case 'Escape':
      return 'ESC';
    case 'Tab':
      return 'TAB';
    case 'Enter':
    case 'NumpadEnter':
      return 'ENTER';
    case 'Space':
      return 'SPACE';
    case 'Backspace':
      return 'BACKSPACE';
    case 'Delete':
      return 'DELETE';
    case 'Insert':
      return 'INSERT';
    case 'Home':
      return 'HOME';
    case 'End':
      return 'END';
    case 'PageUp':
      return 'PGUP';
    case 'PageDown':
      return 'PGDN';
    case 'ArrowUp':
      return 'UP';
    case 'ArrowDown':
      return 'DOWN';
    case 'ArrowLeft':
      return 'LEFT';
    case 'ArrowRight':
      return 'RIGHT';
    case 'Period':
      return 'PERIOD';
    case 'Comma':
      return 'COMMA';
    case 'Minus':
      return 'MINUS';
    case 'Equal':
      return 'EQUAL';
    case 'PrintScreen':
      return 'PRTSC';
    default:
      break;
  }

  const upperKey = e.key.toUpperCase();
  if (/^[A-Z0-9]$/.test(upperKey)) return upperKey;
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(upperKey)) return upperKey;
  return null;
}

function accentSwatchClass(accent: DockMacroAccent): string {
  switch (accent) {
    case 'live':
      return 'bg-[#2eb846]';
    case 'amber':
      return 'bg-amber-500';
    case 'gold':
      return 'bg-yellow-500';
    default:
      return 'bg-zinc-400';
  }
}

function actionKindBadge(action: CustomMacroAction): string {
  switch (action.kind) {
    case 'hotkey':
      return 'HOTKEY';
    case 'preset':
      return 'PRESET';
    case 'nectada_toggle':
      return 'TOGGLE';
    case 'app_launch':
      return 'APP';
  }
}

function nextMacroId(existing: CustomDockMacro[]): string {
  const used = new Set(existing.map((m) => m.id));
  for (let i = 1; i <= 99; i++) {
    const candidate = `custom_${i}`;
    if (!used.has(candidate)) return candidate;
  }
  return `custom_${Date.now()}`;
}

export const MacroEditorModal = memo(function MacroEditorModal({
  open,
  connected,
  onClose,
}: MacroEditorModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const labelInputId = useId();
  const sublabelInputId = useId();
  const hotkeySelectId = useId();
  const presetSelectId = useId();
  const toggleSelectId = useId();
  const appPathInputId = useId();

  const [macros, setMacros] = useState<CustomDockMacro[]>([]);
  const [selectedIndex, setSelectedIndex] = useState<number>(0);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [browsing, setBrowsing] = useState(false);
  const [recordingHotkey, setRecordingHotkey] = useState(false);
  const [liveHeldMods, setLiveHeldMods] = useState<string[]>([]);
  const [hotkeyNotice, setHotkeyNotice] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [statusBanner, setStatusBanner] = useState<string | null>(null);

  // Track which macro IDs have had their sublabel manually customized by the user
  const customSublabelIdsRef = useRef<Set<string>>(new Set());
  const statusTimerRef = useRef<number | null>(null);

  const showTransientStatus = useCallback((msg: string) => {
    setStatusBanner(msg);
    if (statusTimerRef.current !== null) {
      window.clearTimeout(statusTimerRef.current);
    }
    statusTimerRef.current = window.setTimeout(() => {
      statusTimerRef.current = null;
      setStatusBanner(null);
    }, 2600);
  }, []);

  useEffect(() => {
    return () => {
      if (statusTimerRef.current !== null) {
        window.clearTimeout(statusTimerRef.current);
      }
    };
  }, []);

  // Sync native <dialog> showModal() / close() with React open prop
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (open) {
      if (!dialog.open) {
        dialog.showModal();
      }
    } else if (dialog.open) {
      dialog.close();
    }
  }, [open]);

  // Fallback light-dismiss for browsers without native <dialog closedby="any">
  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog || 'closedBy' in HTMLDialogElement.prototype) return;

    const isOutside = (e: PointerEvent) => {
      const rect = dialog.getBoundingClientRect();
      return (
        e.clientX < rect.left ||
        e.clientX > rect.right ||
        e.clientY < rect.top ||
        e.clientY > rect.bottom
      );
    };

    let pressedOutside = false;
    const onPointerDown = (e: PointerEvent) => {
      pressedOutside = isOutside(e);
    };
    const onPointerUp = (e: PointerEvent) => {
      if (pressedOutside && isOutside(e) && !recordingHotkey) {
        dialog.close();
      }
      pressedOutside = false;
    };

    dialog.addEventListener('pointerdown', onPointerDown);
    dialog.addEventListener('pointerup', onPointerUp);
    return () => {
      dialog.removeEventListener('pointerdown', onPointerDown);
      dialog.removeEventListener('pointerup', onPointerUp);
    };
  }, [recordingHotkey]);

  // Load persisted dock macros every time the modal opens
  useEffect(() => {
    if (!open) {
      setRecordingHotkey(false);
      setLiveHeldMods([]);
      setHotkeyNotice(null);
      return;
    }

    let cancelled = false;
    setLoading(true);
    setErrorMsg(null);
    setStatusBanner(null);

    getDockMacros()
      .then((loaded) => {
        if (cancelled) return;
        setMacros(loaded);
        setSelectedIndex(0);
        // Mark any existing macro whose sublabel differs from derived auto-sublabel as customized
        const customized = new Set<string>();
        for (const m of loaded) {
          const derived = deriveActionSublabel(m.action);
          if (m.sublabel.trim() !== '' && m.sublabel.trim().toUpperCase() !== derived.toUpperCase()) {
            customized.add(m.id);
          }
        }
        customSublabelIdsRef.current = customized;
      })
      .catch((err) => {
        if (cancelled) return;
        setErrorMsg(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open]);

  const selectedMacro = macros[selectedIndex] ?? null;

  const updateSelected = useCallback(
    (updater: (prev: CustomDockMacro) => CustomDockMacro) => {
      setMacros((prev) =>
        prev.map((item, idx) => (idx === selectedIndex ? updater(item) : item))
      );
      setErrorMsg(null);
    },
    [selectedIndex]
  );

  // Stop recording if user switches selected macro or action kind
  useEffect(() => {
    setRecordingHotkey(false);
    setLiveHeldMods([]);
    setHotkeyNotice(null);
  }, [selectedIndex, selectedMacro?.action.kind]);

  // Interactive "RECORD KEYS" chord listener
  useEffect(() => {
    if (!open || !recordingHotkey || !selectedMacro) return;

    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      const mods: string[] = [];
      if (e.ctrlKey) mods.push('ctrl');
      if (e.shiftKey) mods.push('shift');
      if (e.altKey) mods.push('alt');
      if (e.metaKey) mods.push('win');
      setLiveHeldMods(mods);

      // Bare Escape cancels recording without closing the modal
      if (e.key === 'Escape' && mods.length === 0) {
        setRecordingHotkey(false);
        setLiveHeldMods([]);
        setHotkeyNotice(null);
        return;
      }

      // Ignore standalone modifier keypresses while user builds a chord
      if (
        e.key === 'Control' ||
        e.key === 'Shift' ||
        e.key === 'Alt' ||
        e.key === 'Meta' ||
        e.key === 'OS'
      ) {
        return;
      }

      const mappedKey = mapKeyboardEventToKey(e);
      if (!mappedKey) {
        setHotkeyNotice(`Unsupported key "${e.key}" — pick from the dropdown below.`);
        return;
      }

      if (mods.includes('ctrl') && mods.includes('alt') && mappedKey === 'DELETE') {
        setHotkeyNotice('Ctrl+Alt+Delete is blocked by Windows security.');
        return;
      }

      const nextAction: CustomMacroAction = {
        kind: 'hotkey',
        modifiers: mods,
        key: mappedKey,
      };
      const autoSub = formatHotkeySublabel(mods, mappedKey);

      updateSelected((prev) => {
        const isCustomized = customSublabelIdsRef.current.has(prev.id);
        return {
          ...prev,
          sublabel: isCustomized ? prev.sublabel : autoSub,
          action: nextAction,
        };
      });

      setRecordingHotkey(false);
      setLiveHeldMods([]);
      setHotkeyNotice(null);
    };

    const onKeyUp = (e: KeyboardEvent) => {
      const mods: string[] = [];
      if (e.ctrlKey) mods.push('ctrl');
      if (e.shiftKey) mods.push('shift');
      if (e.altKey) mods.push('alt');
      if (e.metaKey) mods.push('win');
      setLiveHeldMods(mods);
    };

    window.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('keyup', onKeyUp, true);
    return () => {
      window.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('keyup', onKeyUp, true);
    };
  }, [open, recordingHotkey, selectedMacro, updateSelected]);

  const handleAddMacro = () => {
    if (macros.length >= MAX_MACROS) return;
    const id = nextMacroId(macros);
    const created: CustomDockMacro = {
      id,
      label: `MACRO ${macros.length + 1}`,
      sublabel: 'CTRL+SHIFT+M',
      accent: 'neutral',
      action: { kind: 'hotkey', modifiers: ['ctrl', 'shift'], key: 'M' },
    };
    setMacros((prev) => [...prev, created]);
    setSelectedIndex(macros.length);
    setErrorMsg(null);
  };

  const handleMove = (idx: number, delta: -1 | 1) => {
    const target = idx + delta;
    if (target < 0 || target >= macros.length) return;
    setMacros((prev) => {
      const next = [...prev];
      const [moved] = next.splice(idx, 1);
      next.splice(target, 0, moved);
      return next;
    });
    if (selectedIndex === idx) {
      setSelectedIndex(target);
    } else if (selectedIndex === target) {
      setSelectedIndex(idx);
    }
  };

  const handleDelete = (idx: number) => {
    if (macros.length <= 1) return;
    const removed = macros[idx];
    if (removed) {
      customSublabelIdsRef.current.delete(removed.id);
    }
    setMacros((prev) => prev.filter((_, i) => i !== idx));
    setSelectedIndex((prevIdx) => {
      if (idx < prevIdx) return prevIdx - 1;
      if (prevIdx >= macros.length - 1) return Math.max(0, macros.length - 2);
      return prevIdx;
    });
  };

  const handleActionKindChange = (kind: CustomMacroAction['kind']) => {
    if (!selectedMacro || selectedMacro.action.kind === kind) return;
    let nextAction: CustomMacroAction;
    switch (kind) {
      case 'hotkey':
        nextAction = { kind: 'hotkey', modifiers: ['ctrl', 'shift'], key: 'M' };
        break;
      case 'preset':
        nextAction = { kind: 'preset', preset: 'snip' };
        break;
      case 'nectada_toggle':
        nextAction = { kind: 'nectada_toggle', target: 'mic' };
        break;
      case 'app_launch':
        nextAction = { kind: 'app_launch', path: 'wt.exe' };
        break;
    }
    const autoSub = deriveActionSublabel(nextAction);
    updateSelected((prev) => ({
      ...prev,
      sublabel: customSublabelIdsRef.current.has(prev.id) ? prev.sublabel : autoSub,
      action: nextAction,
    }));
  };

  const handleToggleModifier = (modId: string) => {
    if (!selectedMacro || selectedMacro.action.kind !== 'hotkey') return;
    const current = selectedMacro.action.modifiers.map((m) => m.toLowerCase());
    const nextMods = current.includes(modId)
      ? current.filter((m) => m !== modId)
      : sortModifiers([...current, modId]);

    if (
      nextMods.includes('ctrl') &&
      nextMods.includes('alt') &&
      selectedMacro.action.key.toUpperCase() === 'DELETE'
    ) {
      setHotkeyNotice('Ctrl+Alt+Delete is blocked by Windows security.');
      return;
    }

    setHotkeyNotice(null);
    const nextAction: CustomMacroAction = {
      kind: 'hotkey',
      modifiers: nextMods,
      key: selectedMacro.action.key,
    };
    const autoSub = formatHotkeySublabel(nextMods, selectedMacro.action.key);
    updateSelected((prev) => ({
      ...prev,
      sublabel: customSublabelIdsRef.current.has(prev.id) ? prev.sublabel : autoSub,
      action: nextAction,
    }));
  };

  const handleHotkeyKeyChange = (nextKey: string) => {
    if (!selectedMacro || selectedMacro.action.kind !== 'hotkey') return;
    const mods = sortModifiers(selectedMacro.action.modifiers);
    if (mods.includes('ctrl') && mods.includes('alt') && nextKey === 'DELETE') {
      setHotkeyNotice('Ctrl+Alt+Delete is blocked by Windows security.');
      return;
    }
    setHotkeyNotice(null);
    const nextAction: CustomMacroAction = { kind: 'hotkey', modifiers: mods, key: nextKey };
    const autoSub = formatHotkeySublabel(mods, nextKey);
    updateSelected((prev) => ({
      ...prev,
      sublabel: customSublabelIdsRef.current.has(prev.id) ? prev.sublabel : autoSub,
      action: nextAction,
    }));
  };

  const handleBrowseApp = async () => {
    if (!selectedMacro || selectedMacro.action.kind !== 'app_launch') return;
    setBrowsing(true);
    setErrorMsg(null);
    try {
      const picked = await browseMacroApp();
      if (picked) {
        const nextAction: CustomMacroAction = { kind: 'app_launch', path: picked };
        const autoSub = deriveActionSublabel(nextAction);
        updateSelected((prev) => ({
          ...prev,
          sublabel: customSublabelIdsRef.current.has(prev.id) ? prev.sublabel : autoSub,
          action: nextAction,
        }));
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBrowsing(false);
    }
  };

  const handleResetDefaults = async () => {
    setResetting(true);
    setErrorMsg(null);
    try {
      const defaults = await resetDockMacros();
      setMacros(defaults);
      setSelectedIndex(0);
      customSublabelIdsRef.current = new Set();
      showTransientStatus(connected ? 'DEFAULTS RESTORED & SYNCED ✓' : 'DEFAULTS RESTORED ✓');
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setResetting(false);
    }
  };

  const handleSave = async () => {
    if (macros.length === 0) return;

    // Client-side guard before IPC round-trip
    for (const m of macros) {
      if (m.action.kind === 'hotkey') {
        const mods = m.action.modifiers.map((x) => x.toLowerCase());
        if (mods.includes('ctrl') && mods.includes('alt') && m.action.key.toUpperCase() === 'DELETE') {
          setErrorMsg(`"${m.label || m.id}": Ctrl+Alt+Delete is blocked by Windows security.`);
          return;
        }
        if (!m.action.key.trim()) {
          setErrorMsg(`"${m.label || m.id}": Select a key for this hotkey macro.`);
          return;
        }
      } else if (m.action.kind === 'app_launch' && !m.action.path.trim()) {
        setErrorMsg(`"${m.label || m.id}": Enter or browse an application path.`);
        return;
      }
    }

    setSaving(true);
    setErrorMsg(null);
    try {
      const saved = await setDockMacros(macros);
      setMacros(saved);
      setSelectedIndex((prev) => Math.min(prev, Math.max(0, saved.length - 1)));
      showTransientStatus(connected ? 'SAVED & SYNCED TO PHONE ✓' : 'SAVED LOCALLY · WILL SYNC ON LINK ✓');
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const unknownToggleOption = useMemo(() => {
    if (!selectedMacro || selectedMacro.action.kind !== 'nectada_toggle') return null;
    const t = selectedMacro.action.target;
    return TOGGLE_OPTIONS.some((o) => o.value === t) ? null : t;
  }, [selectedMacro]);

  const unknownPresetOption = useMemo(() => {
    if (!selectedMacro || selectedMacro.action.kind !== 'preset') return null;
    const p = selectedMacro.action.preset;
    return PRESET_OPTIONS.some((o) => o.value === p) ? null : p;
  }, [selectedMacro]);

  const unknownHotkeyKey = useMemo(() => {
    if (!selectedMacro || selectedMacro.action.kind !== 'hotkey') return null;
    const k = selectedMacro.action.key.toUpperCase();
    return k && !SUPPORTED_KEYS_SET.has(k) ? k : null;
  }, [selectedMacro]);

  return (
    <dialog
      ref={dialogRef}
      {...({ closedby: 'any' } as Record<string, string>)}
      aria-labelledby={titleId}
      onCancel={(e) => {
        if (recordingHotkey) {
          e.preventDefault();
          setRecordingHotkey(false);
          setLiveHeldMods([]);
        }
      }}
      onClose={(e) => {
        e.currentTarget.returnValue = '';
        setRecordingHotkey(false);
        setLiveHeldMods([]);
        onClose();
      }}
      className="hyde-dialog rounded-none max-w-[94vw] max-h-[88vh] overflow-hidden"
    >
      <div className="flex flex-col w-[min(92vw,840px)] max-h-[88vh] bg-white text-zinc-900">
        {/* Top architectural bar */}
        <div className="h-1 w-full bg-zinc-900 shrink-0" />

        {/* Header */}
        <div className="flex items-center justify-between gap-3 border-b border-zinc-200 px-5 py-3.5 shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center border border-zinc-200 bg-zinc-50 text-zinc-900">
              <Keyboard size={15} aria-hidden="true" />
            </div>
            <div className="min-w-0">
              <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.2em] text-zinc-400">
                // OLED_DECK · CUSTOM_MACROS
              </p>
              <h1
                id={titleId}
                className="text-sm font-extrabold tracking-tight text-zinc-900 truncate"
              >
                Phone Deck Macro Editor
              </h1>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <span
              className={`hidden sm:inline-flex items-center gap-1.5 border px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider ${
                connected
                  ? 'border-[#2eb846]/50 bg-[#2eb846]/10 text-[#1d7a2e]'
                  : 'border-zinc-300 bg-zinc-50 text-zinc-500'
              }`}
            >
              <span
                aria-hidden="true"
                className={`h-1.5 w-1.5 ${connected ? 'bg-[#2eb846]' : 'bg-zinc-400'}`}
              />
              {connected ? 'LIVE SYNC READY' : 'OFFLINE · SYNC ON LINK'}
            </span>

            <button
              type="button"
              onClick={() => dialogRef.current?.close()}
              aria-label="Close macro editor"
              className="inline-flex h-8 w-8 items-center justify-center border border-zinc-200 bg-white text-zinc-700 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer"
            >
              <X size={14} aria-hidden="true" />
            </button>
          </div>
        </div>

        {/* Main 2-column editor body */}
        <div className="grid grid-cols-1 md:grid-cols-12 flex-1 min-h-0 overflow-y-auto">
          {/* Left Column: Deck Button Slots (1-8) */}
          <div className="md:col-span-5 border-b md:border-b-0 md:border-r border-zinc-200 bg-zinc-50/60 p-4 flex flex-col gap-3">
            <div className="flex items-center justify-between gap-2">
              <span className="font-mono text-[10px] font-bold uppercase tracking-[0.16em] text-zinc-600">
                DECK BUTTONS ({macros.length}/{MAX_MACROS})
              </span>
              <button
                type="button"
                disabled={loading || macros.length >= MAX_MACROS}
                onClick={handleAddMacro}
                className="inline-flex items-center gap-1 h-7 px-2.5 border border-zinc-900 bg-zinc-900 font-mono text-[9px] font-bold uppercase tracking-wider text-white hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
              >
                <Plus size={11} aria-hidden="true" />
                ADD MACRO
              </button>
            </div>

            {loading ? (
              <div className="border border-dashed border-zinc-300 bg-white px-3 py-8 text-center font-mono text-[10px] uppercase tracking-wider text-zinc-400">
                LOADING MACROS...
              </div>
            ) : (
              <ul className="space-y-1.5 flex-1">
                {macros.map((macro, idx) => {
                  const isSelected = idx === selectedIndex;
                  return (
                    <li
                      key={macro.id}
                      className={`group flex items-center gap-1.5 border transition-colors ${
                        isSelected
                          ? 'border-zinc-900 bg-white shadow-[3px_3px_0px_0px_rgba(24,24,27,0.12)]'
                          : 'border-zinc-200 bg-white/80 hover:border-zinc-400'
                      }`}
                    >
                      <button
                        type="button"
                        onClick={() => setSelectedIndex(idx)}
                        aria-current={isSelected ? 'true' : undefined}
                        className="flex flex-1 items-center gap-2.5 px-2.5 py-2 text-left min-w-0 cursor-pointer"
                      >
                        <span className="font-mono text-[9px] font-bold tabular-nums text-zinc-400 shrink-0">
                          {String(idx + 1).padStart(2, '0')}
                        </span>
                        <span
                          aria-hidden="true"
                          className={`h-2.5 w-2.5 shrink-0 ${accentSwatchClass(macro.accent)}`}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5 min-w-0">
                            <span className="font-mono text-[11px] font-bold uppercase tracking-wide text-zinc-900 truncate">
                              {macro.label || `MACRO ${idx + 1}`}
                            </span>
                            <span className="shrink-0 border border-zinc-200 bg-zinc-50 px-1 py-0.5 font-mono text-[8px] font-bold uppercase tracking-wider text-zinc-500">
                              {actionKindBadge(macro.action)}
                            </span>
                          </div>
                          <p className="font-mono text-[9px] text-zinc-500 truncate mt-0.5">
                            {macro.sublabel || '—'}
                          </p>
                        </div>
                      </button>

                      {/* Reorder & Delete Controls */}
                      <div className="flex items-center pr-1.5 gap-0.5 shrink-0">
                        <button
                          type="button"
                          disabled={idx === 0}
                          onClick={() => handleMove(idx, -1)}
                          aria-label={`Move ${macro.label || `macro ${idx + 1}`} up`}
                          className="inline-flex h-6 w-6 items-center justify-center border border-transparent text-zinc-500 hover:border-zinc-300 hover:bg-zinc-100 hover:text-zinc-900 cursor-pointer disabled:opacity-25 disabled:cursor-not-allowed"
                        >
                          <ArrowUp size={11} aria-hidden="true" />
                        </button>
                        <button
                          type="button"
                          disabled={idx === macros.length - 1}
                          onClick={() => handleMove(idx, 1)}
                          aria-label={`Move ${macro.label || `macro ${idx + 1}`} down`}
                          className="inline-flex h-6 w-6 items-center justify-center border border-transparent text-zinc-500 hover:border-zinc-300 hover:bg-zinc-100 hover:text-zinc-900 cursor-pointer disabled:opacity-25 disabled:cursor-not-allowed"
                        >
                          <ArrowDown size={11} aria-hidden="true" />
                        </button>
                        <button
                          type="button"
                          disabled={macros.length <= 1}
                          onClick={() => handleDelete(idx)}
                          aria-label={`Delete ${macro.label || `macro ${idx + 1}`}`}
                          title={macros.length <= 1 ? 'At least 1 deck button is required' : 'Delete macro'}
                          className="inline-flex h-6 w-6 items-center justify-center border border-transparent text-zinc-400 hover:border-red-300 hover:bg-red-50 hover:text-red-600 cursor-pointer disabled:opacity-25 disabled:cursor-not-allowed"
                        >
                          <Trash2 size={11} aria-hidden="true" />
                        </button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}

            <div className="pt-2 border-t border-zinc-200 flex items-center justify-between gap-2">
              <button
                type="button"
                disabled={resetting || loading}
                onClick={() => void handleResetDefaults()}
                className="inline-flex items-center gap-1.5 h-8 px-2.5 border border-zinc-300 bg-white font-mono text-[9px] font-bold uppercase tracking-wider text-zinc-700 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer disabled:opacity-50"
              >
                <RotateCcw size={11} aria-hidden="true" />
                {resetting ? 'RESETTING...' : 'RESET DEFAULTS'}
              </button>
              <span className="font-mono text-[9px] text-zinc-400">
                MAX {MAX_MACROS} SLOTS
              </span>
            </div>
          </div>

          {/* Right Column: Selected Macro Editor */}
          <div className="md:col-span-7 p-5 space-y-4">
            {selectedMacro ? (
              <>
                {/* Label & Sublabel */}
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div className="space-y-1">
                    <div className="flex items-center justify-between">
                      <label
                        htmlFor={labelInputId}
                        className="font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-600"
                      >
                        LABEL
                      </label>
                      <span className="font-mono text-[9px] tabular-nums text-zinc-400">
                        {selectedMacro.label.length}/18
                      </span>
                    </div>
                    <input
                      id={labelInputId}
                      type="text"
                      maxLength={18}
                      autoFocus
                      value={selectedMacro.label}
                      onChange={(e) =>
                        updateSelected((prev) => ({
                          ...prev,
                          label: e.target.value.slice(0, 18),
                        }))
                      }
                      placeholder="e.g. MUTE DISCORD"
                      className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-xs font-bold uppercase tracking-wide text-zinc-900 placeholder:font-normal placeholder:normal-case placeholder:text-zinc-400"
                    />
                  </div>

                  <div className="space-y-1">
                    <div className="flex items-center justify-between">
                      <label
                        htmlFor={sublabelInputId}
                        className="font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-600"
                      >
                        SUBLABEL
                      </label>
                      <span className="font-mono text-[9px] tabular-nums text-zinc-400">
                        {selectedMacro.sublabel.length}/20
                      </span>
                    </div>
                    <input
                      id={sublabelInputId}
                      type="text"
                      maxLength={20}
                      value={selectedMacro.sublabel}
                      onChange={(e) => {
                        const val = e.target.value.slice(0, 20);
                        if (val.trim() === '') {
                          customSublabelIdsRef.current.delete(selectedMacro.id);
                        } else {
                          customSublabelIdsRef.current.add(selectedMacro.id);
                        }
                        updateSelected((prev) => ({
                          ...prev,
                          sublabel: val,
                        }));
                      }}
                      placeholder="e.g. CTRL+SHIFT+M"
                      className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-xs text-zinc-800 placeholder:text-zinc-400"
                    />
                  </div>
                </div>

                {/* Accent Selector */}
                <div className="space-y-1.5">
                  <span className="block font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-600">
                    ACCENT
                  </span>
                  <div className="grid grid-cols-4 gap-1.5">
                    {ACCENT_OPTIONS.map((opt) => {
                      const active = selectedMacro.accent === opt.value;
                      return (
                        <button
                          key={opt.value}
                          type="button"
                          aria-pressed={active}
                          onClick={() =>
                            updateSelected((prev) => ({ ...prev, accent: opt.value }))
                          }
                          className={`inline-flex items-center justify-center gap-1.5 h-8 px-2 border font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                            active
                              ? opt.activeClass
                              : 'border-zinc-200 bg-zinc-50 text-zinc-600 hover:bg-white hover:border-zinc-400'
                          }`}
                        >
                          <span
                            aria-hidden="true"
                            className={`h-2 w-2 shrink-0 ${opt.swatch}`}
                          />
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                {/* Action Type Segmented Selector */}
                <div className="space-y-1.5">
                  <span className="block font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-600">
                    ACTION TYPE
                  </span>
                  <div className="grid grid-cols-4 border border-zinc-300 bg-zinc-50">
                    {ACTION_KINDS.map((kindOpt, idx) => {
                      const active = selectedMacro.action.kind === kindOpt.value;
                      return (
                        <button
                          key={kindOpt.value}
                          type="button"
                          aria-pressed={active}
                          onClick={() => handleActionKindChange(kindOpt.value)}
                          className={`h-9 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                            idx > 0 ? 'border-l border-zinc-300' : ''
                          } ${
                            active
                              ? 'bg-zinc-900 text-white'
                              : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
                          }`}
                        >
                          {kindOpt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                {/* Action-Specific Editor Panel */}
                <div className="border border-zinc-200 bg-zinc-50/70 p-3.5 space-y-3">
                  {selectedMacro.action.kind === 'hotkey' && (
                    <>
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div>
                          <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-900">
                            KEYBOARD SHORTCUT
                          </p>
                          <p className="text-[11px] text-zinc-500">
                            Record a chord or pick modifiers &amp; key manually.
                          </p>
                        </div>

                        <button
                          type="button"
                          aria-pressed={recordingHotkey}
                          onClick={() => {
                            setHotkeyNotice(null);
                            setLiveHeldMods([]);
                            setRecordingHotkey((r) => !r);
                          }}
                          className={`inline-flex items-center gap-1.5 h-8 px-3 border font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                            recordingHotkey
                              ? 'border-[#2eb846] bg-[#2eb846] text-white'
                              : 'border-zinc-900 bg-zinc-900 text-white hover:bg-zinc-800'
                          }`}
                        >
                          {recordingHotkey ? (
                            <>
                              <span className="h-2 w-2 bg-white animate-terminal-blink" />
                              {liveHeldMods.length > 0
                                ? `${liveHeldMods.map((m) => m.toUpperCase()).join('+')}+...`
                                : 'PRESS KEYS (ESC CANCEL)'}
                            </>
                          ) : (
                            <>
                              <Keyboard size={12} aria-hidden="true" />
                              RECORD KEYS
                            </>
                          )}
                        </button>
                      </div>

                      {/* Manual Modifier Toggles + Key Dropdown */}
                      <div className="grid grid-cols-1 sm:grid-cols-12 gap-2.5 items-end">
                        <div className="sm:col-span-7 space-y-1">
                          <span className="block font-mono text-[9px] font-semibold uppercase tracking-[0.14em] text-zinc-500">
                            MODIFIERS
                          </span>
                          <div className="grid grid-cols-4 gap-1">
                            {MODIFIER_OPTIONS.map((mod) => {
                              const active = selectedMacro.action.kind === 'hotkey' &&
                                selectedMacro.action.modifiers
                                  .map((m) => m.toLowerCase())
                                  .includes(mod.id);
                              return (
                                <button
                                  key={mod.id}
                                  type="button"
                                  aria-pressed={active}
                                  onClick={() => handleToggleModifier(mod.id)}
                                  className={`h-8 border font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                                    active
                                      ? 'border-zinc-900 bg-zinc-900 text-white'
                                      : 'border-zinc-300 bg-white text-zinc-600 hover:border-zinc-500 hover:text-zinc-900'
                                  }`}
                                >
                                  {mod.label}
                                </button>
                              );
                            })}
                          </div>
                        </div>

                        <div className="sm:col-span-5 space-y-1">
                          <label
                            htmlFor={hotkeySelectId}
                            className="block font-mono text-[9px] font-semibold uppercase tracking-[0.14em] text-zinc-500"
                          >
                            KEY
                          </label>
                          <select
                            id={hotkeySelectId}
                            value={selectedMacro.action.key.toUpperCase()}
                            onChange={(e) => handleHotkeyKeyChange(e.target.value)}
                            className="h-8 w-full rounded-none border border-zinc-300 bg-white px-2 font-mono text-[11px] font-bold text-zinc-900"
                          >
                            {unknownHotkeyKey && (
                              <option value={unknownHotkeyKey}>{unknownHotkeyKey}</option>
                            )}
                            {HOTKEY_KEY_GROUPS.map((grp) => (
                              <optgroup key={grp.group} label={grp.group}>
                                {grp.keys.map((k) => (
                                  <option key={k.value} value={k.value}>
                                    {k.label}
                                  </option>
                                ))}
                              </optgroup>
                            ))}
                          </select>
                        </div>
                      </div>

                      {/* Chord Preview Strip */}
                      <div className="flex items-center justify-between border border-zinc-200 bg-white px-2.5 py-1.5 font-mono text-[10px]">
                        <span className="text-zinc-500 uppercase tracking-wider">CHORD</span>
                        <span className="font-bold tracking-wider text-zinc-900">
                          {formatHotkeySublabel(
                            selectedMacro.action.modifiers,
                            selectedMacro.action.key
                          ) || 'NONE'}
                        </span>
                      </div>

                      {hotkeyNotice && (
                        <p
                          role="status"
                          className="flex items-center gap-1.5 border border-amber-300 bg-amber-50 px-2.5 py-1.5 font-mono text-[10px] text-amber-900"
                        >
                          <AlertTriangle size={12} className="shrink-0" aria-hidden="true" />
                          {hotkeyNotice}
                        </p>
                      )}
                    </>
                  )}

                  {selectedMacro.action.kind === 'preset' && (
                    <div className="space-y-1.5">
                      <label
                        htmlFor={presetSelectId}
                        className="block font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-700"
                      >
                        WINDOWS / MEDIA PRESET
                      </label>
                      <select
                        id={presetSelectId}
                        value={selectedMacro.action.preset}
                        onChange={(e) => {
                          const nextPreset = e.target.value;
                          const nextAction: CustomMacroAction = {
                            kind: 'preset',
                            preset: nextPreset,
                          };
                          const autoSub = deriveActionSublabel(nextAction);
                          updateSelected((prev) => ({
                            ...prev,
                            sublabel: customSublabelIdsRef.current.has(prev.id)
                              ? prev.sublabel
                              : autoSub,
                            action: nextAction,
                          }));
                        }}
                        className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[11px] font-semibold text-zinc-900"
                      >
                        {unknownPresetOption && (
                          <option value={unknownPresetOption}>
                            {unknownPresetOption.toUpperCase()}
                          </option>
                        )}
                        {PRESET_OPTIONS.map((p) => (
                          <option key={p.value} value={p.value}>
                            {p.label}
                          </option>
                        ))}
                      </select>
                      <p className="text-[11px] text-zinc-500">
                        Executes natively via Windows SMTC, WASAPI master volume, or Win32 shortcuts.
                      </p>
                    </div>
                  )}

                  {selectedMacro.action.kind === 'nectada_toggle' && (
                    <div className="space-y-1.5">
                      <label
                        htmlFor={toggleSelectId}
                        className="block font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-700"
                      >
                        NECTADA BRIDGE TOGGLE
                      </label>
                      <select
                        id={toggleSelectId}
                        value={selectedMacro.action.target}
                        onChange={(e) => {
                          const nextTarget = e.target.value;
                          const nextAction: CustomMacroAction = {
                            kind: 'nectada_toggle',
                            target: nextTarget,
                          };
                          const autoSub = deriveActionSublabel(nextAction);
                          updateSelected((prev) => ({
                            ...prev,
                            sublabel: customSublabelIdsRef.current.has(prev.id)
                              ? prev.sublabel
                              : autoSub,
                            action: nextAction,
                          }));
                        }}
                        className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[11px] font-semibold text-zinc-900"
                      >
                        {unknownToggleOption && (
                          <option value={unknownToggleOption}>
                            {unknownToggleOption.toUpperCase()}
                          </option>
                        )}
                        {TOGGLE_OPTIONS.map((t) => (
                          <option key={t.value} value={t.value}>
                            {t.label}
                          </option>
                        ))}
                      </select>
                      <p className="text-[11px] text-zinc-500">
                        Toggles NectAda audio or camera controls directly from your phone OLED Deck.
                      </p>
                    </div>
                  )}

                  {selectedMacro.action.kind === 'app_launch' && (
                    <div className="space-y-2.5">
                      <div className="space-y-1">
                        <label
                          htmlFor={appPathInputId}
                          className="block font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-zinc-700"
                        >
                          EXECUTABLE OR SHORTCUT PATH
                        </label>
                        <div className="flex items-center gap-1.5">
                          <input
                            id={appPathInputId}
                            type="text"
                            value={selectedMacro.action.path}
                            onChange={(e) => {
                              const nextPath = e.target.value;
                              const nextAction: CustomMacroAction = {
                                kind: 'app_launch',
                                path: nextPath,
                              };
                              const autoSub = deriveActionSublabel(nextAction);
                              updateSelected((prev) => ({
                                ...prev,
                                sublabel: customSublabelIdsRef.current.has(prev.id)
                                  ? prev.sublabel
                                  : autoSub,
                                action: nextAction,
                              }));
                            }}
                            placeholder="C:\Windows\System32\notepad.exe"
                            className="h-9 flex-1 min-w-0 rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[11px] text-zinc-900 placeholder:text-zinc-400"
                          />
                          <button
                            type="button"
                            disabled={browsing}
                            onClick={() => void handleBrowseApp()}
                            className="shrink-0 inline-flex items-center gap-1.5 h-9 px-3 border border-zinc-300 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer disabled:opacity-50"
                          >
                            <FolderOpen size={12} aria-hidden="true" />
                            {browsing ? '...' : 'BROWSE...'}
                          </button>
                        </div>
                      </div>

                      <div className="space-y-1">
                        <span className="block font-mono text-[9px] font-semibold uppercase tracking-[0.14em] text-zinc-500">
                          QUICK APPS
                        </span>
                        <div className="flex flex-wrap gap-1.5">
                          {QUICK_APP_CHIPS.map((chip) => {
                            const isCurrent =
                              selectedMacro.action.kind === 'app_launch' &&
                              selectedMacro.action.path.trim().toLowerCase() === chip.path;
                            return (
                              <button
                                key={chip.path}
                                type="button"
                                onClick={() => {
                                  const nextAction: CustomMacroAction = {
                                    kind: 'app_launch',
                                    path: chip.path,
                                  };
                                  updateSelected((prev) => ({
                                    ...prev,
                                    label:
                                      prev.label.startsWith('MACRO ') || prev.label.trim() === ''
                                        ? chip.macroLabel
                                        : prev.label,
                                    sublabel: customSublabelIdsRef.current.has(prev.id)
                                      ? prev.sublabel
                                      : chip.sublabel,
                                    action: nextAction,
                                  }));
                                }}
                                className={`h-7 px-2.5 border font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                                  isCurrent
                                    ? 'border-zinc-900 bg-zinc-900 text-white'
                                    : 'border-zinc-300 bg-white text-zinc-700 hover:border-zinc-900 hover:text-zinc-900'
                                }`}
                              >
                                {chip.label}
                              </button>
                            );
                          })}
                        </div>
                      </div>

                      <p className="text-[11px] text-zinc-500">
                        Path stays PC-local; the phone only receives the button label &amp; ID.
                      </p>
                    </div>
                  )}
                </div>

                {/* Live OLED Deck Button Preview */}
                <div className="border border-zinc-200 bg-zinc-950 p-3 flex items-center justify-between gap-3">
                  <span className="font-mono text-[9px] font-semibold uppercase tracking-[0.16em] text-zinc-400">
                    PHONE OLED PREVIEW
                  </span>
                  <div
                    className={`min-w-[140px] max-w-[200px] border px-3 py-2 text-center ${
                      selectedMacro.accent === 'live'
                        ? 'border-[#2eb846] bg-[#2eb846]/10'
                        : selectedMacro.accent === 'amber'
                        ? 'border-amber-500 bg-amber-500/10'
                        : selectedMacro.accent === 'gold'
                        ? 'border-yellow-500 bg-yellow-500/10'
                        : 'border-zinc-700 bg-zinc-900'
                    }`}
                  >
                    <p
                      className={`font-mono text-[11px] font-bold uppercase tracking-wider truncate ${
                        selectedMacro.accent === 'live'
                          ? 'text-[#4ade80]'
                          : selectedMacro.accent === 'amber'
                          ? 'text-amber-400'
                          : selectedMacro.accent === 'gold'
                          ? 'text-yellow-300'
                          : 'text-white'
                      }`}
                    >
                      {selectedMacro.label || 'MACRO'}
                    </p>
                    <p className="font-mono text-[9px] text-zinc-400 truncate mt-0.5">
                      {selectedMacro.sublabel || '—'}
                    </p>
                  </div>
                </div>
              </>
            ) : (
              <div className="border border-dashed border-zinc-300 bg-zinc-50 p-8 text-center font-mono text-[10px] uppercase tracking-wider text-zinc-500">
                Select or add a macro button on the left.
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="border-t border-zinc-200 bg-zinc-50 px-5 py-3 flex flex-wrap items-center justify-between gap-3 shrink-0">
          <div className="min-w-0 flex-1">
            {errorMsg ? (
              <p role="alert" className="font-mono text-[10px] font-semibold text-red-600 truncate">
                ERR // {errorMsg}
              </p>
            ) : statusBanner ? (
              <p
                role="status"
                className="inline-flex items-center gap-1.5 font-mono text-[10px] font-bold uppercase tracking-wider text-[#1d7a2e]"
              >
                <Check size={12} aria-hidden="true" />
                {statusBanner}
              </p>
            ) : (
              <p className="font-mono text-[10px] text-zinc-500">
                Press <kbd className="border border-zinc-300 bg-white px-1 py-0.5 text-[9px]">ESC</kbd> or click outside to close.
              </p>
            )}
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => dialogRef.current?.close()}
              className="h-9 px-3.5 border border-zinc-300 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-700 hover:bg-zinc-100 hover:text-zinc-900 transition-colors cursor-pointer"
            >
              CLOSE
            </button>
            <button
              type="button"
              disabled={saving || loading || macros.length === 0}
              onClick={() => void handleSave()}
              className="inline-flex items-center gap-1.5 h-9 px-4 border border-zinc-900 bg-zinc-900 font-mono text-[10px] font-bold uppercase tracking-[0.12em] text-white hover:bg-zinc-800 transition-colors cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed"
            >
              <Save size={12} aria-hidden="true" />
              {saving ? 'SAVING...' : 'SAVE & SYNC TO PHONE'}
            </button>
          </div>
        </div>
      </div>
    </dialog>
  );
});
