// Pure helpers for the Vexel extension: what counts as a video stream, how good it is,
// and the vexel:// link that hands it to Vexel. No browser APIs here, so `node --test` can
// check them (see detect.test.mjs).

const HLS_TYPES = ['application/vnd.apple.mpegurl', 'application/x-mpegurl', 'audio/mpegurl', 'audio/x-mpegurl'];
const DASH_TYPES = ['application/dash+xml'];
/** Pieces of a stream (HLS/DASH segments, subtitles, keys), never a whole video. */
const SEGMENT_TYPES = ['video/mp2t', 'video/iso.segment', 'audio/mp2t', 'video/vnd.dlna.mpeg-tts'];
const SEGMENT_EXTS = ['ts', 'm4s', 'm4f', 'm4v-seg', 'cmfv', 'cmfa', 'aac', 'vtt', 'key', 'jpg', 'png', 'webp', 'js', 'css', 'json', 'html'];
const FILE_KINDS = { mp4: 'MP4', m4v: 'MP4', webm: 'WebM', mkv: 'MKV', mov: 'MOV', flv: 'FLV', ogv: 'OGG', avi: 'AVI' };
const OCTET = ['', 'application/octet-stream', 'binary/octet-stream'];

/** Lower-case extension of the URL's path ("" if none). */
export function extOf(url) {
  try {
    const m = new URL(url).pathname.match(/\.([a-z0-9]{2,5})$/i);
    return m ? m[1].toLowerCase() : '';
  } catch {
    return '';
  }
}

/** "HLS", "DASH", "MP4", … for a response that is a playable video, else null. */
export function classify(url, contentType) {
  const type = (contentType || '').split(';')[0].trim().toLowerCase();
  const ext = extOf(url);
  if (!/^https?:/i.test(url) || SEGMENT_TYPES.includes(type)) return null;
  if (HLS_TYPES.includes(type) || ext === 'm3u8') return 'HLS';
  if (DASH_TYPES.includes(type) || ext === 'mpd') return 'DASH';
  if (SEGMENT_EXTS.includes(ext)) return null;
  if (type.startsWith('video/')) return FILE_KINDS[ext] || type.slice(6).replace(/^x-/, '').toUpperCase();
  if (FILE_KINDS[ext] && OCTET.includes(type)) return FILE_KINDS[ext];
  return null;
}

// ─── Subtitles: sites serve them as separate files beside the video ───

const SUB_TYPES = { 'text/vtt': 'VTT', 'application/x-subrip': 'SRT', 'text/x-ssa': 'ASS', 'text/x-ass': 'ASS' };
const SUB_EXTS = { vtt: 'VTT', srt: 'SRT', ass: 'ASS', ssa: 'ASS' };
/** WebVTT is also used for seek-bar thumbnail sprites and chapters: not subtitles. */
const NOT_SUBS = /thumb|sprite|storyboard|preview|chapter/i;

/** "VTT", "SRT" or "ASS" for a subtitle file, else null. */
export function classifySub(url, contentType) {
  const type = (contentType || '').split(';')[0].trim().toLowerCase();
  if (!/^https?:/i.test(url) || NOT_SUBS.test(fileName(url))) return null;
  return SUB_EXTS[extOf(url)] || SUB_TYPES[type] || null;
}

const LANG_NAMES = {
  en: ['english', 'eng'], ja: ['japanese', 'jpn', 'jap'], es: ['spanish', 'español', 'espanol', 'spa'], pt: ['portuguese', 'português', 'por'],
  fr: ['french', 'français', 'fre', 'fra'], de: ['german', 'deutsch', 'ger', 'deu'], it: ['italian', 'italiano', 'ita'], ru: ['russian', 'rus'],
  ar: ['arabic', 'ara'], id: ['indonesian', 'indonesia', 'ind'], th: ['thai', 'tha'], vi: ['vietnamese', 'vie'], zh: ['chinese', 'chi', 'zho'],
  ko: ['korean', 'kor'], tr: ['turkish', 'tur'], pl: ['polish', 'pol'], hi: ['hindi', 'hin'], ms: ['malay', 'msa', 'may'],
};
const LABELS = { en: 'English', ja: 'Japanese', es: 'Spanish', pt: 'Portuguese', fr: 'French', de: 'German', it: 'Italian', ru: 'Russian', ar: 'Arabic', id: 'Indonesian', th: 'Thai', vi: 'Vietnamese', zh: 'Chinese', ko: 'Korean', tr: 'Turkish', pl: 'Polish', hi: 'Hindi', ms: 'Malay' };

