import { memo, useEffect, useId, useState } from 'react';
import { AlertTriangle, Headphones, Info, Mic, Play } from 'lucide-react';
import { subscribeAudioLevels } from '../lib/tauriApi';
import type {
  AudioDeviceInfo,
  AudioLevelSnapshot,
  LatencyMode,
  MicConfigState,
  SpeakerConfigState,
  TelemetrySnapshot,
} from '../types/nectada';
import { DraftingFrame } from './ui/DraftingFrame';
import { HydeSlider } from './ui/HydeSlider';
import { HydeSwitch } from './ui/HydeSwitch';
import { VuMeter } from './ui/VuMeter';

interface AudioPanelProps {
  telemetry: TelemetrySnapshot;
  playbackDevices: AudioDeviceInfo[];
  vbcableSinks: AudioDeviceInfo[];
  speaker: SpeakerConfigState;
  mic: MicConfigState;
  onSpeakerChange: (next: SpeakerConfigState) => void;
  onMicChange: (next: MicConfigState) => void;
  onRunMicTest: () => Promise<void>;
}

const LATENCY_MODES: { value: LatencyMode; label: string; hint: string }[] = [
  { value: 'ultra_game', label: 'ULTRA GAME', hint: '12 ms USB · 18 ms Wi-Fi' },
  { value: 'balanced', label: 'BALANCED', hint: '18 ms USB · 26 ms Wi-Fi' },
  { value: 'stable', label: 'STABLE', hint: '28 ms USB · 40 ms Wi-Fi' },
];

function useAudioLevels(): AudioLevelSnapshot | null {
  const [levels, setLevels] = useState<AudioLevelSnapshot | null>(null);

  useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;

    subscribeAudioLevels((snap) => {
      if (mounted) setLevels(snap);
    }).then((fn) => {
      if (mounted) unlisten = fn;
      else fn();
    });

    return () => {
      mounted = false;
      unlisten?.();
    };
  }, []);

  return levels;
}

