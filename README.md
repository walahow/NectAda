# NectAda

> **Ultra-low-latency Windows 11 ↔ Android audio & video bridge** over **Wired USB** or **5 GHz Wi-Fi** — turn your Android phone into a lossless PC gaming speaker, wideband microphone, and 1080p 30fps Windows virtual webcam.

[![Platform: Windows 11 + Android 8–16](https://img.shields.io/badge/platform-Windows%2011%20%7C%20Android%208--16-18181b?style=flat-square)](docs/SPEC.md)
[![Stack: Rust · Tauri v2 · Kotlin · C++ Oboe](https://img.shields.io/badge/stack-Rust%20%C2%B7%20Tauri%20v2%20%C2%B7%20Kotlin%20%C2%B7%20Oboe-2eb846?style=flat-square)](docs/SPEC.md)
[![License: MIT](https://img.shields.io/badge/license-MIT-52525b?style=flat-square)](#license)

---

## Features

- **Lossless Gaming Speaker (PC → Phone):**
  - Uncompressed **48 kHz 16-bit / 24-bit stereo PCM** captured via Windows WASAPI low-latency loopback (`2 ms` high-resolution `WaitableTimer` + silent render keep-alive + auto-follow default playback device).
  - Played on Android through **C++ Oboe (`AAudio`)** fast-path (`burst * 3` DMA, EWMA crystal clock-drift micro-resampling, 2 ms anti-pop crossfade).
  - **`SYNC PC VOL`** polls Windows `IAudioEndpointVolume` at 60 Hz using Windows' real dB volume taper + mute sync so your PC taskbar slider and keyboard volume keys control your phone speaker seamlessly.
  - Up to **`200%` speaker gain** (bit-exact lossless at `<= 100%`, smooth tanh soft limiter above `100%`).

- **Wideband Microphone (Phone → PC):**
  - **48 kHz PCM** captured via Android Oboe (`InputPreset::VoiceRecognition` hardware analog preamp → fallback `Camcorder` → `Unprocessed`) routed into Windows **VB-Cable** (`CABLE In 16ch` / `CABLE Input` → `CABLE Output`) using native `GetMixFormat()` rendering.
  - **`0–1600%`** soft-limited digital preamp, `-55 dBFS` floor gate, **Acoustic Echo Guard**, automatic **VB-Cable cross-bus feedback-loop protection**, and a built-in zero-feedback **`TEST MIC (3S)`** record & replay check.

- **1080p 30fps Low-Latency Virtual Camera (Phone → PC):**
  - Zero-copy Android **`Camera2` → hardware `MediaCodec` Surface** encoding in H.264 Baseline (`KEY_LATENCY=1`, `0 B-frames`, `KEY_LOW_LATENCY=1`) or HEVC (`22 / 12 / 6 Mbps`), with remote lens switch (`MAIN / WIDE / FRONT`), `AE/AF LOCK`, and `TORCH`.
  - Decoded via Windows Media Foundation (`CODECAPI_AVLowLatencyMode=1`, `MF_LOW_LATENCY=1`, `WorkerThreads=1`) and published over a cross-session file-backed triple buffer into Windows 11's native **`MFCreateVirtualCamera`** COM DLL — exposed to Windows Camera, OBS, Discord, Zoom, and browsers as **`NectAda Camera (Windows Virtual Camera)`**.

- **Unified USB + 5 GHz Wi-Fi Transport & Minimalist UI:**
  - Wired **USB (`adb forward`, `TCP_NODELAY`)** and **5 GHz Wi-Fi** (UDP with DSCP EF `0xB8` QoS + mDNS `_nectada._tcp.local.` discovery + offline QR pairing).
  - Monochrome architectural desktop & Android UI inspired by **HYDE** and **PureScan** (studio `-54..0 dBFS` VU meters, live RTT/jitter/buffer/drop telemetry, persistent `localStorage` settings, and full-immersive `#000000` **OLED Blackout** hiding both Android status and navigation bars).

---

## Architecture

```mermaid
flowchart LR
    subgraph PC["Windows 11 PC (Rust + Tauri v2)"]
        CAP["WASAPI Loopback Capture<br/>2ms Timer + IAudioEndpointVolume"]
        SINK["AudioOutputSink Trait<br/>v1: VB-Cable (2ch/16ch) · v2: SysVAD"]
        DEC["Media Foundation Decoder<br/>AVLowLatencyMode + 1920x1080 NV12"]
        SHM["Cross-Session Triple Buffer<br/>ProgramData/NectAda/video_frame.shm"]
        VCAM["nectada_vcam.dll (FrameServer)<br/>IMFActivate -> IMFMediaSourceEx"]
        CORE["nectada-core<br/>Transport + Telemetry + Mic Test"]
        UI["Tauri v2 Desktop UI<br/>React 19 + Tailwind v4"]

        CAP -->|"48 kHz PCM"| CORE
        CORE -->|"48 kHz PCM"| SINK
        CORE -->|"H.264 / HEVC"| DEC --> SHM --> VCAM
        CORE <-->|"Tauri IPC + 30 Hz Stats"| UI
    end

    subgraph LINK["Unified Transport"]
        USB["Wired USB<br/>adb forward TCP_NODELAY :49200-49201"]
        WIFI["5 GHz Wi-Fi<br/>TCP :49200 + UDP :49201-49202 (DSCP 0xB8)"]
    end

    subgraph PHONE["Android 8–16 (Kotlin + Compose + C++ Oboe)"]
        SVC["LinkForegroundService<br/>WIFI_MODE_FULL_LOW_LATENCY + WakeLock"]
        OBOE_OUT["C++ Oboe Output (AAudio)<br/>Triple-Burst DMA + Drift Resampler"]
        OBOE_IN["C++ Oboe Input (AAudio)<br/>VoiceRecognition Hardware Preamp"]
        CAM["Camera2 -> MediaCodec Surface<br/>1080p30 Baseline H.264 / HEVC"]
        AUI["Jetpack Compose HUD<br/>Immersive OLED Blackout"]

        SVC --> OBOE_OUT
        OBOE_IN --> SVC
        CAM --> SVC
        SVC <--> AUI
    end

    CORE <--> LINK <--> SVC
```

See [docs/SPEC.md](docs/SPEC.md) for the exact 16-byte binary `MediaHeader`, 4-byte `VideoFragHeader`, JSON `ControlMessage` schema, and Windows 11 `FrameServer` COM contract.

---

## Repository Layout

```text
NectAda/
├── Cargo.toml                 # Rust workspace manifest
├── docs/
│   └── SPEC.md                # Wire protocol & systems specification
├── crates/
│   ├── nectada-proto/         # Binary MediaHeader, VideoFragHeader, ControlMessage, VideoReassembler
│   ├── nectada-core/          # WASAPI capture/render, USB/Wi-Fi transport, MF decoder, SHM writer, VirtualCameraHost
│   └── nectada-vcam/          # Windows 11 MFCreateVirtualCamera user-mode COM DLL
└── apps/
    ├── desktop/               # Tauri v2 + React 19 + TypeScript + Tailwind v4 desktop app
    └── android/               # Kotlin + Jetpack Compose + C++ Oboe NDK + Camera2/MediaCodec (API 26–36)
```

---

## Quick Start

### Prerequisites
- **Windows 11** (required for `MFCreateVirtualCamera`).
- **Android 8.0–16** (`minSdk 26`, `targetSdk 36`; tested live on Android 16 / API 36).
- **[VB-Audio Virtual Cable](https://vb-audio.com/Cable/)** (free) for virtual microphone routing (`CABLE Output`).
- **Android Platform-Tools (`adb`)** with **Developer options → USB debugging** enabled on the phone for wired USB mode.

### 1. Build & Install on Windows 11

Requires **Rust** (MSVC x64 via Visual Studio Build Tools 2022) and **Node.js / npm**.

```powershell
# Build frontend bundle
cd apps/desktop
npm install
npm run build

# Build standalone release PC app (--features custom-protocol embeds dist/) & Virtual Cam DLL
cd ../..
cargo build --release -p nectada-desktop --features custom-protocol
cargo build --release -p nectada-vcam

# Install PC app & Virtual Camera DLL (ProgramData grants LOCAL SERVICE read/execute for FrameServer)
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\Programs\NectAda", "C:\ProgramData\NectAda" | Out-Null
Copy-Item target\release\nectada-desktop.exe "$env:LOCALAPPDATA\Programs\NectAda\NectAda.exe" -Force
Copy-Item target\release\nectada_vcam.dll "C:\ProgramData\NectAda\nectada_vcam.dll" -Force

# Register Virtual Camera COM server in HKLM (run once in an Administrator terminal)
regsvr32 C:\ProgramData\NectAda\nectada_vcam.dll
```

### 2. Build & Install on Android (No Android Studio Required)

Requires **OpenJDK 17** (`JAVA_HOME`) and **Android SDK** (`ANDROID_HOME` with `platform-tools`, `platforms/android-36`, `build-tools`, `cmake/3.22.1`, and `ndk/27.x`).

```powershell
cd apps/android
.\gradlew.bat testDebugUnitTest assembleDebug --no-daemon
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

### 3. Feedback-Free Audio & Camera Routing

To use **Gaming Speaker + Phone Microphone** simultaneously with zero feedback loops, keep them on separate Windows audio buses:

1. **Windows Taskbar Playback Output:** Pick any **non-VB-Cable** output (e.g., an unused silent monitor HDMI/DisplayPort audio endpoint or muted speakers).
2. **NectAda → Gaming Speaker:** Leave `WASAPI LOOPBACK SOURCE` on `System Default Playback` (auto-follows taskbar switches) with **`SYNC PC VOL`** enabled.
3. **NectAda → Microphone:** Select **`CABLE In 16ch (VB-Audio Virtual Cable)`** (default) or **`CABLE Input`**, with **`ECHO GUARD`** enabled.
4. **Discord / OBS / Games / Windows Input:** Select **`CABLE Output (VB-Audio Virtual Cable)`** as your microphone.
5. **Windows Camera / OBS / Discord / Chrome:** Select **`NectAda Camera (Windows Virtual Camera)`** as your camera.

---

## Controls & Buffer Profiles

Settings automatically persist in `localStorage` (`nectada.settings.v1`) across sessions.

| Stream | Setting | Options / Default |
|---|---|---|
| **Speaker** | Jitter Buffer Profile | `ULTRA GAME` (`12 ms USB · 18 ms Wi-Fi`, default), `BALANCED` (`18 · 26 ms`), `STABLE` (`28 · 40 ms`) |
| **Speaker** | PCM Format & Gain | 48 kHz `16-BIT` / `24-BIT` (default), `0–200%` soft-limited gain (default `150%`), `SYNC PC VOL` ON |
| **Microphone** | Sink & Preamp | `CABLE In 16ch` (default), `0–1600%` soft-limited gain (default `1190%`), `ECHO GUARD` ON, **`TEST MIC (3S)`** |
| **Camera** | Video Bridge | `1080p @ 30fps`, `HIGH 22M` / `BALANCED 12M` (default) / `LITE 6M`, `H.264` / `HEVC`, `MAIN / WIDE / FRONT` |
| **Android** | Power & Display | 1-tap full-immersive **`OLED BLACKOUT`** (pure `#000000`, hides status + nav bars, double-tap to wake) |

---

## Testing

```powershell
# All Rust unit tests (27 automated tests across proto, core, vcam)
cargo test --workspace

# Live Windows hardware probes (optional; requires active audio/VB-Cable/HKLM VCam)
cargo test -p nectada-core live_wasapi_enumerate_and_capture_packets -- --ignored --nocapture
cargo test -p nectada-core live_render_sink_opens_cable_in_16ch -- --ignored --nocapture
cargo test -p nectada-core live_vcam_start_and_enumerate -- --ignored --nocapture

# Android unit tests
cd apps/android; .\gradlew.bat testDebugUnitTest --no-daemon
```

---

## Troubleshooting

- **Phone not detected under `USB (ADB)`:** Unplug and replug USB, switch phone USB mode from *Charge only* to *File Transfer*, confirm **USB debugging** is enabled, and tap **Allow** on the RSA prompt.
- **"Feedback loop blocked" when enabling Mic:** Windows default playback is currently set to `CABLE Input` or `CABLE In 16ch` (which share VB-Cable's internal bus). Switch Windows taskbar playback to a non-VB-Cable endpoint.
- **`NectAda Camera` not showing in Windows Camera / OBS / Discord:** Make sure `NectAda.exe` is running and `C:\ProgramData\NectAda\nectada_vcam.dll` was registered once via elevated `regsvr32`.
- **`NectAda.exe` shows "localhost refused to connect":** Rebuild with `--features custom-protocol` so Tauri embeds `apps/desktop/dist/` inside the binary.
- **Extra smoothness during pure gaming:** Turn the Camera toggle OFF when you don't need a webcam (reduces phone heat and USB bandwidth), or switch Speaker to `BALANCED (18 ms)`.

---

## Roadmap (Distributable Upgrade Seams)

- Swap `WasapiRenderSink` (`AudioOutputSink` trait) for a custom EV-signed **SysVAD** kernel audio driver exposing native `NectAda Speaker` & `NectAda Microphone`.
- Add zero-ADB USB transport (USB Tethering / AOA2) behind the `Transport` trait.
- Package a Tauri NSIS/MSI installer (bundled DLL registration) and signed Android release APK.

## License

MIT
