# NectAda

> **Ultra-low-latency, end-to-end encrypted Windows 11 ↔ Android device bridge** over **Local-Only USB Tethering** — turn your Android phone into a lossless PC gaming speaker, wideband microphone, 1080p 30fps Windows virtual webcam, 60fps extended display, keyboard/touchpad, and OLED companion dock with zero ADB and zero Wi-Fi exposure.

[![Version: v1.0.0](https://img.shields.io/badge/release-v1.0.0-18181b?style=flat-square)](../../releases)
[![Platform: Windows 11 + Android 8–16](https://img.shields.io/badge/platform-Windows%2011%20%7C%20Android%208--16-18181b?style=flat-square)](docs/SPEC.md)
[![Stack: Rust · Tauri v2 · Kotlin · C++ Oboe](https://img.shields.io/badge/stack-Rust%20%C2%B7%20Tauri%20v2%20%C2%B7%20Kotlin%20%C2%B7%20Oboe-2eb846?style=flat-square)](docs/SPEC.md)
[![License: MIT](https://img.shields.io/badge/license-MIT-52525b?style=flat-square)](#license)

![NectAda Windows 11 Desktop Dashboard](docs/screenshots/desktop-dashboard.png)

![NectAda Extended Display and Microphone Panels](docs/screenshots/desktop-display-mic.png)

| OLED Dock (`DECK`) | Helldivers 2 Pad (`HD2`) | Keyboard + Touchpad (`KB+PAD`) |
| :---: | :---: | :---: |
| ![NectAda Android OLED Dock Deck Mode](docs/screenshots/android-dock.png) | ![NectAda Android Helldivers 2 Stratagem Pad](docs/screenshots/android-hd2.png) | ![NectAda Android Keyboard and Touchpad Mode](docs/screenshots/android-kbpad.png) |

---

## 3-Step Quick Start

1. **Install NectAda on PC & Phone:** Run **`NectAda-Setup-x64-v<version>.exe`** on Windows 11 (automatically installs `NectAda.exe`, registers the hardened Windows 11 Virtual Camera `nectada_vcam.dll`, and sets up the Local-Only USB Tether Guard) and install **`NectAda-Android-<version>.apk`** on your Android phone. *(Optional: install free [VB-Audio Virtual Cable](https://vb-audio.com/Cable/) for Virtual Mic routing.)*
2. **Plug in USB & Enable USB Tethering:** Connect your phone with a USB data cable, open NectAda on Android, tap **USB Tethering Settings**, and toggle **USB tethering** ON (no ADB or Wi-Fi needed; 0% of PC internet uses your phone's mobile data).
3. **Pair Once with the 6-Digit PIN:** Launch NectAda on PC, enter the 6-digit PIN shown on your phone once to establish an AES-256-GCM trusted PSK, and future sessions will auto-connect automatically.

---

## Features

- **Local-Only USB Tethering Transport (Protocol v2):**
  - **Zero ADB & zero Wi-Fi/mDNS exposure** — runs natively over Android USB Tethering (`Remote NDIS` / `UsbNcm` / `CDC NCM`, including OEM USB tether driver detection) with strict OS-level USB NIC binding so traffic never traverses LAN/Wi-Fi.
  - Built-in **Local-Only USB Tether Guard** (`scripts/install_tether_guard_admin.ps1`) strips `0.0.0.0/0` & `::/0` default routes and sets interface metric `9999` on Android USB Tethering adapters (without touching Ethernet, Wi-Fi, VPNs, or WSL) so **0% of PC internet traffic** routes through your phone.
  - **End-to-end encrypted Protocol v2:** ephemeral P-256 ECDH + first-time **6-digit Pairing PIN** (PBKDF2-HMAC-SHA256, 3-failure rate limit + PIN rotation) → persistent paired **PSK** (Android Keystore AES-256-GCM / Windows user-only trust store) → **AES-256-GCM** encrypted Control TCP & Media streams with 64-packet anti-replay windows.
  - **Single-instance desktop enforcement** ensures launching NectAda again focuses the existing window cleanly instead of spawning duplicate sessions.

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
  - Decoded via Windows Media Foundation (`CODECAPI_AVLowLatencyMode=1`, `MF_LOW_LATENCY=1`, `WorkerThreads=1`, tight `1920×1080` NV12 packing) and published over a protected cross-session triple buffer (`C:\ProgramData\NectAda\video_frame.shm`, zeroed on stop/disconnect) into Windows 11's native **`MFCreateVirtualCamera`** COM DLL (`C:\Program Files\NectAda\nectada_vcam.dll`) — exposed to Windows Camera, OBS, Discord, Zoom, and browsers as **`NectAda Camera (Windows Virtual Camera)`**.

- **Extended Display (`DISPLAY` Mode — PC → Phone):**
  - USB-tethered **60 FPS / 30 FPS** second monitor over full-duplex TCP `:49203`, supporting **Parsec Virtual Display Driver (WHQL-signed Parsec VDD)** auto hot-plug (never touches `bcdedit` or Test Signing Mode) with clean UAC install/uninstall scripts (`scripts/install_vdd_admin.ps1` / `scripts/uninstall_vdd_admin.ps1`), or capturing any existing monitor.
  - **DXGI Desktop Duplication → D3D11 NV12 → Media Foundation H.264 / HEVC** hardware encoding (`10 / 20 / 35 Mbps`) with monotonic session sequencing and static-desktop IDR refresh.
  - Phone-friendly resolution presets: **`1080P 16:9` (`1920×1080`)**, **`720P 16:9` (`1280×720`)**, **`2400×1080 20:9`**, and **`1600×720 20:9`**.
  - Zero-copy Android `MediaCodec` **`SurfaceView`** decoding, **native Windows 11 multi-touch (`PT_TOUCH`)** injection with Screen 1 cursor anchor restore, pixel-exact **`FIT` / `FILL`** alignment, and a movable auto-fading Display pill.

- **OLED Dock Mode (Android Companion Display):**
  - Pure `#000000` full-immersive, **landscape-only**, burn-in-protected OLED companion surface (hides status & navigation bars, auto-dim/deep-sleep wake shield, and orbital pixel-shift protection) with tactile mechanical haptics, visual tile press flash, and a quick dropdown switcher for **`DECK` / `HD2` / `KB+PAD` / `DISPLAY`**.
  - **Malleable Deck Layout (`DECK`):** tap **`EDIT`** to drag-and-drop any section (`MEDIA`, `CLIPBOARD`, `TOGGLES`, `MACROS`) into a new slot, drag the dividers to resize section proportions, or hide/restore sections — saved persistently on device.
  - **Live NectAda toggles** right on the phone (Speaker, Mic, Camera, lens, torch, quick wake).
  - **Now Playing (Windows SMTC)** media telemetry & transport controls supporting **Spotify**, **YouTube**, **YouTube Music** (Chrome/Edge/Firefox/PWA), with `VK_MEDIA_*` fallback.
  - **Live privacy-safe clipboard preview** via `GetClipboardSequenceNumber` that respects Windows password-manager privacy flags (`ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory`).
  - **Custom Macro Editor (PC → Phone sync):** define custom shortcuts on desktop and sync them live to the phone Dock for native Win32 `SendInput` execution.
  - **Keyboard + Touchpad (`KB+PAD`):** malleable resizable/swappable/hideable layout with a 5-row **Set-1 scancode PC keyboard**, `HOLD` / `TOGGLE` modifiers (`CTRL`/`SHIFT`/`ALT`/`WIN`/`FN`), **Gboard IME quick-type bar**, `GESTURE` / `L-M-R` touchpad modes, `60 / 90 / 120 / MAX Hz` selector, and 2-stage precision/fast Edge-Motion with VSync pacing.
  - **Helldivers 2 123-Stratagem Pad (`HD2`):** complete 123-stratagem catalog with OLED-tuned VectorDrawable icons, customizable 8-slot dock loadout, and direct hardware Set-1 scan code transmission (WASD or Arrow keys).

- **Reliability, Version Safety & Diagnostics:**
  - **Version Mismatch Check:** automatically validates PC ↔ Android protocol/app compatibility on handshake and flags mismatched builds clearly.
  - **On-Demand Update Check:** manually check GitHub Releases from the desktop app without background telemetry or silent auto-updaters.
  - **One-Click Copy Diagnostics:** copies a clean, shareable snapshot of transport, adapter route status, audio/video telemetry, and version info to the clipboard for troubleshooting.
  - Monochrome architectural desktop & Android UI inspired by **HYDE** and **PureScan** (studio `-54..0 dBFS` VU meters, live RTT/jitter/buffer/drop telemetry, persistent `localStorage` settings, and tray background mode).

---

## Architecture

```mermaid
flowchart LR
    subgraph PC["Windows 11 PC (Rust + Tauri v2)"]
        CAP["WASAPI Loopback Capture<br/>2ms Timer + IAudioEndpointVolume"]
        SINK["AudioOutputSink Trait<br/>v1: VB-Cable (2ch/16ch) · v2: SysVAD"]
        DEC["Media Foundation Decoder<br/>AVLowLatencyMode + 1920x1080 NV12"]
        SHM["Cross-Session Triple Buffer<br/>ProgramData/NectAda/video_frame.shm"]
        VCAM["nectada_vcam.dll (FrameServer)<br/>Program Files/NectAda (Hardened ACL)"]
        DISP["Extended Display Capture<br/>Parsec VDD + DXGI + D3D11 MF Enc"]
        DOCK["OLED Dock & Input Backend<br/>SMTC · Clipboard · SendInput · PT_TOUCH"]
        CORE["nectada-core<br/>USB Tether NIC Bind + Protocol v2 AES-GCM"]
        UI["Tauri v2 Desktop UI<br/>React 19 + Tailwind v4 + Macro Editor"]

        CAP -->|"48 kHz PCM"| CORE
        CORE -->|"48 kHz PCM"| SINK
        CORE -->|"H.264 / HEVC"| DEC --> SHM --> VCAM
        DISP -->|"H.264 / HEVC (:49203)"| CORE
        CORE <-->|"Now Playing / Macros / KB+PAD / HD2"| DOCK
        CORE <-->|"Tauri IPC + Telemetry"| UI
    end

    subgraph LINK["Local-Only USB Tethering (AES-256-GCM)"]
        USB["USB RNDIS / CDC NCM NIC<br/>0.0.0.0/0 & ::/0 Stripped (Metric 9999)<br/>P-256 ECDH + 6-Digit PIN -> PSK"]
    end

    subgraph PHONE["Android 8–16 (Kotlin + Compose + C++ Oboe)"]
        SVC["LinkForegroundService<br/>USB NIC Bind + Protocol v2 Session"]
        OBOE_OUT["C++ Oboe Output (AAudio)<br/>Triple-Burst DMA + Drift Resampler"]
        OBOE_IN["C++ Oboe Input (AAudio)<br/>VoiceRecognition Hardware Preamp"]
        CAM["Camera2 -> MediaCodec Surface<br/>1080p30 Baseline H.264 / HEVC"]
        DDEC["MediaCodec SurfaceView<br/>60fps Display + PT_TOUCH"]
        AUI["Jetpack Compose HUD<br/>DECK · HD2 · KB+PAD · DISPLAY"]

        SVC --> OBOE_OUT
        OBOE_IN --> SVC
        CAM --> SVC
        SVC --> DDEC
        SVC <--> AUI
    end

    CORE <--> LINK <--> SVC
```

See [docs/SPEC.md](docs/SPEC.md) for the exact 16-byte binary `MediaHeader`, 4-byte `VideoFragHeader`, JSON `ControlMessage` schema, Protocol v2 cryptography, and Windows 11 `FrameServer` COM contract.

---

## Repository Layout

```text
NectAda/
├── .github/workflows/
│   ├── ci.yml                 # PR & main CI (Rust Windows tests, Desktop frontend, Android unit tests)
│   └── release.yml            # Tagged release pipeline (NSIS installer, portable ZIP, signed APK, SHA256SUMS)
├── Cargo.toml                 # Rust workspace manifest
├── installer/
│   └── NectAda.nsi            # All-in-One Windows 11 NSIS installer (NectAda + hardened VCam + Tether Guard + Uninstaller)
├── docs/
│   ├── SPEC.md                # Wire protocol & systems specification
│   └── screenshots/           # Desktop & Android UI captures
├── scripts/
│   ├── build_installer.ps1             # Local & CI NSIS All-in-One installer builder
│   ├── soak_monitor.ps1                # 30-min soak, Sleep/Wake, and USB tether resilience monitor
│   ├── install_vcam_admin.ps1          # Hardened Program Files install & HKLM regsvr32 for nectada_vcam.dll
│   ├── install_vdd_admin.ps1           # WHQL-signed Parsec VDD install & 16:9 / 20:9 mode config
│   ├── uninstall_vdd_admin.ps1         # Clean Parsec VDD removal
│   ├── install_tether_guard_admin.ps1  # Local-Only USB Tethering Guard scheduled task installer
│   └── uninstall_tether_guard_admin.ps1
├── crates/
│   ├── nectada-proto/         # Binary MediaHeader, VideoFragHeader, ControlMessage, Protocol v2 crypto
│   ├── nectada-core/          # WASAPI capture/render, USB Tether transport & guard, Extended Display, Input, OLED Dock, MF decoder, VCam host
│   │   └── src/display/       # Parsec VDD hot-plug, DXGI capture, D3D11 NV12 + MF H.264/HEVC encoder
│   └── nectada-vcam/          # Windows 11 MFCreateVirtualCamera user-mode COM DLL
└── apps/
    ├── desktop/               # Tauri v2 + React 19 + TypeScript + Tailwind v4 desktop app (single-instance guard)
    └── android/               # Kotlin + Jetpack Compose + C++ Oboe NDK + Camera2/MediaCodec (API 26–36)
```

---

## Quick Start

### Prerequisites
- **Windows 11** (required for `MFCreateVirtualCamera`).
- **Android 8.0–16** (`minSdk 26`, `targetSdk 36`; tested live on Android 16 / API 36).
- **USB data cable** with Android **USB tethering** enabled in phone Settings (no ADB or USB debugging required).
- **[VB-Audio Virtual Cable](https://vb-audio.com/Cable/)** (free) for virtual microphone routing (`CABLE Output`).

### Option A: Download Prebuilt Release (Recommended)
1. Download **`NectAda-Setup-x64-v<version>.exe`** (All-in-One Windows 11 Installer) or `NectAda-Windows-x64-<version>.zip` (portable), plus **`NectAda-Android-<version>.apk`** and `SHA256SUMS.txt` from [GitHub Releases](../../releases).
2. Verify checksums (see [Windows SmartScreen & Checksum Verification](#windows-smartscreen--checksum-verification)).
3. Run `NectAda-Setup-x64-v<version>.exe` (installs `NectAda.exe`, registers hardened `C:\Program Files\NectAda\nectada_vcam.dll`, optionally installs the Local-Only USB Tether Guard, and adds a standard Windows Uninstaller) and install the APK on your Android phone.
4. Connect your phone via USB, enable **USB tethering** on Android, launch NectAda, and complete first-time **6-digit Pairing PIN** verification.

### Option B: Build from Source

#### 1. Build & Install on Windows 11
Requires **Rust** (MSVC x64 via Visual Studio Build Tools 2022) and **Node.js 20 / npm**.

```powershell
# Build frontend bundle
cd apps/desktop
npm ci
npm run build

# Build standalone release PC app (--features custom-protocol embeds dist/) & Virtual Cam DLL
cd ../..
cargo build --release -p nectada-desktop --features custom-protocol -p nectada-vcam

# Install PC app
New-Item -ItemType Directory -Force "$env:LOCALAPPDATA\Programs\NectAda" | Out-Null
Copy-Item target\release\nectada-desktop.exe "$env:LOCALAPPDATA\Programs\NectAda\NectAda.exe" -Force

# Or build the All-in-One Windows 11 NSIS installer (requires NSIS: winget install --id NSIS.NSIS -e)
.\scripts\build_installer.ps1 -Build
```

#### 2. Build & Install on Android (No Android Studio Required)
Requires **OpenJDK 17** (`JAVA_HOME`) and **Android SDK** (`ANDROID_HOME` with `platforms/android-36`, `cmake/3.22.1`, and `ndk/27.3.13750724`).

```powershell
cd apps/android
.\gradlew.bat testDebugUnitTest assembleDebug --no-daemon
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

### Feedback-Free Audio & Camera Routing

To use **Gaming Speaker + Phone Microphone** simultaneously with zero feedback loops, keep them on separate Windows audio buses:

1. **Windows Taskbar Playback Output:** Pick any **non-VB-Cable** output (e.g., an unused silent monitor HDMI/DisplayPort audio endpoint or muted speakers).
2. **NectAda → Gaming Speaker:** Leave `WASAPI LOOPBACK SOURCE` on `System Default Playback` (auto-follows taskbar switches) with **`SYNC PC VOL`** enabled.
3. **NectAda → Microphone:** Select **`CABLE In 16ch (VB-Audio Virtual Cable)`** (default) or **`CABLE Input`**, with **`ECHO GUARD`** enabled.
4. **Discord / OBS / Games / Windows Input:** Select **`CABLE Output (VB-Audio Virtual Cable)`** as your microphone.
5. **Windows Camera / OBS / Discord / Chrome:** Select **`NectAda Camera (Windows Virtual Camera)`** as your camera.

---

## Windows SmartScreen & Checksum Verification

Because `NectAda.exe` is currently an **unsigned open-source binary**, Windows Defender SmartScreen will show *"Windows protected your PC"* on first launch until the binary builds reputation or is Authenticode-signed.

1. **Verify your download against `SHA256SUMS.txt`** (published with every GitHub Release) using PowerShell:
   ```powershell
   Get-FileHash -Algorithm SHA256 .\NectAda-Setup-x64-v*.exe, .\NectAda-Android-*.apk
   Get-Content .\SHA256SUMS.txt
   ```
   Confirm that every SHA-256 hash matches `SHA256SUMS.txt` byte-for-byte.
2. **Proceed past SmartScreen:** In the SmartScreen dialog, click **More info** → **Run anyway**.
3. **Future Authenticode Signing (SignPath.io):** Once the repository is public, NectAda plans to enroll in [SignPath Foundation's free open-source Authenticode code signing](https://signpath.org/) via GitHub Actions so Windows releases ship with trusted signatures and zero SmartScreen warnings.

---

## Controls & Buffer Profiles

Settings automatically persist in `localStorage` across sessions.

| Stream | Setting | Options / Default |
|---|---|---|
| **Link** | Transport & Security | Local-Only USB Tethering (`Remote NDIS` / `UsbNcm`), Local-Only Tether Guard, 6-digit PIN → PSK, AES-256-GCM |
| **Speaker** | Jitter Buffer Profile | `ULTRA GAME` (default), `BALANCED`, `STABLE` |
| **Speaker** | PCM Format & Gain | 48 kHz `16-BIT` / `24-BIT` (default), `0–200%` soft-limited gain (default `150%`), `SYNC PC VOL` ON |
| **Microphone** | Sink & Preamp | `CABLE In 16ch` (default), `0–1600%` soft-limited gain (default `1190%`), `ECHO GUARD` ON, **`TEST MIC (3S)`** |
| **Camera** | Video Bridge | `1080p @ 30fps`, `HIGH 22M` / `BALANCED 12M` (default) / `LITE 6M`, `H.264` / `HEVC`, `MAIN / WIDE / FRONT` |
| **Display** | Extended Display | `1080P 16:9` / `720P 16:9` / `2400×1080 20:9` / `1600×720 20:9`, `60 / 30 FPS`, `10M / 20M / 35M`, `H.264 / HEVC`, `PT_TOUCH`, `FIT / FILL` |
| **Android** | OLED Dock Modes | Burn-in-protected `#000000` Dock switcher: **`DECK`** (toggles, SMTC, clipboard, macros), **`HD2`** (123-Stratagem Pad), **`KB+PAD`** (5-row Set-1 keyboard + touchpad), **`DISPLAY`** |

---

## Testing

```powershell
# All Rust unit tests (workspace)
cargo test --workspace -- --skip audio_levels_and_lazy_preview_base64_work

# Live Windows hardware probes (optional; requires active audio/VB-Cable/HKLM VCam)
cargo test -p nectada-core live_wasapi_enumerate_and_capture_packets -- --ignored --nocapture
cargo test -p nectada-core live_render_sink_opens_cable_in_16ch -- --ignored --nocapture
cargo test -p nectada-core live_vcam_start_and_enumerate -- --ignored --nocapture

# Desktop frontend build check
cd apps/desktop; npm ci; npm run build

# Android unit tests
cd apps/android; .\gradlew.bat testDebugUnitTest --no-daemon

# 30-minute live soak, Sleep/Wake & USB Tether resilience logger
.\scripts\soak_monitor.ps1 -DurationMinutes 30
```

---

## Automated Releases (GitHub Actions)

Tagged releases (`v*.*.*`) and manual `workflow_dispatch` runs execute [.github/workflows/release.yml](.github/workflows/release.yml), which runs Rust and Android tests, builds the **All-in-One Windows NSIS installer** (`NectAda-Setup-x64-v<version>.exe`), Windows portable ZIP, and signed Android release APK, generates `SHA256SUMS.txt`, and publishes a GitHub Release automatically.

### Required Repository Secrets
Configure these four secrets under **Settings → Secrets and variables → Actions** before tagging a release:

| Secret | Description |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | Base64-encoded Android release keystore (e.g. `base64 -w0 nectada-release.jks`, or in PowerShell `[Convert]::ToBase64String([IO.File]::ReadAllBytes("nectada-release.jks"))`) |
| `ANDROID_KEYSTORE_PASSWORD` | Keystore password passed to Gradle as `NECTADA_KEYSTORE_PASSWORD` |
| `ANDROID_KEY_ALIAS` | Signing key alias passed to Gradle as `NECTADA_KEY_ALIAS` |
| `ANDROID_KEY_PASSWORD` | Signing key password passed to Gradle as `NECTADA_KEY_PASSWORD` |

### Cutting a Release
```powershell
git tag v1.0.0
git push origin v1.0.0
```

---

## Troubleshooting

- **Phone not detected over USB Tethering:** Confirm the USB cable supports data, enable **USB tethering** in Android Settings, wait a few seconds for Windows to bring up the `Remote NDIS` / `UsbNcm` adapter, and click **Scan** in the Link panel.
- **PC internet switches to mobile data when USB tethering is enabled:** Click **Install Local-Only Tether Guard** in NectAda (or run `.\scripts\install_tether_guard_admin.ps1` as Administrator) so Windows automatically strips `0.0.0.0/0` and `::/0` routes on the USB tether NIC.
- **"Feedback loop blocked" when enabling Mic:** Windows default playback is currently set to `CABLE Input` or `CABLE In 16ch` (which share VB-Cable's internal bus). Switch Windows taskbar playback to a non-VB-Cable endpoint.
- **`NectAda Camera` not showing in Windows Camera / OBS / Discord:** Make sure `NectAda.exe` is running and `nectada_vcam.dll` was registered once via elevated `.\scripts\install_vcam_admin.ps1` (or `.\install_vcam_admin.ps1 -SourceDll .\nectada_vcam.dll` from a portable ZIP).
- **`NectAda.exe` shows "localhost refused to connect":** Rebuild with `--features custom-protocol` so Tauri embeds `apps/desktop/dist/` inside the binary.
- **Sharing a bug report:** Click **Copy Diagnostics** in the desktop app and paste the output into your issue.

---

## Roadmap

- Swap `WasapiRenderSink` (`AudioOutputSink` trait) for a custom EV-signed **SysVAD** kernel audio driver exposing native `NectAda Speaker` & `NectAda Microphone`.
- Enroll the NSIS installer in free open-source Authenticode signing via **SignPath.io** once public.

## License

MIT
