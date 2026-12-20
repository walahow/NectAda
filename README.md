# NectAda

**Ultra-low-latency Windows 11 ↔ Android audio & video bridge** over **Wired USB** (`adb forward`) or **5 GHz Wi-Fi** (UDP + DSCP EF QoS + mDNS/QR pairing).

Use your Android phone as a:
1. **Lossless Gaming Speaker (PC → Phone):** 48 kHz 16/24-bit stereo PCM via Windows WASAPI low-latency loopback → Android C++ Oboe (`AAudio`) fast-path playback with EWMA crystal clock-drift micro-resampling, Windows taskbar volume sync (`SYNC PC VOL`), and 1-tap **OLED Blackout** mode.
2. **Wideband Microphone (Phone → PC):** 48 kHz PCM captured via Android Oboe (`InputPreset::VoiceRecognition` hardware mic preamp) → Windows VB-Cable (`CABLE In 16ch` / `CABLE Input` → `CABLE Output`), with a `0–1600%` soft-limited preamp, Acoustic Echo Guard, anti-feedback routing protection, and a zero-feedback **`TEST MIC (3S)`** recorder/replayer.
3. **1080p 30fps Low-Latency Virtual Camera (Phone → PC):** Zero-copy Android `Camera2` → hardware `MediaCodec` H.264/HEVC (`0 B-frames`, `KEY_LOW_LATENCY=1`) → Windows Media Foundation low-latency decoder → cross-session triple-buffered shared memory → native Windows 11 **`NectAda Camera (Windows Virtual Camera)`** (`MFCreateVirtualCamera`) usable in Windows Camera, OBS, Discord, Zoom, and browsers.

Both the **Windows Desktop App** (Tauri v2 + React 19 + Tailwind v4) and **Android App** (Kotlin + Jetpack Compose) follow the monochrome architectural **HYDE / PureScan** design system (`#f5f5f7`, `#ffffff`, `#18181b`, `#2eb846` emerald live telemetry, `Inter` + `JetBrains Mono`).

---

## Architecture Overview

```mermaid
flowchart LR
    subgraph PC["Windows 11 PC (Rust + Tauri v2)"]
        CAP["WASAPI Loopback Capture<br/>2ms Hi-Res Timer + IAudioEndpointVolume"]
        SINK["AudioOutputSink Trait<br/>v1: VB-Cable (2ch / 16ch) · v2: SysVAD"]
        DEC["Media Foundation Decoder<br/>AVLowLatencyMode + 1920x1080 NV12"]
        SHM["Cross-Session File MMAP<br/>C:\ProgramData\NectAda\video_frame.shm"]
        VCAM["nectada_vcam.dll (FrameServer Session 0)<br/>IMFActivate -> IMFMediaSourceEx -> NectAda Camera"]
        CORE["nectada-core<br/>Transport + Telemetry + Mic Test"]
        UI["Tauri v2 UI<br/>React 19 + Tailwind v4 (HYDE Theme)"]

        CAP -->|"48kHz 16/24-bit PCM"| CORE
        CORE -->|"48kHz PCM"| SINK
        CORE -->|"H.264/HEVC Annex-B"| DEC --> SHM --> VCAM
        CORE <-->|"Tauri IPC + 30Hz Telemetry"| UI
    end

    subgraph LINK["Unified Transport"]
        USB["Wired USB<br/>adb forward TCP_NODELAY :49200-49201"]
        WIFI["5 GHz Wi-Fi<br/>TCP :49200 + UDP :49201-49202 (DSCP 0xB8)"]
    end

    subgraph PHONE["Android 8–16 (Kotlin + Compose + C++ Oboe)"]
        SVC["LinkForegroundService<br/>WIFI_MODE_FULL_LOW_LATENCY + WakeLock + mDNS"]
        OBOE_OUT["C++ Oboe Output (AAudio)<br/>Triple-Burst DMA + Drift Micro-Resampler"]
        OBOE_IN["C++ Oboe Input (AAudio)<br/>VoiceRecognition Hardware Preamp"]
        CAM["Camera2 -> MediaCodec Surface<br/>1080p30 Baseline H.264 / HEVC"]
        AUI["Jetpack Compose HUD<br/>HYDE Theme + Immersive OLED Blackout"]

        SVC --> OBOE_OUT
        OBOE_IN --> SVC
        CAM --> SVC
        SVC <--> AUI
    end

    CORE <--> LINK <--> SVC
```

---

## Repository Structure