/** A language code from a label ("English", "Español (Latino)") or a file name ("eng-2.vtt"). */
export function guessLang(text) {
  const words = (text || '').toLowerCase().split(/[^a-zà-ÿ]+/).filter(Boolean);
  for (const [code, names] of Object.entries(LANG_NAMES)) if (words.some((w) => names.includes(w) || w === code)) return code;
  return '';
}

/** Fills in a subtitle's language and label from whatever we know. */
export function describeSub(s) {
  const lang = (s.lang || '').toLowerCase().split('-')[0] || guessLang(s.label) || guessLang(fileName(s.url));
  const label = (s.label || '').trim() || LABELS[lang] || fileName(s.url);
  return { url: s.url, lang, label, default: !!s.default };
}

/** Page tracks (with labels) plus the files we saw load, once each. What the player loaded
 *  is what it was showing, unless the page told us which one that is. */
export function mergeSubs(fromPage, caught) {
  const out = [];
  const seen = new Set();
  for (const s of [...(fromPage || []), ...(caught || []).map((c) => ({ url: c.url, label: '', lang: '', caught: true }))]) {
    const k = keyOf(s.url);
    if (seen.has(k)) {
      if (s.caught) out.find((o) => keyOf(o.url) === k).caught = true;
      continue;
    }
    seen.add(k);
    out.push({ ...s });
  }
  if (!out.some((s) => s.default)) {
    const loaded = out.find((s) => s.caught);
    if (loaded) loaded.default = true;
  }
  return out.slice(0, 30).map(describeSub);
}

/** Players fetch segments as seg-1.mp4, seg-2.mp4, …: same shape once numbers are blanked. */
export function shapeOf(url) {
  try {
    const u = new URL(url);
    return (u.host + u.pathname).replace(/\d+/g, '#');
  } catch {
    return url;
  }
}

/** host + path: the same playlist whatever its token. */
export function keyOf(url) {
  try {
    const u = new URL(url);
    return u.host + u.pathname;
  } catch {
    return url;
  }
}

/** The playlists an HLS master lists: its quality levels, and separate audio tracks. */
export function playlistRefs(text, base) {
  const abs = (u) => {
    try {
      return keyOf(new URL(u.trim(), base).href);
    } catch {
      return null;
    }
  };
  const variants = [];
  const audio = [];
  const lines = text.split(/\r?\n/);
  lines.forEach((line, i) => {
    if (line.startsWith('#EXT-X-STREAM-INF')) {
      const next = lines.slice(i + 1).find((l) => l.trim() && !l.startsWith('#'));
      if (next) variants.push(abs(next));
    } else if (line.startsWith('#EXT-X-MEDIA:')) {
      const uri = /URI="([^"]+)"/.exec(line);
      if (uri && /TYPE=AUDIO/.test(line)) audio.push(abs(uri[1]));
      else if (uri) variants.push(abs(uri[1]));
    }
  });
  return { variants: variants.filter(Boolean), audio: audio.filter(Boolean) };
}

/** Names a master playlist usually has, next to its quality levels. */
export const MASTER_NAMES = ['master.m3u8', 'playlist.m3u8', 'index.m3u8', 'main.m3u8'];

// ─── What a stream is: resolution, length, codecs, languages ───

const VCODECS = [[/^(avc1|avc3)/, 'H.264'], [/^(hvc1|hev1|dvh1|dvhe)/, 'HEVC'], [/^av01/, 'AV1'], [/^vp0?9/, 'VP9'], [/^vp0?8/, 'VP8']];
const ACODECS = [[/^(mp4a\.6b|mp4a\.69|mp3)/, 'MP3'], [/^mp4a/, 'AAC'], [/^ac-3/, 'AC-3'], [/^ec-3/, 'E-AC-3'], [/^opus/, 'Opus'], [/^(flac|flac)/, 'FLAC']];
const codecName = (list, c) => list.find(([re]) => re.test(c.trim().toLowerCase()))?.[1];

