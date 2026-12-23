# FluxMusic (Tauri)

[Türkçe](README.tr.md) · [Windows and Android downloads](https://github.com/yybayy/FluxMusic-Tauri/releases/tag/v0.1.2)

FluxMusic is an unofficial YouTube Music and SoundCloud player based on
[FluxTheDew/FluxMusic](https://github.com/FluxTheDew/FluxMusic). This rewrite uses
Tauri 2 and Rust, with mpv on desktop and Media3 (ExoPlayer) on Android.

## Install v0.1.2

**Windows x64** requires Microsoft Edge WebView2. Run the
[installer](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic_0.1.2_windows_x64-setup.exe)
or extract the **entire** [portable ZIP](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic_0.1.2_windows_x64-portable.zip)
and start `FluxMusic.exe`. Keep mpv and yt-dlp alongside the app as packaged.
Compare the download's SHA-256 with [checksums.txt](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/checksums.txt).

**Android 7.0+ (ARM64)** · Download the [APK](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic-android-v0.1.2.apk)
and compare its [SHA-256](https://github.com/yybayy/FluxMusic-Tauri/releases/download/v0.1.2/FluxMusic-android-v0.1.2.apk.sha256).
Open the APK and, if prompted, allow installation from that browser or file manager.
You can revoke the permission afterwards.

The APK (1002) uses the same debug signing certificate as v0.1.1.
The v0.1.0 signature differs. Back up local data before uninstalling v0.1.0
because removal clears app data. Installation on a device was untested for v0.1.2.

**Updates are manual.** Check [GitHub Releases](https://github.com/yybayy/FluxMusic-Tauri/releases) and install the
desired package. The in-app check reports “güncel” without querying GitHub.
Linux is experimental and has no v0.1.2 package. The Linux headless CI test failed.

## Listening

Switch sources to search for tracks, artists and albums. Manage playlists,
likes and downloads, reorder the queue, shuffle upcoming tracks or set a sleep
timer. Desktop also supports scanning local music folders. Android uses a
mini player and a full player with light and dark themes.

Availability varies by provider, region and account. Streams can expire or
return HTTP 403. Transitions may have gaps. Android video playback was untested on v0.1.2.
SoundCloud search returned no results in an earlier Android test.
FluxMusic has no Last.fm scrobbling integration.

[Desktop player](docs/screenshots/desktop-player.png) · [Android player](docs/screenshots/06-oynatici.jpg)
(earlier builds)

## Development branch

The following changes are in `masaustu-iyilestirme` and are absent from the
published v0.1.2 packages, even where the version label matches.

- **Windows** · Toggle full screen or the always-on-top mini player. Esc returns
  to the previous view. Closing exits by default. Enable background playback in
  Settings → Playback and use “Tamamen çık” in the tray to quit.
- **Desktop** · Resize or collapse the sidebar. Ctrl+K focuses search. Ctrl+P
  finds tracks, artists, playlists and commands. Type `>` for commands only.
  Hover over the seek bar to preview a time. Playback settings show available
  codec, bitrate and sample rate data. Audio crossfade defaults to off and
  offers 4, 8 or 12 seconds when the next track is ready.
- **Lyrics and history** · Word highlighting requires source timestamps.
  Otherwise synced lines remain available where supplied. Daily, weekly,
  monthly and yearly rankings use up to 2,000 local history records.
  Hide a track or artist from recommendations and undo it in Playback settings
  without changing the library or provider account.

## Privacy

**Windows v0.1.2** can detect a browser session automatically in the default
profile and share track details with a running Discord client. A custom
`--data` directory disables automatic browser detection only.

**Desktop development builds** default to both options off under Settings →
Privacy. If allowed, browser detection can read YouTube session cookies on
later launches, validate them with Google and save the session. Revoking
permission leaves an existing login active. Discord can show a generic
listening status or share track, artist, artwork, timing and a link.

History, preferences and saved sessions use local storage. Searches and
playback contact external services. With Ctrl+P, queries of two or more
characters can reach the selected provider. Use `>` for local commands.
Keep account data, logs and unredacted screenshots private.

## Build from source

Use stable Rust and Node.js 20+. On Windows install the MSVC C++ build tools
and WebView2. Supply `mpv/mpv.exe`, `mpv/vulkan-1.dll` and `yt-dlp.exe` under
`tauri-desktop/` as listed in [the Windows configuration](tauri-desktop/tauri.windows.conf.json).
These binaries are outside Git.

```sh
cd tauri-desktop
npm ci
npm run dev
# Windows NSIS
npm run build
```

For Android, use JDK 21, Android SDK 37, the NDK, `ANDROID_HOME` and `NDK_HOME`.
From `tauri-desktop/` run the following commands.

```sh
rustup target add aarch64-linux-android
npm run tauri -- android build --debug --target aarch64
```

The Android config defaults to 0.1.1. The published build used a separate
version override. Configure release signing explicitly before distribution.
Gradle falls back to debug signing if the release keystore is missing.

For Linux, see the [CI dependencies and build steps](.github/workflows/build-linux.yml).
Install system mpv and yt-dlp.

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