export const AudioPanel = memo(function AudioPanel({
  telemetry,
  playbackDevices,
  vbcableSinks,
  speaker,
  mic,
  onSpeakerChange,
  onMicChange,
  onRunMicTest,
}: AudioPanelProps) {
  const audioLevels = useAudioLevels();
  const spkDeviceSelectId = useId();
  const micSinkSelectId = useId();
  const hasVbCable = vbcableSinks.length > 0;
  const bothActiveNoGuard = speaker.enabled && mic.enabled && !mic.echoGuard;

  const speakerActive = telemetry.connected && telemetry.speaker_active;
  const speakerPeakL = speakerActive
    ? audioLevels && audioLevels.connected && audioLevels.speaker_active
      ? audioLevels.speaker_peak_l
      : telemetry.speaker_peak_l
    : 0;
  const speakerPeakR = speakerActive
    ? audioLevels && audioLevels.connected && audioLevels.speaker_active
      ? audioLevels.speaker_peak_r
      : telemetry.speaker_peak_r
    : 0;

  const micActive =
    telemetry.connected && (telemetry.mic_active || telemetry.mic_test_state === 'recording');
  const micPeak = micActive
    ? audioLevels && audioLevels.connected && audioLevels.mic_active
      ? audioLevels.mic_peak
      : telemetry.mic_peak
    : 0;

  return (
    <div className="space-y-4">
      {/* Priority #1 — Gaming Speaker Card */}
      <DraftingFrame>
        <section
          aria-labelledby="speaker-card-heading"
          className="relative overflow-hidden border border-zinc-200 bg-white p-4 space-y-3.5"
        >
          <div className="flex items-start justify-between gap-3 pb-3 border-b border-zinc-100">
            <div className="flex items-start gap-2.5">
              <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center border border-zinc-200 bg-zinc-50 text-zinc-900">
                <Headphones size={14} aria-hidden="true" />
              </div>
              <div>
                <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-[#2eb846]">
                  // PRIORITY_01 · GAMING_SPEAKER
                </p>
                <h2
                  id="speaker-card-heading"
                  className="text-sm font-bold tracking-tight text-zinc-900"
                >
                  PC → Phone Lossless Audio
                </h2>
              </div>
            </div>
            <HydeSwitch
              label="Enable gaming speaker audio stream"
              checked={speaker.enabled}
              onChange={(enabled) => onSpeakerChange({ ...speaker, enabled })}
            />
          </div>

          {/* Windows Output Endpoint Selector */}
          <div className="space-y-1.5">
            <label
              htmlFor={spkDeviceSelectId}
              className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500"
            >
              WASAPI Loopback Source
            </label>
            <select
              id={spkDeviceSelectId}
              value={speaker.deviceId ?? ''}
              onChange={(e) =>
                onSpeakerChange({
                  ...speaker,
                  deviceId: e.target.value || null,
                })
              }
              className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[11px] text-zinc-900"
            >
              <option value="">System Default Playback (WASAPI Loopback)</option>
              {playbackDevices.map((dev) => (
                <option key={dev.id} value={dev.id}>
                  {dev.name}
                  {dev.is_default ? ' [DEFAULT]' : ''}
                </option>
              ))}
            </select>
            <p className="flex items-start gap-1.5 text-[11px] text-zinc-500 leading-snug">
              <Info size={12} className="mt-0.5 shrink-0 text-zinc-400" aria-hidden="true" />
              <span>
                Silent monitor tip: mute Windows physical speakers or pick an unused virtual/HDMI
                monitor endpoint so audio routes exclusively to your phone.
              </span>
            </p>
          </div>

          {/* Latency Mode Segmented Control */}
          <div className="space-y-1.5">
            <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500">
              Jitter Buffer Profile
            </span>
            <div className="grid grid-cols-3 border border-zinc-300 bg-zinc-50">
              {LATENCY_MODES.map((m, idx) => {
                const selected = speaker.latencyMode === m.value;
                return (
                  <button
                    key={m.value}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => onSpeakerChange({ ...speaker, latencyMode: m.value })}
                    className={`py-2 px-2 text-center transition-colors cursor-pointer ${
                      idx > 0 ? 'border-l border-zinc-300' : ''
                    } ${
                      selected
                        ? 'bg-zinc-900 text-white'
                        : 'text-zinc-700 hover:bg-white hover:text-zinc-900'
                    }`}
                  >
                    <span className="block font-mono text-[10px] font-bold tracking-wider">
                      {m.label}
                    </span>
                    <span
                      className={`block font-mono text-[9px] mt-0.5 ${
                        selected ? 'text-zinc-300' : 'text-zinc-400'
                      }`}
                    >
                      {m.hint}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          {/* PCM Bit Depth Toggle + Gain Slider */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 items-center pt-1">
            <div>
              <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
                PCM Bit Depth
              </span>
              <div className="grid grid-cols-2 border border-zinc-300 bg-zinc-50">
                <button
                  type="button"
                  aria-pressed={!speaker.pcm24bit}
                  onClick={() => onSpeakerChange({ ...speaker, pcm24bit: false })}
                  className={`h-8 font-mono text-[10px] font-bold uppercase tracking-wider cursor-pointer ${
                    !speaker.pcm24bit ? 'bg-zinc-900 text-white' : 'text-zinc-600 hover:bg-white'
                  }`}
                >
                  16-BIT
                </button>
                <button
                  type="button"
                  aria-pressed={speaker.pcm24bit}
                  onClick={() => onSpeakerChange({ ...speaker, pcm24bit: true })}
                  className={`h-8 border-l border-zinc-300 font-mono text-[10px] font-bold uppercase tracking-wider cursor-pointer ${
                    speaker.pcm24bit ? 'bg-zinc-900 text-white' : 'text-zinc-600 hover:bg-white'
                  }`}
                >
                  24-BIT
                </button>
              </div>
            </div>

            <HydeSlider
              label="Speaker Gain"
              labelAction={
                <button
                  type="button"
                  role="switch"
                  aria-checked={speaker.syncWindowsVolume}
                  onClick={() =>
                    onSpeakerChange({
                      ...speaker,
                      syncWindowsVolume: !speaker.syncWindowsVolume,
                    })
                  }
                  title="Follow Windows taskbar volume slider and mute state"
                  className={`inline-flex items-center gap-1.5 border px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider transition-colors cursor-pointer ${
                    speaker.syncWindowsVolume
                      ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#0a4a1c] hover:bg-[#2eb846]/20'
                      : 'border-zinc-300 bg-zinc-50 text-zinc-500 hover:border-zinc-500 hover:bg-white hover:text-zinc-800'
                  }`}
                >
                  <span
                    aria-hidden="true"
                    className={`relative inline-flex h-2.5 w-4 items-center border transition-colors ${
                      speaker.syncWindowsVolume
                        ? 'border-[#2eb846] bg-[#2eb846]'
                        : 'border-zinc-400 bg-zinc-200'
                    }`}
                  >
                    <span
                      className={`inline-block h-1.5 w-1.5 bg-white transition-transform ${
                        speaker.syncWindowsVolume ? 'translate-x-2' : 'translate-x-0.5'
                      }`}
                    />
                  </span>
                  SYNC PC VOL
                </button>
              }
              value={Math.round(speaker.gain * 100)}
              min={0}
              max={200}
              step={1}
              unit="%"
              disabled={!speaker.enabled}
              onChange={(pct) => onSpeakerChange({ ...speaker, gain: pct / 100 })}
            />
          </div>

          {/* Stereo L/R VU Meters */}
          <div className="space-y-1.5 pt-1 border-t border-zinc-100">
            <VuMeter label="L" level={speakerPeakL} active={speakerActive} />
            <VuMeter label="R" level={speakerPeakR} active={speakerActive} />
          </div>
        </section>
      </DraftingFrame>

      {/* Phase 2 — Microphone Card */}
      <DraftingFrame>
        <section
          aria-labelledby="mic-card-heading"
          className="relative overflow-hidden border border-zinc-200 bg-white p-4 space-y-3.5"
        >
          <div className="flex items-start justify-between gap-3 pb-3 border-b border-zinc-100">
            <div className="flex items-start gap-2.5">
              <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center border border-zinc-200 bg-zinc-50 text-zinc-900">
                <Mic size={14} aria-hidden="true" />
              </div>
              <div>
                <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-zinc-400">
                  // PHASE_02 · UNPROCESSED_MIC
                </p>
                <h2
                  id="mic-card-heading"
                  className="text-sm font-bold tracking-tight text-zinc-900"
                >
                  Phone → PC Microphone (VB-Cable)
                </h2>
              </div>
            </div>
            <HydeSwitch
              label="Enable phone microphone upstream"
              checked={mic.enabled}
              onChange={(enabled) => onMicChange({ ...mic, enabled })}
            />
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor={micSinkSelectId}
              className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500"
            >
              Windows Virtual Mic Sink
            </label>
            <select
              id={micSinkSelectId}
              value={mic.sinkDeviceId ?? ''}
              onChange={(e) =>
                onMicChange({
                  ...mic,
                  sinkDeviceId: e.target.value || null,
                })
              }
              className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-[11px] text-zinc-900"
            >
              {!hasVbCable && <option value="">No VB-Cable sink detected</option>}
              {vbcableSinks.map((sink) => (
                <option key={sink.id} value={sink.id}>
                  {sink.name}
                </option>
              ))}
            </select>

            {!hasVbCable && (
              <div className="border border-amber-300 bg-amber-50 px-2.5 py-2 text-[11px] text-amber-900 flex items-start gap-2">
                <AlertTriangle size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
                <span>
                  Install <strong>VB-Audio Virtual Cable</strong> so NectAda renders phone mic PCM
                  to <code className="font-mono">CABLE Input</code> (apps read from{' '}
                  <code className="font-mono">CABLE Output</code>).
                </span>
              </div>
            )}
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 items-center">
            <HydeSlider
              label="Mic Preamp Gain"
              value={Math.round(mic.gain * 100)}
              min={0}
              max={1600}
              step={10}
              unit="%"
              onChange={(pct) => onMicChange({ ...mic, gain: pct / 100 })}
            />

            <div className="flex items-center justify-between gap-2 border border-zinc-200 bg-zinc-50 px-3 py-2">
              <div>
                <p className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-900">
                  ECHO GUARD
                </p>
                <p className="font-mono text-[9px] text-zinc-500">Attenuate speaker bleed</p>
              </div>
              <HydeSwitch
                label="Toggle acoustic echo guard"
                checked={mic.echoGuard}
                accent="dark"
                onChange={(echoGuard) => onMicChange({ ...mic, echoGuard })}
              />
            </div>
          </div>

          {bothActiveNoGuard && (
            <div
              role="status"
              className="border border-amber-300 bg-amber-50 px-2.5 py-2 text-[11px] text-amber-900 flex items-start gap-2"
            >
              <AlertTriangle size={13} className="mt-0.5 shrink-0" aria-hidden="true" />
              <span>
                Speaker and Microphone are both active with Echo Guard disabled. Enable Echo Guard
                or use headphones on the phone to prevent feedback loops.
              </span>
            </div>
          )}

          <div className="pt-2 border-t border-zinc-100 flex items-center gap-3">
            <div className="flex-1 min-w-0">
              <VuMeter label="MIC" level={micPeak} active={micActive} />
            </div>
            <button
              type="button"
              disabled={!telemetry.connected || telemetry.mic_test_state !== 'idle'}
              onClick={() => void onRunMicTest()}
              title="Record 3s from phone mic (speaker muted) then play it back cleanly"
              className={`shrink-0 inline-flex items-center gap-1.5 border px-2.5 py-1.5 font-mono text-[10px] font-bold uppercase tracking-wider transition-colors cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed ${
                telemetry.mic_test_state === 'recording'
                  ? 'border-red-500 bg-red-50 text-red-700'
                  : telemetry.mic_test_state === 'playing'
                    ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#0a4a1c]'
                    : 'border-zinc-900 bg-zinc-900 text-white hover:bg-zinc-800'
              }`}
            >
              {telemetry.mic_test_state === 'recording' ? (
                <>
                  <span className="h-2 w-2 bg-red-600 animate-terminal-blink" />
                  REC 3S…
                </>
              ) : telemetry.mic_test_state === 'playing' ? (
                <>
                  <Play size={11} aria-hidden="true" />
                  PLAYING…
                </>
              ) : (
                <>
                  <Play size={11} aria-hidden="true" />
                  TEST MIC (3S)
                </>
              )}
            </button>
          </div>
        </section>
      </DraftingFrame>
    </div>
  );
});
