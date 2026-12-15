# Vexel browser extension

Plays the video on a web page in Vexel instead of the browser, the way "open in VLC" tools work,
but it finds the stream for you.

- Watches what the page's player loads and lists the real streams: **HLS** (`.m3u8`), **DASH**
  (`.mpd`) and whole files (MP4, WebM, MKV…). The full stream is listed first, with its best quality
  and length; single qualities, short clips (usually ads) and stream segments are kept out of the way.
- Each one shows what you'd get: resolution, length, size, codecs, frame rate, HDR, bitrate, audio
  languages and subtitles (hover for the quality ladder). For MP4/MOV files that's read from the file's
  header with a small range request (about 1 MB), never the whole video.
- **Play** hands the stream to Vexel with the same `Referer`, `Origin` and `User-Agent` the page used,
  so hosts that only serve their own player still serve it. Vexel remembers them, so the episode
  also plays again from Continue Watching.
- The browser's video pauses, and Vexel starts from the same moment.
- **Subtitles** come along: the files the player loaded plus every track it offers (JW Player, video.js, `<track>`), named by language. Vexel shows your preferred subtitle language, else the one the page was showing.
- **Open this page in Vexel** sends the page itself, for sites yt-dlp knows (YouTube, Twitch…).
- Right-click a video, a link or the page for **Play in Vexel** too.

DRM-protected streams (Widevine, PlayReady, FairPlay: Netflix, Crunchyroll, Disney+…) are marked
as such. Vexel can't play those, and the extension doesn't try to get around it.

## Install

1. Run Vexel once. It registers `vexel://` links for your Windows account (no admin needed); run it
   again from its new spot if you ever move it.
2. In Chrome open `chrome://extensions` (Edge: `edge://extensions`), switch on **Developer mode**,
   click **Load unpacked** and pick this `extension` folder.
3. Pin it, start a video, click the Vexel icon. The first time, the browser asks to open Vexel:
   tick **Always allow** so it won't ask again.

## How it fits together

The extension opens `vexel://play?url=…&referer=…&origin=…&ua=…&title=…&start=…`. Windows starts
Vexel with it (or a running Vexel takes it over), and Vexel only accepts network streams from these
links (`http(s)`, `rtmp(s)`, `rtsp(s)`, `srt`), never local files.

Tests: `node --test extension/detect.test.mjs`
