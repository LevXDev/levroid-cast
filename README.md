<p align="center">
  <img src="assets/logo.png" width="116" alt="Levroid Cast logo">
</p>

<h1 align="center">Levroid Cast</h1>

<p align="center">
  <b>100% Free, Open-Source Android Screen Mirroring for Windows 10/11 — 1080p · 60 FPS over Wi-Fi &amp; USB.</b><br>
  Written in <b>Rust</b> (Windows Desktop) &amp; <b>Kotlin</b> (Android Companion App) — zero ads, zero watermarks, zero paywalls.
</p>

<p align="center">
  <img src="docs/badges/platform-strip.svg" width="520" alt="Android 10-15 to Windows 10/11 — 1080p 60 FPS Wi-Fi and USB">
</p>

<br>

<p align="center">
  <a href="https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCast-Android.apk">
    <img src="docs/badges/btn-android.svg" height="62" alt="Download for Android (LevroidCast-Android.apk)">
  </a>
  &nbsp;
  <a href="https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCast.exe">
    <img src="docs/badges/btn-windows.svg" height="62" alt="Download for Windows (LevroidCast.exe)">
  </a>
  &nbsp;
  <a href="https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCastSetup.exe">
    <img src="docs/badges/btn-windows-setup.svg" height="62" alt="Download Windows Installer (LevroidCastSetup.exe)">
  </a>
</p>

<p align="center">
  <a href="https://github.com/thelevi34/levroid-cast/releases/latest">All Releases (v1.0.0)</a> ·
  <a href="#two-ways-to-connect-android">Wi-Fi vs USB</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#build-from-source">Build from Source</a> ·
  <a href="https://github.com/thelevi34/levser-cast">Looking for iPhone / AirPlay? Try LevserCast →</a>
</p>

---

## Two Ways to Connect Android (Both Built In!)

| Mode | Requirements on Android | Quality &amp; Audio | Control from PC |
| :--- | :--- | :---: | :---: |
| **1. Wi-Fi Cast (App / QR Code)** | Install [**`LevroidCast-Android.apk`**](https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCast-Android.apk) (no USB cable, no Developer Options!) | **1080p · 60 FPS** (H.264 GPU + Phone Audio) | View + Fullscreen |
| **2. USB &amp; Wireless ADB (Zero-App)** | **No app install needed** (just enable USB Debugging once) | **1080p / Native · 60–120 FPS** + Audio | **Full Mouse &amp; Keyboard** + 1-click **USB → Wi-Fi** |

---

## Screenshots

<p align="center">
  <img src="docs/screenshots/wifi-en.png" width="49%" alt="Levroid Cast Wi-Fi QR English">
  <img src="docs/screenshots/wifi-ar.png" width="49%" alt="Levroid Cast Wi-Fi QR Arabic RTL">
</p>

<p align="center">
  <img src="docs/screenshots/usb-en.png" width="49%" alt="Levroid Cast USB & Wireless ADB">
  <img src="docs/screenshots/setup-welcome.png" width="49%" alt="Levroid Cast Windows Setup Wizard">
</p>

---

## Quick Start

### Option A: Wi-Fi Cast (No Cable, No Developer Options)
1. Download and run [**`LevroidCast.exe`**](https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCast.exe) *(or install via [**`LevroidCastSetup.exe`**](https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCastSetup.exe))* on Windows 10/11.
2. Download and install [**`LevroidCast-Android.apk`**](https://github.com/thelevi34/levroid-cast/releases/download/v1.0.0/LevroidCast-Android.apk) on your Android 10–15 phone.
3. Make sure your phone and PC are on the **same Wi-Fi**.
4. Open **Levroid Cast** on Android → tap your PC name (auto-discovered!) or tap **Scan QR Code** → **Start Casting (1080p · 60 FPS)**!

### Option B: USB Cable or Wireless ADB (Zero App Install + Mouse &amp; Keyboard Control)
1. Open **Levroid Cast** on Windows and switch to the **USB &amp; Wireless ADB** tab.
2. Click **Download Engine (11 MB)** once (downloads official open-source `scrcpy` + Google `adb` automatically).
3. Plug in your Android phone via USB (with **USB Debugging** enabled) and click **Cast 60fps** — or click **→ Wi-Fi** to unplug the cable and stream wirelessly!

---

## Highlights

- **Ultra-Fast Native Rust Windows App** — tiny binary (`0.54 MB`), low RAM, native Win32/GDI+ high-DPI UI, Windows Media Foundation H.264 hardware decoding, and WASAPI 48 kHz stereo audio.
- **Native Kotlin Android App (`Android 10–15`)** — hardware `MediaCodec` H.264 1080p @ 60 FPS encoder, `AudioPlaybackCapture` internal game/media audio streaming, UDP LAN auto-discovery, and built-in QR scanner.
- **Full Bilingual UI** — 1-click **English** &amp; **العربية (Arabic RTL)** switch on Windows, Setup Wizard, and Android.
- **1-Click Windows Firewall Helper** — automatically detects if Windows Firewall blocks Wi-Fi discovery and adds the rule in 1 click.

---

## Build from Source

### Windows (`LevroidCast.exe` + `LevroidCastSetup.exe`)
Requires Windows 10/11 x64 and Rust (`x86_64-pc-windows-msvc`):
```powershell
.\build.ps1 -Test
```

### Android (`LevroidCast-Android.apk`)
Requires JDK 17 and Android SDK (API 35) — also built automatically in GitHub Actions:
```bash
cd android
gradle testDebugUnitTest assembleRelease
```

---

## License

Licensed under **Apache License 2.0** — see [LICENSE](LICENSE) and [NOTICE](NOTICE).
