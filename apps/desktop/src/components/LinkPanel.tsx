import { memo, useEffect, useId, useMemo, useRef, useState, type FormEvent } from 'react';
import QRCode from 'qrcode';
import { Lock, QrCode, RefreshCw, ShieldCheck, Smartphone, Usb, Wifi, X } from 'lucide-react';
import type { DiscoveredDevice, TelemetrySnapshot, TrustedDeviceInfo } from '../types/nectada';
import { DraftingFrame } from './ui/DraftingFrame';

interface LinkPanelProps {
  telemetry: TelemetrySnapshot;
  devices: DiscoveredDevice[];
  trustedDevices: TrustedDeviceInfo[];
  scanning: boolean;
  pairingUri: string;
  onScan: () => void;
  onConnectUsb: (serial: string | null, pairingPin: string | null) => Promise<void>;
  onConnectWifi: (host: string, port: number, pairingPin: string | null) => Promise<void>;
  onClearTrusted: () => Promise<void>;
  onOpenQrRequest: () => Promise<void>;
}

function QrMatrixSvg({ value }: { value: string }) {
  const { size, pathData } = useMemo(() => {
    const qr = QRCode.create(value || 'nectada://127.0.0.1:49200', {
      errorCorrectionLevel: 'M',
    });
    const matrix = qr.modules;
    const n = matrix.size;
    const cells: string[] = [];
    for (let r = 0; r < n; r++) {
      for (let c = 0; c < n; c++) {
        if (matrix.get(r, c)) {
          cells.push(`M${c},${r}h1v1h-1z`);
        }
      }
    }
    return { size: n, pathData: cells.join('') };
  }, [value]);

  return (
    <svg
      role="img"
      aria-label={`QR pairing code for ${value}`}
      viewBox={`-2 -2 ${size + 4} ${size + 4}`}
      className="w-48 h-48 border border-zinc-200 bg-white p-2"
      shapeRendering="crispEdges"
    >
      <path d={pathData} fill="#18181b" />
    </svg>
  );
}

