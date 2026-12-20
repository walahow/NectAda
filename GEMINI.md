# NectAda (`d:\proj\NectAda`) — Project Handoff

## What It Is
**NectAda** is an ultra-low-latency, **end-to-end encrypted (Protocol v2)** Windows 11 ↔ Android device bridge (Wired **USB** + opt-in **5 GHz Wi-Fi**) allowing a PC to use an Android phone as:
1. **Lossless Gaming Speaker (PC → Phone):** 48 kHz 16/24-bit stereo PCM via Windows WASAPI low-latency loopback (2 ms high-res `WaitableTimer` + silent render keep-alive + auto-follow default playback + 60 Hz `IAudioEndpointVolume` taskbar volume/mute sync) → Android C++ Oboe/AAudio fast-path playback (`burst * 3`, `12/18/28 ms` USB & `18/26/40 ms` Wi-Fi buffers, EWMA clock-drift micro-resampling, 2 ms anti-pop crossfade).
2. **Wideband Microphone (Phone → PC):** Android Oboe `InputPreset::VoiceRecognition` hardware analog preamp (48 kHz PCM) → Windows VB-Cable (`CABLE In 16ch` default / `CABLE Input` → `CABLE Output`) via native `GetMixFormat()` multi-channel rendering, with `0–1600%` soft-limited preamp, `-55 dBFS` floor gate, Echo Guard, VB-Cable cross-bus feedback-loop guard, and 3-second zero-feedback `TEST MIC (3S)`.
3. **1080p 30fps Low-Latency Camera (Phone → PC):** Android `Camera2` → zero-copy `MediaCodec` H.264 Baseline (`KEY_LATENCY=1`, `0 B-frames`, `KEY_LOW_LATENCY=1`) / HEVC (`22/12/6 Mbps`) → Windows Media Foundation low-latency decode (`GetAttributes()` `AVLowLatencyMode=1` + `MF_LOW_LATENCY=1` + `WorkerThreads=1`, `1920×1088 → 1920×1080` NV12 packing) → cross-session file-backed triple-buffer (`C:\ProgramData\NectAda\video_frame.shm`, protected DACL `SYSTEM/Admins/CurrentUser/LOCAL SERVICE` only, zeroed on stop/disconnect) → Windows 11 `MFCreateVirtualCamera` COM DLL (`C:\Program Files\NectAda\nectada_vcam.dll`, exposed as **`NectAda Camera (Windows Virtual Camera)`**).
4. **Protocol v2 Security:** Ephemeral P-256 ECDH + 6-digit Pairing PIN (PBKDF2-HMAC-SHA256 100k iters, 3-failure rate limit + PIN rotation) → persistent paired PSK (Android Keystore AES-256-GCM / Windows user-only `trust_store.json`) → **AES-256-GCM** encrypted Control TCP & Media UDP/TCP with 64-packet per-stream anti-replay windows; safe **`USB ONLY` default** (`127.0.0.1`-only bindings, zero mDNS/UDP exposure until Wi-Fi is opted in); automatic Camera/Mic/Speaker/Blackout teardown on disconnect or 6 s heartbeat timeout; automatic `adb forward --remove` cleanup.

UI on both Windows (Tauri v2 + React 19 + Tailwind v4) and Android (Kotlin + Jetpack Compose) follows the **HYDE** (`D:\proj\HYDE`) & **PureScan** (`D:\proj\PDFConvert`) monochrome architectural aesthetic, with studio dBFS (`-54..0 dB`) VU meters, persistent `localStorage` defaults, and full-immersive Android **OLED Blackout** (hides both status and navigation bars).

---

