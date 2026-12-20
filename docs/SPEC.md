# NectAda — Technical Specification

> Ultra-low-latency PC ↔ Android device bridge (Wired USB + Wi-Fi) enabling a Windows 11 PC to use an Android phone's **Speaker**, **Microphone**, and **1080p 30fps Camera** with lossless PCM audio and hardware-accelerated low-latency video.

## 1. Design Goals & Priorities

1. **Priority #1 — Gaming Speaker (PC → Phone):** Lossless 48 kHz 16/24-bit stereo PCM via Windows WASAPI low-latency loopback (2 ms high-resolution `WaitableTimer` + silent render keep-alive + 60 Hz `IAudioEndpointVolume` taskbar volume/mute sync) → Android C++ Oboe (`AAudio`) fast-path playback with EWMA crystal clock-drift micro-resampling.
2. **Priority #2 — Wideband Microphone (Phone → PC):** 48 kHz PCM captured via Android Oboe (`InputPreset::VoiceRecognition` hardware analog preamp → fallback `Camcorder` → `Unprocessed`) routed into Windows **VB-Cable** (`CABLE In 16ch` / `CABLE Input` → `CABLE Output`) via native `GetMixFormat()` multi-channel rendering, with a `-55 dBFS` floor gate, Echo Guard ducking, `0–1600%` soft-limited preamp, VB-Cable cross-bus feedback-loop guard, and 3-second zero-feedback `TEST MIC (3S)`. Abstracted behind `AudioOutputSink` for a future custom signed SysVAD driver.
3. **Priority #3 — 1080p 30fps Low-Latency Camera (Phone → PC):** Zero-copy `Camera2` → hardware `MediaCodec` H.264 (Baseline profile, `KEY_LATENCY=1`, `0 B-frames`, `KEY_LOW_LATENCY=1`) / HEVC (`22 / 12 / 6 Mbps`) → Windows Media Foundation low-latency decoder (`IMFTransform::GetAttributes()` `CODECAPI_AVLowLatencyMode=1`, `MF_LOW_LATENCY=1`, `CODECAPI_AVDecNumWorkerThreads=1`, tight `1920×1080` NV12 macroblock cropping) → cross-session file-backed triple-buffer (`C:\ProgramData\NectAda\video_frame.shm`) → Windows 11 `MFCreateVirtualCamera` COM DLL (`C:\ProgramData\NectAda\nectada_vcam.dll`, exposed as **`NectAda Camera (Windows Virtual Camera)`**).
4. **Android Compatibility:** Targets **Android 16 (`compileSdk = 36`, `targetSdk = 36`)** while supporting **Android 8.0+ (`minSdk = 26`)** via runtime API gating (`WIFI_MODE_FULL_LOW_LATENCY` API 29+, `KEY_LOW_LATENCY` API 30+, `POST_NOTIFICATIONS` API 33+, `FOREGROUND_SERVICE_TYPE_*` API 34+, 16 KB ELF page alignment for Android 15/16).
5. **UI Aesthetic:** Follows the **HYDE** & **PureScan** monochrome architectural design language on both Windows (Tauri v2 + React 19 + Tailwind v4) and Android (Jetpack Compose), including studio dBFS (`-54..0 dB`) VU meters, persistent `localStorage` settings, and Android full-immersive `#000000` **OLED Blackout** (hiding status & navigation bars).

---

## 2. Wire Protocol (`nectada-proto`)

### Ports & Transport
- **Control Plane:** TCP `:49200` — 4-byte little-endian length prefix + UTF-8 JSON `ControlMessage`.
- **Media Plane (Wired USB via `adb forward`):** TCP `:49201` with `TCP_NODELAY = true`, 2-byte little-endian length prefix + 16-byte `MediaHeader` + payload.
- **Media Plane (Wi-Fi / USB Tethering):** UDP `:49201` (PC → Phone Speaker) & UDP `:49202` (Phone → PC Mic & Video), `IP_TOS = 0xB8` (DSCP EF / WMM Voice priority).
- **Discovery:** `adb devices -l` (with `CREATE_NO_WINDOW` and SDK path fallback) + mDNS `_nectada._tcp.local.` + QR pairing URI `nectada://<ip>:49200`.

### Binary `MediaHeader` (16 bytes, little-endian)

