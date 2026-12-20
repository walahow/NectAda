import { memo, useEffect, useRef } from 'react';
import { Camera, Flashlight, Lock, Unlock, Video } from 'lucide-react';
import type {
  CameraConfigState,
  CameraLens,
  RawPreviewFrame,
  TelemetrySnapshot,
  VideoCodec,
  VideoPreset,
} from '../types/nectada';
import { DraftingFrame } from './ui/DraftingFrame';
import { HydeSwitch } from './ui/HydeSwitch';

interface CameraPanelProps {
  telemetry: TelemetrySnapshot;
  camera: CameraConfigState;
  onCameraChange: (next: CameraConfigState) => void;
  fetchPreviewFrame: () => Promise<RawPreviewFrame | null>;
}

const PRESETS: { value: VideoPreset; label: string; sub: string }[] = [
  { value: 'high', label: 'HIGH 22M', sub: 'Near-lossless' },
  { value: 'balanced', label: 'BALANCED 12M', sub: 'Wi-Fi default' },
  { value: 'lite', label: 'LITE 6M', sub: 'Low bandwidth' },
];

const CODECS: { value: VideoCodec; label: string }[] = [
  { value: 'h264', label: 'H.264' },
  { value: 'hevc', label: 'HEVC' },
];

const LENSES: { value: CameraLens; label: string }[] = [
  { value: 'back_main', label: 'MAIN' },
  { value: 'back_ultrawide', label: 'WIDE' },
  { value: 'front', label: 'FRONT' },
];