```text
NectAda/
├── Cargo.toml                     # Rust workspace manifest
├── README.md                      # User & developer documentation (this file)
├── GEMINI.md                      # Project handoff & environment summary
├── docs/
│   └── SPEC.md                    # Wire protocol, framing, and architectural spec
├── crates/
│   ├── nectada-proto/             # Binary MediaHeader (16B), VideoFragHeader (4B), ControlMessage JSON, VideoReassembler
│   ├── nectada-core/              # NectAdaEngine, WASAPI capture/render, USB/Wi-Fi transport, MF decoder, SHM writer, VirtualCameraHost
│   └── nectada-vcam/              # Windows 11 MFCreateVirtualCamera COM DLL (IMFActivate/IMFMediaSourceEx/IMFMediaStream2/IKsControl)
└── apps/
    ├── desktop/                   # Tauri v2 + React 19 + TypeScript + Tailwind v4 desktop app
    └── android/                   # Android 16 (compileSdk=36, minSdk=26) Kotlin + Compose + C++ Oboe NDK app
```

---

## Quick Start (Daily Driver)

### Prerequisites
- **Windows 11** (required for `MFCreateVirtualCamera`).
- **Android 8.0+ (API 26–36)** phone (tested live on **Android 16 / API 36**).
- **[VB-Audio Virtual Cable](https://vb-audio.com/Cable/)** (free) for exposing the phone microphone to Discord/OBS/Windows via `CABLE Output`.
- For **Wired USB**: Enable **Developer options → USB debugging** on your Android phone and approve the PC RSA prompt.

### 1. Install on Android
With your phone connected via USB (USB Debugging enabled):
```powershell
adb install -r d:\proj\NectAda\apps\android\app\build\outputs\apk\debug\app-debug.apk
```
Open **NectAda** on your phone, grant **Microphone**, **Camera**, and **Notification** permissions, and tap **START LINK**.

### 2. Install & Register on Windows 11
- Installed desktop app location: `%LOCALAPPDATA%\Programs\NectAda\NectAda.exe` (also pinned in Windows Start Menu as **NectAda**).
- Installed Virtual Camera COM DLL: `C:\ProgramData\NectAda\nectada_vcam.dll` (readable by `NT AUTHORITY\LOCAL SERVICE` for Windows Camera Frame Server).
- One-time elevated COM registration (Administrator PowerShell or UAC prompt):
  ```powershell
  regsvr32 C:\ProgramData\NectAda\nectada_vcam.dll
  ```

### 3. Recommended Audio Routing (Speaker + Mic Together Without Feedback)
To avoid software feedback loops between Speaker and Microphone, they must use **separate Windows audio buses**:
1. **Windows Taskbar Playback Output (Speaker icon):** Select a **non-VB-Cable** output device — e.g. your monitor's silent HDMI/DisplayPort audio (`4 - 24G4 (AMD High Definition Audio Device)`) or muted speakers.
2. **NectAda → Gaming Speaker:** Leave `WASAPI LOOPBACK SOURCE` on `System Default Playback` (auto-follows Windows taskbar changes within ~0.5 s) and keep **`SYNC PC VOL`** ON so your PC taskbar volume slider and keyboard volume keys control your phone speaker.
3. **NectAda → Microphone:** Select **`CABLE In 16ch (VB-Audio Virtual Cable)`** (default) or **`CABLE Input (VB-Audio Virtual Cable)`**, and keep **`ECHO GUARD`** ON.
4. **Discord / OBS / Games / Windows Input:** Choose **`CABLE Output (VB-Audio Virtual Cable)`** as your microphone.
5. **Windows Camera / OBS / Discord / Chrome:** Choose **`NectAda Camera (Windows Virtual Camera)`** as your webcam.

---

## Controls & Defaults

All desktop settings automatically save to `localStorage` (`nectada.settings.v1`) and restore on next launch.

| Section | Control | Default | Notes |
|---|---|---|---|
| **Speaker** | `SYNC PC VOL` | **ON** | Polls Windows `IAudioEndpointVolume` at 60 Hz using Windows' dB taper + click-free smoothing and mute sync. |
| **Speaker** | Jitter Buffer Profile | **`ULTRA GAME`** | `ULTRA GAME` (`12 ms USB / 18 ms Wi-Fi`), `BALANCED` (`18 / 26 ms`), `STABLE` (`28 / 40 ms`). Must exceed Windows' 10 ms WASAPI shared burst to prevent underrun pops. |
| **Speaker** | PCM Bit Depth | **`24-BIT`** | 48 kHz uncompressed stereo PCM (`16-BIT`: 1.54 Mbps, `24-BIT`: 2.30 Mbps). |
| **Speaker** | Speaker Gain | **`150%`** | Range `0–200%`. Bit-exact lossless at `<= 100%`; smooth tanh soft limiter above `100%`. |
| **Microphone** | Virtual Mic Sink | **`CABLE In 16ch`** | Supports 2ch and multi-channel (`GetMixFormat()`) endpoints; blocks routing into the active speaker loopback bus. |
| **Microphone** | Mic Preamp Gain | **`1190%`** | Range `0–1600%` (+24 dB) with `-55 dBFS` floor gate and transparent soft limiter. |
| **Microphone** | `TEST MIC (3S)` | — | Mutes speaker, records 3 s from phone mic, mutes mic, and plays back through the phone speaker at exact 4 ms high-res pacing with zero feedback. |
| **Camera** | Resolution / Preset | **`1080p30` · `BALANCED 12M`** | `HIGH 22M` / `BALANCED 12M` / `LITE 6M`, `H.264` (Baseline, 0 reorder frames) or `HEVC`, `MAIN / WIDE / FRONT` lens, `AE/AF LOCK`, `TORCH`. |
| **Android** | `OLED BLACKOUT` | — | Pure `#000000` full-screen immersive mode hiding both status and navigation bars while keeping audio & camera running; double-tap anywhere to wake. |

---

## Building From Source

### Required Toolchains (No Android Studio Needed)
- **Rust** (`rustup` / `cargo`, MSVC x64 toolchain via Visual Studio Build Tools 2022)
- **Node.js + npm** (for Vite 6 / React 19 / Tailwind v4 desktop frontend)
- **OpenJDK 17** (`JAVA_HOME`) + **Android SDK** (`ANDROID_HOME`: `platform-tools`, `platforms/android-36`, `build-tools/34–36`, `cmake/3.22.1`, `ndk/27.x`)

### Build & Test Commands

```powershell
# 1. Run all Rust unit tests (27 automated tests across proto, core, vcam)
cargo test --workspace

# 2. Optional live Windows hardware integration probes (requires local audio/VCam)
cargo test -p nectada-core live_wasapi_enumerate_and_capture_packets -- --ignored --nocapture
cargo test -p nectada-core live_render_sink_opens_cable_in_16ch -- --ignored --nocapture
cargo test -p nectada-core live_vcam_start_and_enumerate -- --ignored --nocapture

# 3. Build desktop frontend (TypeScript strict check + Vite production bundle)
cd d:\proj\NectAda\apps\desktop; npm install; npm run build

# 4. Build standalone Windows release binaries (embeds frontend dist/ via custom-protocol)
cd d:\proj\NectAda
cargo build --release -p nectada-desktop --features custom-protocol
cargo build --release -p nectada-vcam

# 5. Install Windows binaries & register Virtual Camera DLL (elevated for HKLM)
Copy-Item d:\proj\NectAda\target\release\nectada-desktop.exe "$env:LOCALAPPDATA\Programs\NectAda\NectAda.exe" -Force
Copy-Item d:\proj\NectAda\target\release\nectada_vcam.dll "C:\ProgramData\NectAda\nectada_vcam.dll" -Force
regsvr32 C:\ProgramData\NectAda\nectada_vcam.dll

# 6. Build & test Android APK (C++ Oboe NDK arm64-v8a + armeabi-v7a + Kotlin tests)
cd d:\proj\NectAda\apps\android
.\gradlew.bat testDebugUnitTest assembleDebug --no-daemon
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

---

## Troubleshooting

- **Phone not showing under `USB (ADB)`:** Unplug and replug the USB cable, switch USB mode from *Charge only* to *File Transfer*, ensure **USB debugging** is enabled, and tap **Allow** on the phone's RSA prompt.
- **"Feedback loop blocked" when enabling Mic:** Your Windows default playback device is currently set to `CABLE Input` or `CABLE In 16ch` (which share VB-Cable's internal bus). Switch Windows taskbar playback output to a non-VB-Cable endpoint (like your monitor's HDMI/DP audio) so VB-Cable is dedicated exclusively to the microphone.
- **`NectAda Camera` not appearing in Windows Camera / OBS / Discord:**
  1. Ensure `NectAda.exe` is running (it hosts the live `MFCreateVirtualCamera` session).
  2. Verify `C:\ProgramData\NectAda\nectada_vcam.dll` is registered in `HKLM` (via elevated `regsvr32`) and readable by `NT AUTHORITY\LOCAL SERVICE`.
- **Occasional speaker clicks when streaming Camera + Speaker together:** Toggle Camera OFF when gaming without a webcam, or switch Speaker Jitter Buffer Profile from `ULTRA GAME (12 ms)` to `BALANCED (18 ms)`.
- **Building `nectada-desktop` directly with `cargo build` shows "localhost refused to connect":** Always pass `--features custom-protocol` so Tauri embeds `apps/desktop/dist/` inside the executable instead of connecting to the Vite dev server.

---

## Future Distributable Upgrade Seams

The codebase keeps clean trait boundaries for future consumer packaging:
- **`AudioOutputSink`** (`crates/nectada-core/src/audio/mod.rs`): Replace `WasapiRenderSink` (VB-Cable) with a custom EV-signed Windows SysVAD kernel audio driver exposing native `NectAda Speaker` & `NectAda Microphone`.
- **`Transport`** (`crates/nectada-core/src/transport.rs`): Add zero-ADB USB transport (USB Tethering / AOA2) alongside `AdbUsbTransport` and `LanUdpTransport`.
- **Packaging:** Bundle `nectada-desktop.exe` + `nectada_vcam.dll` registration inside a Tauri NSIS/MSI installer and sign release Android APKs.
#   N e c t A d a  
 #   N e c t A d a  
 #   N e c t A d a  
 