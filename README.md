# Vexel

**A media player from the future.** Vexel puts mpv's engine (every format, hardware decoding, great picture quality) under a frameless, glassy interface with floating controls that get out of your way while you watch.

![Library](docs/screenshots/library.png)

## Features

### Library
- **Continue Watching** with "where you stopped" snapshots, recently played, and a thumbnail grid of your media folders that keeps itself up to date.
- Resumes where you left off ("Start over" is one click away) and remembers your subtitle / audio track and sync choices **per file**.
- **Up next**: when an episode ends, the next file in the folder counts down and plays (natural order, so `Ep 2` comes before `Ep 10`).

### Player
- **Seek previews**: thumbnail cards while you hover the timeline, plus chapter markers and a **Chapters** panel.
- **Subtitle & audio studio**: pick tracks, load subtitle files (or just drop them on the video), fix sync, choose a style preset and size, plus night mode (quieter explosions, louder dialogue) and a stereo downmix.
- **Playback tools**: speed from 0.25× to 4× with voice pitch correction, **hold on the video for 2×**, A-B loop, repeat, frame-by-frame stepping, and full-resolution **screenshots** (with or without subtitles).
- **Streams**: paste a link anywhere (**Ctrl+V**) or press **Ctrl+U**. Direct links (MP4, HLS `.m3u8`, DASH `.mpd`, `rtmp://`, `rtsp://`, `srt://`) play as they are; YouTube, Twitch and 1,000+ other sites play through [yt-dlp](https://github.com/yt-dlp/yt-dlp/releases/latest) when it's next to `vexel.exe` or installed (`winget install yt-dlp`).
- **Browser extension** for Chrome, Edge, Brave and other Chromium browsers: play the video on a web page in Vexel. See [Browser extension](#browser-extension) below.
- **Updates itself**: when a new version is out, a green button appears in the top bar. It shows what's new, downloads and checks the update, and restarts Vexel on the same video at the same moment. Turn the check off in Settings → About.
- Keyboard-first, with mouse gestures (wheel for volume, Ctrl+wheel for speed, Shift+wheel to seek). Press **Ctrl+,** and open Shortcuts for the full list.

### Settings
- **Video decoder:** automatic, a specific GPU API (Direct3D 11, DXVA2, Vulkan, NVDEC) or **CPU software decoding**, with a live readout of what's in use.
- Scaling quality, debanding, **audio output device**, exclusive mode, volume boost limit, preferred audio / subtitle languages, screenshot folder and format, and more.
- One window (files opened from Explorer play in the running Vexel), remembered window position, and the screen stays awake while you watch.

## Browser extension

Watching something in the browser? The Vexel extension finds the video a page is playing and opens it in Vexel with one click, like "open in VLC", except you don't have to dig the link out yourself.

<img src="docs/screenshots/extension.png" alt="The Vexel extension listing the videos on a page" width="400">

- Lists the real video streams on the page (HLS, DASH, MP4…) with **resolution, length, codecs, audio languages and subtitles**. Ads, single quality levels and stream fragments are tucked away.
- **Play** opens it in Vexel with sound, all audio tracks (switch between, say, Japanese and English) and the page's **subtitles**. The browser's video pauses and Vexel starts from the same moment.
- Works with sites that only serve their own player: Vexel asks for the video the way the page did.
- **Open this page in Vexel** sends the page itself, for YouTube, Twitch and other sites [yt-dlp](https://github.com/yt-dlp/yt-dlp/releases/latest) supports. You can also right-click a video or a link and pick **Play in Vexel**.
- DRM-protected services (Netflix, Disney+, Crunchyroll…) are marked as such: Vexel can't play those.

### Install it

The extension isn't in the Chrome Web Store; you load it from this repository's `extension` folder:

1. **Run Vexel once.** This lets your browser hand videos to it (it registers `vexel://` links for your Windows account; no admin needed). If you move Vexel to another folder later, run it once from there.
2. Get the `extension` folder: download this repository (**Code → Download ZIP**) and unzip it, or `git clone` it. Keep the folder somewhere permanent; the browser loads it from there.
3. Open your browser's extensions page:

   | Browser | Address |
   | --- | --- |
   | Chrome | `chrome://extensions` |
   | Edge | `edge://extensions` |
   | Brave | `brave://extensions` |
   | Opera | `opera://extensions` |
   | Vivaldi | `vivaldi://extensions` |

4. Turn on **Developer mode** (top right in Chrome and Brave; in the left sidebar in Edge).
5. Click **Load unpacked** and select the `extension` folder.
6. Pin the Vexel icon to the toolbar (puzzle-piece menu → pin).

To use it, start the video on a page, click the Vexel icon and press **Play**. The first time, the browser asks to open Vexel: tick **Always allow** so it won't ask again.

**Updating:** replace the `extension` folder with the new one, then press the reload button (↻) on the Vexel card in the extensions page.

More details in [extension/README.md](extension/README.md).

## Screenshots

| Chapters | Playback tools |
| --- | --- |
| ![Chapters](docs/screenshots/chapters.png) | ![Playback tools](docs/screenshots/playback.png) |

| Up next | Settings |
| --- | --- |
| ![Up next](docs/screenshots/up-next.png) | ![Settings](docs/screenshots/settings.png) |

## Building

Vexel is Rust + [egui](https://github.com/emilk/egui) and loads **libmpv** at runtime.

1. Install [Rust](https://rustup.rs/) (stable, MSVC toolchain).
2. Download a 64-bit libmpv build, e.g. `mpv-dev-x86_64-….7z` from [mpv-winbuild](https://github.com/zhongfly/mpv-winbuild/releases), and put **`libmpv-2.dll`** in `vendor/libmpv/`.
3. Build:

```bash
cargo build --release
```

The build copies `libmpv-2.dll` next to `target/release/vexel.exe`. Keep the two files together when you move Vexel somewhere else.

Vexel needs libmpv client API 2.x and Windows 10 or 11 (x64).

## Where things are stored

- Library, history and settings: `%APPDATA%\Vexel\library.json`
- Thumbnails and snapshots: `%LOCALAPPDATA%\Vexel\thumbs`
- Screenshots: `Pictures\Vexel` (configurable)
- Updates: downloaded to `%APPDATA%\Vexel\update` and removed once installed. The update check asks GitHub for the latest release and sends nothing but the version you have.
- The `vexel://` link registration (for the browser extension): `HKEY_CURRENT_USER\Software\Classes\vexel`. Delete this key to remove it.

## License

[GPL-2.0-or-later](LICENSE). Vexel uses [mpv](https://mpv.io/) (libmpv) and [FFmpeg](https://ffmpeg.org/); the mpv client headers in `vendor/libmpv/include` are ISC-licensed by the mpv developers.