export const LinkPanel = memo(function LinkPanel({
  telemetry,
  devices,
  trustedDevices,
  scanning,
  pairingUri,
  onScan,
  onConnectUsb,
  onConnectWifi,
  onClearTrusted,
  onOpenQrRequest,
}: LinkPanelProps) {
  const [tab, setTab] = useState<'usb' | 'wifi'>('usb');
  const [manualEndpoint, setManualEndpoint] = useState('192.168.1.48:49200');
  const [pairingPin, setPairingPin] = useState('');
  const [pinHighlighted, setPinHighlighted] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [qrOpen, setQrOpen] = useState(false);

  const qrDialogRef = useRef<HTMLDialogElement>(null);
  const pinInputRef = useRef<HTMLInputElement>(null);
  const endpointId = useId();
  const pinInputId = useId();
  const qrTitleId = useId();

  useEffect(() => {
    const dialog = qrDialogRef.current;
    if (!dialog) return;
    // Fallback for engines without declarative <dialog closedby="any">
    if ('closedBy' in HTMLDialogElement.prototype) return;

    const isOutside = (e: PointerEvent) => {
      const r = dialog.getBoundingClientRect();
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    };

    let pressedOutside = false;
    const onDown = (e: PointerEvent) => {
      pressedOutside = isOutside(e);
    };
    const onUp = (e: PointerEvent) => {
      if (pressedOutside && isOutside(e)) {
        dialog.close();
      }
      pressedOutside = false;
    };

    dialog.addEventListener('pointerdown', onDown);
    dialog.addEventListener('pointerup', onUp);
    return () => {
      dialog.removeEventListener('pointerdown', onDown);
      dialog.removeEventListener('pointerup', onUp);
    };
  }, []);

  const filteredDevices = devices.filter((d) =>
    tab === 'usb' ? d.link_kind === 'usb' : d.link_kind === 'wifi'
  );

  const handleOpenQr = async () => {
    setErrorMsg(null);
    await onOpenQrRequest();
    setQrOpen(true);
    qrDialogRef.current?.showModal();
  };

  const handleConnectError = (err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    setErrorMsg(msg);
    if (msg.includes('PIN_REQUIRED') || msg.toLowerCase().includes('pairing pin')) {
      setPinHighlighted(true);
      pinInputRef.current?.focus();
    }
  };

  const handleDeviceConnect = async (dev: DiscoveredDevice, key: string) => {
    setErrorMsg(null);
    setPinHighlighted(false);
    setBusyId(key);
    try {
      const cleanPin = pairingPin.replace(/\s+/g, '') || null;
      if (dev.link_kind === 'usb') {
        await onConnectUsb(dev.serial ?? null, cleanPin);
      } else {
        await onConnectWifi(dev.host || '192.168.1.48', dev.port || 49200, cleanPin);
      }
      setPairingPin('');
    } catch (err) {
      handleConnectError(err);
    } finally {
      setBusyId(null);
    }
  };

  const handleManualSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setPinHighlighted(false);
    const trimmed = manualEndpoint.trim();
    if (!trimmed) return;
    const [hostPart, portPart] = trimmed.split(':');
    const port = portPart ? Number(portPart) : 49200;
    if (!hostPart || Number.isNaN(port) || port <= 0 || port > 65535) {
      setErrorMsg('Enter a valid local LAN IPv4 host and port (e.g. 192.168.1.48:49200).');
      return;
    }
    setBusyId('manual-wifi');
    try {
      const cleanPin = pairingPin.replace(/\s+/g, '') || null;
      await onConnectWifi(hostPart, port, cleanPin);
      setPairingPin('');
    } catch (err) {
      handleConnectError(err);
    } finally {
      setBusyId(null);
    }
  };

  return (
    <DraftingFrame>
      <section
        aria-labelledby="link-panel-heading"
        className="relative overflow-hidden border border-zinc-200 bg-white p-4"
      >
        <div className="pointer-events-none absolute right-0 bottom-0 h-20 w-24 bayer-dither-fade" />

        <div className="relative z-10 flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-zinc-100">
          <div>
            <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-zinc-400">
              // 01_TRANSPORT_LINK
            </p>
            <h2
              id="link-panel-heading"
              className="text-sm font-bold tracking-tight text-zinc-900"
            >
              Device Pairing &amp; Transport
            </h2>
          </div>

          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={handleOpenQr}
              className="inline-flex items-center gap-1.5 h-8 px-2.5 rounded-none border border-zinc-300 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer"
            >
              <QrCode size={12} aria-hidden="true" />
              QR PAIR
            </button>
            <button
              type="button"
              onClick={onScan}
              disabled={scanning}
              className="inline-flex items-center gap-1.5 h-8 px-2.5 rounded-none border border-zinc-300 bg-white font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-800 hover:bg-zinc-900 hover:text-white hover:border-zinc-900 transition-colors cursor-pointer disabled:opacity-50"
            >
              <RefreshCw
                size={12}
                aria-hidden="true"
                className={scanning ? 'animate-spin' : ''}
              />
              {scanning ? 'SCANNING' : 'SCAN'}
            </button>
          </div>
        </div>

        {/* Transport Tabs */}
        <div
          role="tablist"
          aria-label="Transport mode"
          className="relative z-10 mt-3 grid grid-cols-2 border border-zinc-300 bg-zinc-50"
        >
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'usb'}
            onClick={() => setTab('usb')}
            className={`h-8 font-mono text-[10px] font-bold uppercase tracking-[0.14em] flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
              tab === 'usb'
                ? 'bg-zinc-900 text-white'
                : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
            }`}
          >
            <Usb size={12} aria-hidden="true" />
            USB (ADB)
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === 'wifi'}
            onClick={() => setTab('wifi')}
            className={`h-8 border-l border-zinc-300 font-mono text-[10px] font-bold uppercase tracking-[0.14em] flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
              tab === 'wifi'
                ? 'bg-zinc-900 text-white'
                : 'text-zinc-600 hover:bg-white hover:text-zinc-900'
            }`}
          >
            <Wifi size={12} aria-hidden="true" />
            WI-FI 5GHZ
          </button>
        </div>

        {/* First-Time 6-Digit Pairing PIN & Trusted Device Strip */}
        <div
          className={`relative z-10 mt-3 flex flex-wrap items-center justify-between gap-2 border px-3 py-2 ${
            pinHighlighted
              ? 'border-amber-500 bg-amber-50'
              : 'border-zinc-200 bg-zinc-50/70'
          }`}
        >
          <div className="flex items-center gap-2 min-w-0">
            <Lock size={12} className="text-zinc-600 shrink-0" aria-hidden="true" />
            <label
              htmlFor={pinInputId}
              className="font-mono text-[10px] font-bold uppercase tracking-wider text-zinc-700 whitespace-nowrap"
            >
              PAIRING PIN
            </label>
            <input
              ref={pinInputRef}
              id={pinInputId}
              type="text"
              inputMode="numeric"
              maxLength={7}
              value={pairingPin}
              onChange={(e) => {
                setPairingPin(e.target.value.replace(/[^0-9 ]/g, '').slice(0, 7));
                setPinHighlighted(false);
              }}
              placeholder={trustedDevices.length > 0 ? 'PAIRED (OPT)' : '6-DIGIT PIN'}
              className="h-7 w-28 rounded-none border border-zinc-300 bg-white px-2 font-mono text-xs font-bold tracking-[0.18em] text-zinc-900 placeholder:font-normal placeholder:tracking-normal placeholder:text-[10px] placeholder:text-zinc-400"
            />
          </div>
          <div className="flex items-center gap-2 font-mono text-[9px] text-zinc-500">
            <span className="inline-flex items-center gap-1 text-zinc-700">
              <ShieldCheck size={11} className="text-[#2eb846]" aria-hidden="true" />
              {trustedDevices.length} PAIRED
            </span>
            {trustedDevices.length > 0 && (
              <button
                type="button"
                onClick={() => void onClearTrusted()}
                className="border border-zinc-300 bg-white px-1.5 py-0.5 font-mono text-[9px] font-bold uppercase tracking-wider text-red-600 hover:border-red-600 hover:bg-red-50 cursor-pointer"
              >
                RESET KEYS
              </button>
            )}
          </div>
        </div>

        {/* Discovered Devices List */}
        <div className="relative z-10 mt-3 space-y-1.5">
          {filteredDevices.length === 0 ? (
            <div className="border border-dashed border-zinc-300 bg-zinc-50/70 px-3 py-3 text-xs text-zinc-500 flex items-center justify-between gap-2">
              <span>
                {tab === 'usb'
                  ? 'No authorized ADB devices found. Enable USB debugging or scan again.'
                  : 'No _nectada._tcp.local. mDNS beacons detected yet.'}
              </span>
              {tab === 'usb' && (
                <button
                  type="button"
                  disabled={busyId !== null}
                  onClick={() => {
                    setErrorMsg(null);
                    setPinHighlighted(false);
                    setBusyId('usb-auto');
                    const cleanPin = pairingPin.replace(/\s+/g, '') || null;
                    onConnectUsb(null, cleanPin)
                      .then(() => setPairingPin(''))
                      .catch(handleConnectError)
                      .finally(() => setBusyId(null));
                  }}
                  className="shrink-0 h-7 px-2.5 border border-zinc-900 bg-zinc-900 text-white font-mono text-[10px] font-bold uppercase tracking-wider hover:bg-zinc-800 cursor-pointer"
                >
                  AUTO ADB
                </button>
              )}
            </div>
          ) : (
            <ul className="space-y-1.5">
              {filteredDevices.map((dev) => {
                const key = `${dev.link_kind}:${dev.serial ?? `${dev.host}:${dev.port}`}`;
                const isConnected =
                  telemetry.connected && telemetry.link_kind === dev.link_kind;
                return (
                  <li
                    key={key}
                    className="flex items-center justify-between gap-2 border border-zinc-200 bg-zinc-50/60 px-3 py-2"
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <Smartphone size={14} className="text-zinc-700 shrink-0" aria-hidden="true" />
                      <div className="min-w-0">
                        <p className="text-xs font-semibold text-zinc-900 truncate">{dev.name}</p>
                        <p className="font-mono text-[10px] text-zinc-500 truncate">
                          {dev.serial
                            ? `ADB:${dev.serial}`
                            : `${dev.host}:${dev.port}`}
                        </p>
                      </div>
                    </div>
                    <button
                      type="button"
                      disabled={busyId !== null || isConnected}
                      onClick={() => handleDeviceConnect(dev, key)}
                      className={`h-7 px-3 rounded-none border font-mono text-[10px] font-bold uppercase tracking-wider transition-colors shrink-0 ${
                        isConnected
                          ? 'border-[#2eb846] bg-[#2eb846]/10 text-[#1d7a2e] cursor-default'
                          : 'border-zinc-900 bg-zinc-900 text-white hover:bg-zinc-800 cursor-pointer disabled:opacity-50'
                      }`}
                    >
                      {busyId === key ? 'LINKING...' : isConnected ? 'CONNECTED' : 'CONNECT'}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {/* Manual IP:Port Form (shown in Wi-Fi tab) */}
        {tab === 'wifi' && (
          <form onSubmit={handleManualSubmit} className="relative z-10 mt-3 flex gap-2">
            <div className="flex-1 min-w-0">
              <label htmlFor={endpointId} className="visually-hidden">
                Phone IP address and control port
              </label>
              <input
                id={endpointId}
                type="text"
                value={manualEndpoint}
                onChange={(e) => setManualEndpoint(e.target.value)}
                placeholder="192.168.1.48:49200"
                className="h-9 w-full rounded-none border border-zinc-300 bg-white px-2.5 font-mono text-xs text-zinc-900 placeholder:text-zinc-400"
              />
            </div>
            <button
              type="submit"
              disabled={busyId !== null}
              className="h-9 px-3.5 rounded-none border border-zinc-900 bg-zinc-900 text-white font-mono text-[10px] font-bold uppercase tracking-[0.14em] hover:bg-zinc-800 transition-colors cursor-pointer shrink-0"
            >
              {busyId === 'manual-wifi' ? 'LINKING...' : 'DIRECT LINK'}
            </button>
          </form>
        )}

        {errorMsg && (
          <p role="alert" className="relative z-10 mt-2 font-mono text-[10px] text-red-600">
            ERR // {errorMsg}
          </p>
        )}
      </section>

      {/* Native <dialog> QR Pairing Modal */}
      <dialog
        ref={qrDialogRef}
        closedby="any"
        onClose={() => setQrOpen(false)}
        aria-labelledby={qrTitleId}
        className="hyde-dialog w-full max-w-sm rounded-none"
      >
        <div className="h-1 w-full bg-zinc-900" />
        <div className="p-5">
          <div className="flex items-start justify-between gap-3 mb-4">
            <div>
              <p className="font-mono text-[9px] font-semibold uppercase tracking-[0.18em] text-zinc-400">
                // HANDSHAKE_QR
              </p>
              <h1
                id={qrTitleId}
                className="font-mono text-xs font-bold uppercase tracking-widest text-zinc-900"
              >
                Scan on Android NectAda
              </h1>
            </div>
            <button
              type="button"
              autoFocus
              aria-label="Close QR pairing dialog"
              onClick={() => qrDialogRef.current?.close()}
              className="p-1.5 text-zinc-500 hover:text-zinc-900 cursor-pointer"
            >
              <X size={16} aria-hidden="true" />
            </button>
          </div>

          <div className="flex flex-col items-center gap-3 py-2">
            {qrOpen && <QrMatrixSvg value={pairingUri} />}
            <code className="w-full break-all border border-zinc-200 bg-zinc-50 px-2.5 py-2 text-center font-mono text-[10px] text-zinc-700">
              {pairingUri}
            </code>
          </div>

          <p className="mt-2 text-xs text-zinc-500 leading-relaxed">
            Ensure PC and Android are on the same 5 GHz Wi-Fi subnet. TCP control opens on{' '}
            <span className="font-mono text-zinc-800">:49200</span> and UDP media on{' '}
            <span className="font-mono text-zinc-800">:49201–49202</span>.
          </p>
        </div>
      </dialog>
    </DraftingFrame>
  );
});