## Installed Local Toolchains & Deploy Paths (2026-12-20)
- **Rust:** `rustc 1.100.1` / `cargo 1.100.1` (`C:\Users\latif\.cargo\bin`)
- **JDK 17:** Eclipse Temurin `17.0.21.1` (`C:\Users\latif\.jdks\jdk-17.0.21.1+2`, `JAVA_HOME` in User env)
- **Android CLI & SDK:** `C:\Users\latif\AppData\Local\Android\Sdk` (`ANDROID_HOME` in User env; `platform-tools`/`adb`, `platforms/android-36`, `build-tools/34–36`, `cmake/3.22.1`, `ndk/27.0.12077973` & `27.3.13750724`)
- **Installed PC App:** `C:\Users\latif\AppData\Local\Programs\NectAda\NectAda.exe` + Start Menu shortcut (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\NectAda.lnk`)
- **Registered Virtual Cam DLL:** `C:\ProgramData\NectAda\nectada_vcam.dll` (HKLM CLSID `{9E7CADA0-1080-430F-9F01-4E4543544144}`, `LOCAL SERVICE:(RX)`)
- **Shared Video Frame File:** `C:\ProgramData\NectAda\video_frame.shm` (`LOCAL SERVICE:(R)`)
- **Virtual Audio Driver:** VB-Audio Virtual Cable installed (`CABLE Input`, `CABLE In 16ch`, `CABLE Output`)
- **Test Phone:** `Infinix X6886` (`HOT 60 Pro+`, Android 16 / API 36, ADB serial `153867056F000869`)

---

## Commands
```powershell
# Rust automated unit tests (27 tests across proto, core, vcam)
cargo test --workspace

# Live Windows hardware probes (WASAPI loopback, CABLE In 16ch render, FrameServer ReadSample)
cargo test -p nectada-core live_wasapi_enumerate_and_capture_packets -- --ignored --nocapture
cargo test -p nectada-core live_render_sink_opens_cable_in_16ch -- --ignored --nocapture
cargo test -p nectada-core live_vcam_start_and_enumerate -- --ignored --nocapture

# Build & install standalone PC release app (MUST pass --features custom-protocol!)
cd d:\proj\NectAda\apps\desktop; npm run build
cd d:\proj\NectAda; cargo build --release -p nectada-desktop --features custom-protocol -p nectada-vcam
Copy-Item target\release\nectada-desktop.exe "$env:LOCALAPPDATA\Programs\NectAda\NectAda.exe" -Force
Copy-Item target\release\nectada_vcam.dll "C:\ProgramData\NectAda\nectada_vcam.dll" -Force

# Register hardened Virtual Camera DLL in C:\Program Files\NectAda (elevated / UAC)
.\scripts\install_vcam_admin.ps1

# Build, test, and install Android APK onto USB phone
cd d:\proj\NectAda\apps\android; .\gradlew.bat testDebugUnitTest assembleDebug assembleRelease --no-daemon
adb install -r d:\proj\NectAda\apps\android\app\build\outputs\apk\debug\app-debug.apk
```

---

## Verification Status (Honest Summary — 2026-12-20)
- **Verified (Automated + Live Hardware on Windows 11 + Infinix X6886 Android 16):**
  - `cargo test --workspace`: **27 passed, 0 failed** (`nectada-proto` 5, `nectada-core` 18, `nectada-vcam` 4), 0 warnings.
  - `apps/desktop` `npm run build` + `cargo build --release -p nectada-desktop --features custom-protocol`: **0 errors, 0 warnings**; installed & running cleanly as GUI subsystem (`2`), no console popups (`CREATE_NO_WINDOW` on `adb`).
  - `apps/android` `gradlew.bat testDebugUnitTest assembleDebug`: **BUILD SUCCESSFUL**, installed & launched on **Infinix X6886 (Android 16 / API 36)**.
  - **Live Speaker:** WASAPI loopback verified (`4 - 24G4`), impulse test & live gaming audio confirmed on phone speaker, Windows taskbar volume sync (`SYNC PC VOL`), `200%` soft-limited gain, `12 ms` USB buffer + triple-burst Oboe DMA fix applied.
  - **Live Microphone:** VB-Cable `CABLE In 16ch` live hardware write verified (`live_render_sink_opens_cable_in_16ch`), `VoiceRecognition` hardware analog preamp enabled, `0–1600%` soft-limited gain, `-21 dB` live speech confirmed on dBFS meter, VB-Cable cross-bus feedback guard verified, `TEST MIC (3S)` high-res 4 ms replay verified.
  - **Live 1080p30 Camera & Virtual Cam:** Live `30 FPS · 12.3 MBPS` front camera stream verified in NectAda UI; Windows 11 `FrameServer` `MFEnumDeviceSources` + `ActivateObject` + `IMFSourceReader::ReadSample` verified returning `3,110,400`-byte `1920×1080` NV12 frames (`live_vcam_start_and_enumerate`); `1920×1088 → 1920×1080` tight packing added to feed live frames into `video_frame.shm`.
- **Not Yet Long-Duration Soak Tested:**
  - 15+ minute continuous Wi-Fi 5 GHz gaming session + glass-to-glass stopwatch latency measurement in OBS/Discord.
  - Live visual confirmation inside Windows Camera app *after* the latest `1920×1088 → 1920×1080` SHM packing fix (ready to verify next time Camera app is opened).