/** "avc1.4d401f,mp4a.40.2" → { video: 'H.264', audio: 'AAC' }. */
export function codecNames(codecs) {
  const parts = (codecs || '').split(',');
  return { video: parts.map((c) => codecName(VCODECS, c)).find(Boolean) || '', audio: parts.map((c) => codecName(ACODECS, c)).find(Boolean) || '' };
}

/** An HLS tag's attributes (values may be quoted and contain commas). */
function hlsAttrs(line) {
  const out = {};
  for (const m of line.slice(line.indexOf(':') + 1).matchAll(/([A-Z0-9-]+)=("[^"]*"|[^,]*)/g)) out[m[1]] = m[2].replace(/^"|"$/g, '');
  return out;
}

/** Fills in the best quality's facts and the list of qualities. */
function summarize(out, streams) {
  streams.sort((x, y) => y.h - x.h || y.bw - x.bw);
  const seen = new Set();
  out.qualities = streams.filter((q) => q.h && !seen.has(q.h) && seen.add(q.h)).map((q) => ({ h: q.h, bw: q.bw }));
  const top = streams[0];
  if (!top) return;
  if (top.h) Object.assign(out, { quality: top.h + 'p', width: top.w, height: top.h });
  const c = codecNames(top.codecs);
  if (c.video) out.vcodec = c.video;
  if (c.audio) out.acodec = c.audio;
  if (top.fps) out.fps = Math.round(top.fps * 100) / 100;
  if (top.bw) out.bitrate = top.bw;
  if (streams.some((q) => q.hdr)) out.hdr = true;
}

/** What a playlist says about itself: qualities, codecs, languages, length, live, DRM. */
export function inspectPlaylist(kind, text) {
  const out = {};
  if (kind === 'HLS') {
    if (!text.startsWith('#EXTM3U')) return out;
    if (text.includes('#EXT-X-STREAM-INF')) {
      out.master = true;
      const lines = text.split(/\r?\n/);
      const streams = [];
      const audios = [];
      const subtitles = [];
      for (const line of lines) {
        if (line.startsWith('#EXT-X-STREAM-INF')) {
          const a = hlsAttrs(line);
          const [w, h] = (a.RESOLUTION || '').split('x').map(Number);
          streams.push({ w: w || 0, h: h || 0, bw: +a['AVERAGE-BANDWIDTH'] || +a.BANDWIDTH || 0, fps: +a['FRAME-RATE'] || 0, codecs: a.CODECS || '', hdr: /^(PQ|HLG)$/.test(a['VIDEO-RANGE'] || '') });
        } else if (line.startsWith('#EXT-X-MEDIA:')) {
          const a = hlsAttrs(line);
          const track = { name: a.NAME || a.LANGUAGE || '', lang: a.LANGUAGE || '' };
          if (a.TYPE === 'AUDIO' && !audios.some((t) => t.name === track.name)) audios.push(track);
          if (a.TYPE === 'SUBTITLES' && !subtitles.some((t) => t.name === track.name)) subtitles.push(track);
        }
      }
      out.variants = streams.length;
      summarize(out, streams);
      if (audios.length) out.audios = audios;
      if (subtitles.length) out.subtitles = subtitles;
    } else if (text.includes('#EXTINF')) {
      out.variant = true;
      out.live = !text.includes('#EXT-X-ENDLIST');
      if (!out.live) out.duration = [...text.matchAll(/#EXTINF:([\d.]+)/g)].reduce((s, m) => s + +m[1], 0);
    }
    // AES-128 is plain encryption that Vexel handles; these are DRM systems it can't.
    out.drm = /METHOD=SAMPLE-AES-CTR|KEYFORMAT="(com\.widevine|com\.microsoft\.playready|com\.apple\.streamingkeydelivery|urn:uuid)|URI="skd:/i.test(text);
  } else if (kind === 'DASH') {
    if (!/<MPD[\s>]/.test(text)) return out;
    out.master = true;
    out.live = /type="dynamic"/.test(text);
    const d = text.match(/mediaPresentationDuration="PT(?:(\d+)H)?(?:(\d+)M)?(?:([\d.]+)S)?"/);
    if (d) out.duration = (+d[1] || 0) * 3600 + (+d[2] || 0) * 60 + (+d[3] || 0);
    const attr = (tag, name) => (new RegExp(`\\s${name}="([^"]*)"`).exec(tag) || [])[1] || '';
    const streams = [];
    const audios = [];
    let acodecs = '';
    for (const set of text.matchAll(/<AdaptationSet\b([^>]*)>([\s\S]*?)<\/AdaptationSet>/g)) {
      const head = set[1];
      const reps = [...set[2].matchAll(/<Representation\b([^>]*)>/g)].map((r) => r[1]);
      const type = attr(head, 'contentType') || attr(head, 'mimeType') || (reps[0] && attr(reps[0], 'mimeType')) || '';
      if (/video/.test(type)) {
        for (const r of reps) {
          const fr = (attr(r, 'frameRate') || attr(head, 'frameRate')).split('/');
          streams.push({ w: +attr(r, 'width') || 0, h: +attr(r, 'height') || 0, bw: +attr(r, 'bandwidth') || 0, fps: fr[1] ? fr[0] / fr[1] : +fr[0] || 0, codecs: attr(r, 'codecs') || attr(head, 'codecs') });
        }
      } else if (/audio/.test(type)) {
        const lang = attr(head, 'lang');
        const name = attr(head, 'label') || lang;
        if (name && !audios.some((t) => t.name === name)) audios.push({ name, lang });
        acodecs ||= attr(head, 'codecs') || (reps[0] && attr(reps[0], 'codecs')) || '';
      }
    }
    out.variants = streams.length;
    summarize(out, streams);
    if (!out.acodec && acodecs) out.acodec = codecNames(acodecs).audio || undefined;
    if (out.acodec === undefined) delete out.acodec;
    if (audios.length) out.audios = audios;
    out.drm = /<ContentProtection/i.test(text);
  }
  return out;
}

// ─── MP4 / MOV files: the moov box holds length, size and codecs ───

/** The boxes in `bytes` between `start` and `end`: [{ type, at, size, body }], where `body`
 *  is where the content starts. `at` + `size` may run past the bytes we have. */
export function mp4Boxes(bytes, start = 0, end = bytes.length, base = 0) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const out = [];
  let p = start;
  while (p + 8 <= end) {
    let size = v.getUint32(p);
    const type = String.fromCharCode(bytes[p + 4], bytes[p + 5], bytes[p + 6], bytes[p + 7]);
    let head = 8;
    if (size === 1) {
      if (p + 16 > end) break;
      size = Number(v.getBigUint64(p + 8));
      head = 16;
    } else if (size === 0) {
      size = end - p;
    }
    if (size < head || !/^[\x20-\x7e]{4}$/.test(type)) break;
    out.push({ type, at: base + p, size, body: p + head, end: p + size });
    p += size;
  }
  return out;
}

const VFOURCC = { avc1: 'H.264', avc3: 'H.264', hvc1: 'HEVC', hev1: 'HEVC', dvh1: 'HEVC', av01: 'AV1', vp09: 'VP9', mp4v: 'MPEG-4' };
const AFOURCC = { mp4a: 'AAC', 'ac-3': 'AC-3', 'ec-3': 'E-AC-3', Opus: 'Opus', fLaC: 'FLAC', '.mp3': 'MP3' };

/** Length, resolution and codecs from a complete moov box (`bytes[from..to]`). */
export function parseMoov(bytes, from, to) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const child = (box, type) => mp4Boxes(bytes, box.body, box.end).find((b) => b.type === type);
  const moov = { body: from, end: to };
  const out = {};
  const mvhd = child(moov, 'mvhd');
  if (mvhd) {
    const ver = bytes[mvhd.body];
    const scale = v.getUint32(mvhd.body + (ver ? 20 : 12));
    const dur = ver ? Number(v.getBigUint64(mvhd.body + 24)) : v.getUint32(mvhd.body + 16);
    if (scale) out.duration = dur / scale;
  }
  for (const trak of mp4Boxes(bytes, from, to).filter((b) => b.type === 'trak')) {
    const mdia = child(trak, 'mdia');
    const hdlr = mdia && child(mdia, 'hdlr');
    const handler = hdlr ? String.fromCharCode(...bytes.slice(hdlr.body + 8, hdlr.body + 12)) : '';
    const stbl = mdia && child(mdia, 'minf') && child(child(mdia, 'minf'), 'stbl');
    const stsd = stbl && child(stbl, 'stsd');
    const fourcc = stsd ? String.fromCharCode(...bytes.slice(stsd.body + 12, stsd.body + 16)) : '';
    if (fourcc === 'encv' || fourcc === 'enca') out.drm = true;
    if (handler === 'vide' && !out.height) {
      const tkhd = child(trak, 'tkhd');
      if (tkhd) {
        const at = tkhd.body + (bytes[tkhd.body] ? 88 : 76);
        out.width = Math.round(v.getUint32(at) / 65536);
        out.height = Math.round(v.getUint32(at + 4) / 65536);
      }
      if (VFOURCC[fourcc]) out.vcodec = VFOURCC[fourcc];
    } else if (handler === 'soun' && !out.acodec && AFOURCC[fourcc]) {
      out.acodec = AFOURCC[fourcc];
    }
  }
  if (out.height) out.quality = out.height + 'p';
  return out;
}

/** Higher = more likely the episode itself. */
export function rank(item) {
  if (item.drm) return -100;
  if (item.audio) return 20;
  if (item.kind === 'HLS') return item.master ? 100 : item.variant ? 40 : 80;
  if (item.kind === 'DASH') return 90;
  // A whole file: short ones are usually ads or previews.
  if (item.size && item.size < 3e6) return 10;
  return 60 + Math.min(20, (item.size || 0) / 1e8);
}

/** Worth showing up front (and counting on the toolbar badge). */
export function isMain(item) {
  return rank(item) >= 50;
}

export function sorted(items) {
  return [...(items || [])].sort((a, b) => rank(b) - rank(a) || a.seen - b.seen);
}

/** vexel://play?url=…: Vexel reads it with `parse_vexel_link`. Spaces must be %20, not +. */
export function vexelLink({ url, referer, origin, ua, title, start, subs }) {
  const parts = [['url', url], ['referer', referer], ['origin', origin], ['ua', ua], ['title', title], ['start', start > 5 ? start.toFixed(1) : '']];
  // Each subtitle as lang|label|default|url (the URL last: it may contain |).
  const clean = (v) => String(v || '').replace(/\|/g, ' ');
  for (const s of subs || []) parts.push(['sub', `${clean(s.lang)}|${clean(s.label)}|${s.default ? 1 : 0}|${s.url}`]);
  const query = parts
    .filter(([, v]) => v)
    .map(([k, v]) => `${k}=${encodeURIComponent(v)}`)
    .join('&');
  return `vexel://play?${query}`;
}

/** The file part of a URL, for display ("master.m3u8"). */
export function fileName(url) {
  try {
    const u = new URL(url);
    const last = decodeURIComponent(u.pathname.split('/').filter(Boolean).pop() || '');
    return last || u.host;
  } catch {
    return url;
  }
}

export function hostOf(url) {
  try {
    return new URL(url).host;
  } catch {
    return '';
  }
}

export function formatSize(bytes) {
  if (!bytes) return '';
  if (bytes >= 1e9) return (bytes / 1e9).toFixed(1) + ' GB';
  if (bytes >= 1e6) return Math.round(bytes / 1e6) + ' MB';
  return Math.max(1, Math.round(bytes / 1e3)) + ' KB';
}

/** 1420.5 → "23:40", 4000 → "1:06:40". */
export function formatDuration(s) {
  if (!s) return '';
  s = Math.round(s);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
}

export function formatBitrate(bps) {
  if (!bps) return '';
  return bps >= 1e6 ? `${(bps / 1e6).toFixed(1)} Mb/s` : `${Math.round(bps / 1e3)} kb/s`;
}

/** "1080p", with 4K / 1440p names for the big ones. */
export function resolutionName(h) {
  if (!h) return '';
  if (h >= 2000) return '4K';
  return h + 'p';
}