export const CameraPanel = memo(function CameraPanel({
  telemetry,
  camera,
  onCameraChange,
  fetchPreviewFrame,
}: CameraPanelProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const lastFrameIdRef = useRef<number>(-1);

  useEffect(() => {
    if (!telemetry.camera_active) {
      lastFrameIdRef.current = -1;
      const canvas = canvasRef.current;
      const ctx = canvas?.getContext('2d');
      if (canvas && ctx) {
        ctx.clearRect(0, 0, canvas.width, canvas.height);
      }
      return;
    }

    let cancelled = false;
    let timerId = 0;
    let rafId = 0;
    let running = false;

    const clearScheduled = () => {
      if (timerId) {
        window.clearTimeout(timerId);
        timerId = 0;
      }
      if (rafId) {
        window.cancelAnimationFrame(rafId);
        rafId = 0;
      }
    };

    const scheduleNext = () => {
      if (cancelled || document.hidden) return;
      timerId = window.setTimeout(() => {
        timerId = 0;
        if (cancelled || document.hidden) return;
        rafId = window.requestAnimationFrame(() => {
          rafId = 0;
          void pump();
        });
      }, 66);
    };

    const pump = async () => {
      if (cancelled || document.hidden || running) return;
      running = true;
      try {
        const frame = await fetchPreviewFrame();
        if (
          !cancelled &&
          !document.hidden &&
          frame &&
          frame.frame_id !== lastFrameIdRef.current &&
          canvasRef.current
        ) {
          lastFrameIdRef.current = frame.frame_id;
          const canvas = canvasRef.current;
          if (canvas.width !== frame.width || canvas.height !== frame.height) {
            canvas.width = frame.width;
            canvas.height = frame.height;
          }
          const ctx = canvas.getContext('2d');
          if (ctx && frame.rgba.length === frame.width * frame.height * 4) {
            const img = new ImageData(frame.rgba, frame.width, frame.height);
            ctx.putImageData(img, 0, 0);
          }
        }
      } catch {
        // Ignore transient preview polling errors while stream restarts
      } finally {
        running = false;
      }
      scheduleNext();
    };

    const onVisibilityChange = () => {
      if (document.hidden) {
        clearScheduled();
      } else if (!cancelled && !running && !timerId && !rafId) {
        void pump();
      }
    };

    document.addEventListener('visibilitychange', onVisibilityChange);
    if (!document.hidden) {
      void pump();
    }

    return () => {
      cancelled = true;
      document.removeEventListener('visibilitychange', onVisibilityChange);
      clearScheduled();
    };
  }, [telemetry.camera_active, fetchPreviewFrame]);

  return (
    <DraftingFrame className="h-full">
      <section
        aria-labelledby="camera-panel-heading"
        className="relative flex h-full flex-col justify-between overflow-hidden border border-zinc-200 bg-white p-4 space-y-4"
      >
        <div className="pointer-events-none absolute right-0 bottom-0 h-24 w-28 bayer-dither-fade" />

        {/* Header */}
        <div className="relative z-10 flex items-start justify-between gap-3 pb-3 border-b border-zinc-100">
          <div className="flex items-start gap-2.5">
            <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center border border-zinc-200 bg-zinc-50 text-zinc-900">
              <Video size={14} aria-hidden="true" />
            </div>
            <div>
              <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-zinc-400">
                // PHASE_03 · DXVA_VCAM
              </p>
              <h2
                id="camera-panel-heading"
                className="text-sm font-bold tracking-tight text-zinc-900"
              >
                1080p 30fps Camera Bridge
              </h2>
            </div>
          </div>

          <div className="flex items-center gap-2.5">
            <span
              className={`hidden sm:inline-flex items-center gap-1.5 border px-2 py-1 font-mono text-[9px] font-bold uppercase tracking-wider ${
                telemetry.vcam_registered
                  ? 'border-[#2eb846]/50 bg-[#2eb846]/10 text-[#1d7a2e]'
                  : 'border-amber-300 bg-amber-50 text-amber-800'
              }`}
            >
              <span
                aria-hidden="true"
                className={`h-1.5 w-1.5 ${
                  telemetry.vcam_registered ? 'bg-[#2eb846]' : 'bg-amber-500'
                }`}
              />
              NECTADA CAMERA {telemetry.vcam_registered ? 'READY' : 'UNREG'}
            </span>
            <HydeSwitch
              label="Enable 1080p camera stream"
              checked={camera.enabled}
              onChange={(enabled) => onCameraChange({ ...camera, enabled })}
            />
          </div>
        </div>

        {/* 16:9 Viewfinder */}
        <div className="relative z-10">
          <div className="relative aspect-video w-full overflow-hidden border border-zinc-300 bg-zinc-950">
            {/* Corner Viewfinder Crop Reticles */}
            <div className="pointer-events-none absolute top-2 left-2 z-20 h-3 w-3 border-t border-l border-white/60" />
            <div className="pointer-events-none absolute top-2 right-2 z-20 h-3 w-3 border-t border-r border-white/60" />
            <div className="pointer-events-none absolute bottom-2 left-2 z-20 h-3 w-3 border-b border-l border-white/60" />
            <div className="pointer-events-none absolute bottom-2 right-2 z-20 h-3 w-3 border-b border-r border-white/60" />

            {/* Top HUD Overlay */}
            <div className="pointer-events-none absolute top-2.5 left-4 right-4 z-20 flex items-center justify-between font-mono text-[10px] uppercase tracking-[0.14em] text-white/85">
              <span className="flex items-center gap-1.5 bg-zinc-950/70 px-2 py-0.5 border border-white/15">
                <span
                  aria-hidden="true"
                  className={`h-1.5 w-1.5 ${
                    telemetry.camera_active ? 'bg-[#2eb846]' : 'bg-zinc-500'
                  }`}
                />
                {telemetry.camera_active ? 'LIVE · 1080P · 30FPS' : '1080P · 30FPS · STANDBY'}
              </span>
              <span className="bg-zinc-950/70 px-2 py-0.5 border border-white/15 tabular-nums">
                {telemetry.camera_active
                  ? `${Math.round(telemetry.video_fps)} FPS · ${(telemetry.rx_kbps / 1000).toFixed(1)} MBPS`
                  : '0 B-FRAMES'}
              </span>
            </div>

            <canvas
              ref={canvasRef}
              aria-label="Live camera preview canvas"
              className={`h-full w-full object-cover ${
                telemetry.camera_active ? 'block' : 'hidden'
              }`}
            />

            {!telemetry.camera_active && (
              <div className="relative flex h-full w-full flex-col items-center justify-center p-6 text-center text-zinc-400">
                <div className="pointer-events-none absolute inset-0 bayer-dither-light opacity-50" />
                <div className="pointer-events-none absolute top-0 left-0 right-0 h-0.5 bg-[#2eb846]/70 animate-scan-line" />
                <Camera size={28} className="mb-2.5 text-zinc-500" aria-hidden="true" />
                <p className="font-mono text-[11px] font-bold uppercase tracking-[0.18em] text-zinc-200">
                  VIEWFINDER STANDBY
                </p>
                <p className="mt-1 max-w-xs font-mono text-[10px] text-zinc-400">
                  {telemetry.connected
                    ? 'Toggle Camera above to start MediaCodec low-latency Annex-B streaming.'
                    : 'Pair an Android phone via USB or 5 GHz Wi-Fi to activate the camera feed.'}
                </p>
              </div>
            )}
          </div>
        </div>

        {/* Camera Controls */}
        <div className="relative z-10 space-y-3">
          {/* Compression Preset */}
          <div>
            <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
              Bitrate Preset (Zero B-Frames)
            </span>
            <div className="grid grid-cols-3 border border-zinc-300 bg-zinc-50">
              {PRESETS.map((p, idx) => {
                const selected = camera.preset === p.value;
                return (
                  <button
                    key={p.value}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => onCameraChange({ ...camera, preset: p.value })}
                    className={`py-2 px-2 text-center transition-colors cursor-pointer ${
                      idx > 0 ? 'border-l border-zinc-300' : ''
                    } ${
                      selected
                        ? 'bg-zinc-900 text-white'
                        : 'text-zinc-700 hover:bg-white hover:text-zinc-900'
                    }`}
                  >
                    <span className="block font-mono text-[10px] font-bold tracking-wider">
                      {p.label}
                    </span>
                    <span
                      className={`block font-mono text-[9px] mt-0.5 ${
                        selected ? 'text-zinc-300' : 'text-zinc-400'
                      }`}
                    >
                      {p.sub}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          {/* Codec + Lens Row */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div>
              <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
                Codec
              </span>
              <div className="grid grid-cols-2 border border-zinc-300 bg-zinc-50">
                {CODECS.map((c, idx) => {
                  const selected = camera.codec === c.value;
                  return (
                    <button
                      key={c.value}
                      type="button"
                      aria-pressed={selected}
                      onClick={() => onCameraChange({ ...camera, codec: c.value })}
                      className={`h-8 font-mono text-[10px] font-bold uppercase tracking-wider cursor-pointer ${
                        idx > 0 ? 'border-l border-zinc-300' : ''
                      } ${
                        selected
                          ? 'bg-zinc-900 text-white'
                          : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
                      }`}
                    >
                      {c.label}
                    </button>
                  );
                })}
              </div>
            </div>

            <div>
              <span className="block font-mono text-[10px] font-semibold uppercase tracking-[0.14em] text-zinc-500 mb-1.5">
                Camera Lens
              </span>
              <div className="grid grid-cols-3 border border-zinc-300 bg-zinc-50">
                {LENSES.map((l, idx) => {
                  const selected = camera.lens === l.value;
                  return (
                    <button
                      key={l.value}
                      type="button"
                      aria-pressed={selected}
                      onClick={() => onCameraChange({ ...camera, lens: l.value })}
                      className={`h-8 font-mono text-[10px] font-bold uppercase tracking-wider cursor-pointer ${
                        idx > 0 ? 'border-l border-zinc-300' : ''
                      } ${
                        selected
                          ? 'bg-zinc-900 text-white'
                          : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
                      }`}
                    >
                      {l.label}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>

          {/* Hardware Toggles: AE/AF Lock + Torch */}
          <div className="grid grid-cols-2 gap-2 pt-1">
            <button
              type="button"
              aria-pressed={camera.lockAeAf}
              onClick={() => onCameraChange({ ...camera, lockAeAf: !camera.lockAeAf })}
              className={`h-9 px-3 rounded-none border font-mono text-[10px] font-bold uppercase tracking-[0.14em] flex items-center justify-center gap-2 transition-colors cursor-pointer ${
                camera.lockAeAf
                  ? 'border-zinc-900 bg-zinc-900 text-white'
                  : 'border-zinc-300 bg-white text-zinc-800 hover:bg-zinc-50'
              }`}
            >
              {camera.lockAeAf ? (
                <Lock size={12} aria-hidden="true" />
              ) : (
                <Unlock size={12} aria-hidden="true" />
              )}
              AE/AF LOCK
            </button>

            <button
              type="button"
              aria-pressed={camera.torch}
              onClick={() => onCameraChange({ ...camera, torch: !camera.torch })}
              className={`h-9 px-3 rounded-none border font-mono text-[10px] font-bold uppercase tracking-[0.14em] flex items-center justify-center gap-2 transition-colors cursor-pointer ${
                camera.torch
                  ? 'border-amber-500 bg-amber-500 text-zinc-950'
                  : 'border-zinc-300 bg-white text-zinc-800 hover:bg-zinc-50'
              }`}
            >
              <Flashlight size={12} aria-hidden="true" />
              TORCH {camera.torch ? 'ON' : 'OFF'}
            </button>
          </div>
        </div>
      </section>
    </DraftingFrame>
  );
});