| Offset | Size | Field | Description |
|---|---|---|---|
| 0 | 2 | `magic` | ASCII `"NA"` (`0x4E, 0x41`) |
| 2 | 1 | `stream_id` | `1` = Speaker PCM, `2` = Mic PCM, `3` = Video Fragment, `4` = Ping, `5` = Pong |
| 3 | 1 | `flags` | `bit0`: EndOfFrame/Keyframe, `bit1`: 24-bit PCM (0 = 16-bit), `bit2`: HEVC (0 = H.264), `bit3`: Stereo (0 = Mono) |
| 4 | 4 | `seq` | Monotonic per-stream sequence number (`u32`) |
| 8 | 8 | `timestamp_us` | Sender monotonic clock in microseconds (`u64`) |

### Audio Framing & Latency Buffer Targets
- Sample rate: **48,000 Hz** (matches Android native AAudio mixer).
- Packet size: **192 frames = 4.0 ms** (`784 B` total @ 16-bit stereo, `1168 B` total @ 24-bit packed stereo — single MTU packet).
- Android keeps unity gain (`1.0`); gain + soft limiting (`tanh` knee above `0.85`) runs once cleanly in float32 on PC.
- **Buffer Targets** (sized above Windows WASAPI shared loopback's 10 ms engine burst to eliminate underrun clicks):
  - `UltraGame`: **12.0 ms USB / 18.0 ms Wi-Fi**
  - `Balanced`: **18.0 ms USB / 26.0 ms Wi-Fi**
  - `Stable`: **28.0 ms USB / 40.0 ms Wi-Fi**
- Clock-drift protection: Android Oboe output callback monitors EWMA ring-buffer occupancy and applies inaudible ±0.12% linear micro-resampling, triple-burst hardware DMA (`burst * 3`), and 2.0 ms (`96`-frame) anti-pop crossfade recovery.

### Video Fragmentation & Windows 11 Virtual Camera Contract
- **VideoFragHeader (4 bytes, `stream_id = 3`):** `frame_id: u16`, `frag_idx: u8`, `frag_count: u8` (`<= 1350 B` per UDP chunk; `<= 65000 B` single-packet or `32768 B` split over USB TCP).
- **Bitrate Presets (1080p @ 30 fps):** `High = 22 Mbps`, `Balanced = 12 Mbps`, `Lite = 6 Mbps`.
- **Cross-Session Triple-Buffer (`C:\ProgramData\NectAda\video_frame.shm`):**
  - 144-byte `ShmHeader` (`magic = "NAVF"`, `version = 1`, atomic `seq`, atomic `active_slot`, 3 × 32-byte `SlotHeader`) + 3 × `3,110,400`-byte `1920×1080` NV12 slots (`9,331,344` bytes total).
  - Explicit SDDL ACLs grant `NT AUTHORITY\LOCAL SERVICE` (`FrameServer`, Session 0), `Users`, and `ALL APPLICATION PACKAGES` read/execute access.
- **COM Server (`C:\ProgramData\NectAda\nectada_vcam.dll`, CLSID `{9E7CADA0-1080-430F-9F01-4E4543544144}`):**
  - Registered in `HKLM\SOFTWARE\Classes\CLSID\...` (`ThreadingModel = "Both"`).
  - Implements `IClassFactory` → `IMFActivate` (`NectAdaActivator`) → `IMFMediaSourceEx` + `IMFGetService` + `IKsControl` (`NectAdaMediaSource`) → `IMFMediaStream2` + `IKsControl` (`NectAdaMediaStream`).
  - Decorates stream 0 with `MF_DEVICESTREAM_STREAM_CATEGORY = PINNAME_VIDEO_CAPTURE`, `MF_DEVICESTREAM_STREAM_ID = 0`, `MF_DEVICESTREAM_FRAMESERVER_SHARED = 1`, `MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES = 1`.
  - Delivers `MFCreate2DMediaBuffer` (`IMF2DBuffer`) NV12 frames stamped with live `MFGetSystemTime()`, hosted by `VirtualCameraHost` on a dedicated MTA thread inside `nectada-core`.

---

## 3. Monorepo Layout

```text
d:\proj\NectAda\
├── Cargo.toml                  # Rust workspace
├── README.md                   # User & developer documentation
├── GEMINI.md                   # Session handoff
├── docs/
│   └── SPEC.md                 # This specification
├── crates/
│   ├── nectada-proto/          # Binary header, control JSON, video reassembler
│   ├── nectada-core/           # WASAPI capture/render, USB/Wi-Fi transport, MF decode, SHM writer, VirtualCameraHost
│   └── nectada-vcam/           # Win11 MFCreateVirtualCamera user-mode COM DLL
└── apps/
    ├── desktop/                # Tauri v2 + React 19 + Tailwind v4 (HYDE/PureScan UI)
    └── android/                # Kotlin + Jetpack Compose + C++ Oboe NDK + Camera2/MediaCodec
```
