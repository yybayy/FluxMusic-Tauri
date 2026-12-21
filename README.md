# FluxMusic (Tauri)

Unofficial desktop and mobile player for YouTube Music and SoundCloud.

**Based on [FluxTheDew/FluxMusic](https://github.com/FluxTheDew/FluxMusic).**
This repository is a Tauri 2 + Rust rewrite of that project. The original
project used Kotlin (Android) and a Java desktop app with NewPipeExtractor.
This version keeps the same web interface idea, but uses a Rust core,
mpv on desktop, and Media3 (ExoPlayer) on Android.

![Desktop](docs/screenshots/desktop-player.png)

## Features

Verified in the code in this repository:

- Tauri 2 + Rust core (`tauri-desktop/src/`), web UI in `tauri-desktop/web/`
- Windows desktop (NSIS setup) and Android (arm64 APK, Media3 playback)
- YouTube Music and SoundCloud in one UI, with a source switch
- Queue: play, pause, next/previous, seek, jump, repeat (off / one / all),
  shuffle upcoming, clear queue, save/restore queue on restart
- Autoplay / suggestions: automatic next tracks and suggestion chips
- Playback speed (0.5x to 2.0x), volume, sleep timer
- Library, likes, downloads, playlists (create, rename, delete, reorder)
- Account login for YouTube Music and SoundCloud (browser-based login flow,
  cookies kept on the device; on Windows the protected store uses DPAPI)
- Lyrics view, artist pages, search with filters, home feed
- Dynamic accent colour from the cover art (player accent mode)
- Last.fm scrobbling (optional, off unless connected)
- Local files scan, download folder selection
- Low-resource optimisations: hidden/minimized UI polling pauses,
  Windows WebView2 suspend + low-memory mode and process power throttling
  in the background, shared HTTP client, sparse network probing,
  mobile rendering without heavy blur effects
- Update check (manual install from GitHub Releases assets)
- Diagnostics logbook in the settings

Not claimed: ad blocking, DRM bypass, or premium features. Playback uses
public streams resolved by yt-dlp (desktop) / NewPipeExtractor (Android).

## Screenshots

| Home | Player |
| --- | --- |
| ![Home](docs/screenshots/desktop-home.png) | ![Player](docs/screenshots/desktop-player.png) |

| Video player | Playlist |
| --- | --- |
| ![Video player](docs/screenshots/desktop-video-player.png) | ![Playlist](docs/screenshots/desktop-playlist.png) |

| Lyrics | Discover |
| --- | --- |
| ![Lyrics](docs/screenshots/desktop-lyrics.png) | ![Discover](docs/screenshots/desktop-discover.png) |

## Android

[Download FluxMusic-android-v0.1.1.apk](../../releases/download/v0.1.1/FluxMusic-android-v0.1.1.apk)
for ARM64 devices running Android 7 or later. The [release page](../../releases/tag/v0.1.1)
includes the SHA-256 checksum.

**Upgrading from the GitHub v0.1.0 APK?** This build uses a debug signing key.
Android cannot install it over the previous release signed with a different key.
Back up your local data before uninstalling that version. Uninstalling clears app data.

Open the APK. If Android prompts you, allow your browser or file manager to
install unknown apps. You can revoke that permission after installation.

### Mobile features

- Switch between YouTube Music and SoundCloud. Search by song, artist or album.
- Browse an artist's top tracks and open albums without leaving the mini player.
- Follow synced lyrics when available or tap the cover to return to the full player.
- Choose a light or dark theme. The player gradient follows the cover colours.

| Home | Home in light mode |
| --- | --- |
| ![Home](docs/screenshots/01-ana-sayfa.jpg) | ![Home in light mode](docs/screenshots/10-ana-sayfa-acik.jpg) |

| Search | Artist | Album |
| --- | --- | --- |
| ![Search](docs/screenshots/02-kesfet.jpg) | ![Artist](docs/screenshots/04-sanatci.jpg) | ![Album](docs/screenshots/05-album.jpg) |

| Player | Synced lyrics | Player in light mode |
| --- | --- | --- |
| ![Player](docs/screenshots/06-oynatici.jpg) | ![Synced lyrics](docs/screenshots/07-sozler.jpg) | ![Player in light mode](docs/screenshots/11-oynatici-acik.jpg) |

| Settings | SoundCloud search |
| --- | --- |
| ![Settings](docs/screenshots/08-ayarlar.jpg) | ![SoundCloud search](docs/screenshots/09-soundcloud.jpg) |

### Known limitations

- Playback is not fully gapless. A track may show an HTTP error before playback starts.
- Settings may show v0.1.0 even though Android reports v0.1.1 (1001).
- Some player controls and lyrics have low contrast in light mode.
- SoundCloud search returned no results in our device test. SoundCloud playback
  and music video playback were not tested in this build.

## Install

### Windows

Download `FluxMusic_0.1.2_windows_x64-setup.exe` from the
[Windows v0.1.2 release](../../releases/tag/v0.1.2) and run the installer.
It bundles mpv and yt-dlp. WebView2 is required (already present on
most Windows 10/11 machines; the installer can fetch it).

### Android

See [Android](#android) for the APK, signing information and installation steps.

### Linux

Experimental. CI checks passed on 2026-12-13 (build, `cargo test`,
xvfb smoke start without crash), but audio playback and account
login were **not** tested on a real Linux desktop. Use at your own risk.

When published, Linux needs the system packages `mpv` and `yt-dlp`:

```sh
sudo apt install mpv yt-dlp
```

mpv is **not** embedded in the Linux bundles on purpose.

## Build from source

Requirements:

- Rust (stable) and Node.js 20+
- Windows: WebView2 runtime
- Android: JDK 17, Android SDK + NDK (`ANDROID_HOME`, `NDK_HOME`)
- Linux (Ubuntu 22.04): `libwebkit2gtk-4.1-dev libgtk-3-dev
  libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev libssl-dev
  pkg-config mpv yt-dlp`

```sh
cd tauri-desktop
npm install
npm run tauri dev        # development
npm run tauri build      # Windows NSIS installer
```

Android (signed release, keystore via environment — never commit it):

```sh
cd tauri-desktop
# FLUX_KEYSTORE, FLUX_KEYSTORE_PASS, FLUX_KEY_PASS, FLUX_KEY_ALIAS must be set
npx tauri android build --apk --target aarch64
```

Linux:

```sh
cd tauri-desktop
npx tauri build --bundles appimage,deb
```

## Legal notice

This is an unofficial client. It is not affiliated with, endorsed by, or
connected to YouTube, Google, or SoundCloud. It is for personal use only.
You are responsible for complying with the terms of service of those
services and with applicable law in your country. Do not use it to
circumvent paywalls, DRM, or advertising that the service requires.

## License and attribution

Original project: [FluxTheDew/FluxMusic](https://github.com/FluxTheDew/FluxMusic)
(no license file was present in the original repository at the time of
writing, so no license is asserted here for the original work — check the
original repo before redistributing its code).

This Tauri rewrite is provided as-is for personal use. If you fork it,
keep the attribution above and check the licenses of bundled components
(mpv, yt-dlp, fonts in `tauri-desktop/web/fonts/`, Media3, NewPipeExtractor).

Contributions: issues and pull requests are welcome. Keep secrets,
keystores, cookies, and session data out of commits (see `.gitignore`).
