// Vexel extension, background worker: watches the requests each tab makes, keeps a list of
// the video streams it loads (with the headers it asked for them with), and hands one to
// Vexel through a vexel:// link when asked.

import { MASTER_NAMES, classify, classifySub, mergeSubs, mp4Boxes, parseMoov, inspectPlaylist, isMain, keyOf, playlistRefs, shapeOf, sorted, vexelLink } from './detect.js';

const WATCH = { urls: ['<all_urls>'], types: ['media', 'xmlhttprequest', 'object', 'other'] };
const MAX_ITEMS = 40;

/** tabId → { items: [...] }. Mirrored to storage.session, as Chrome stops idle workers. */
const tabs = new Map();
/** tabId → how many of its responses we've seen (the popup shows it when nothing's found). */
const watched = new Map();
/** requestId → the request headers a host may check (Referer, Origin, User-Agent). */
const asked = new Map();

const ready = chrome.storage.session.get(null).then((all) => {
  for (const [k, v] of Object.entries(all)) if (k.startsWith('tab:')) tabs.set(+k.slice(4), v);
});

function save(tabId) {
  const t = tabs.get(tabId);
  if (t) chrome.storage.session.set({ ['tab:' + tabId]: t });
  else chrome.storage.session.remove('tab:' + tabId);
  const n = t ? t.items.filter(isMain).length : 0;
  chrome.action.setBadgeText({ tabId, text: n ? String(n) : '' }).catch(() => {});
}

// A new page in the tab: start a fresh list.
chrome.webRequest.onBeforeRequest.addListener(
  async (d) => {
    if (d.tabId < 0 || d.documentLifecycle === 'prerender') return;
    watched.delete(d.tabId);
    await ready;
    if (tabs.delete(d.tabId)) save(d.tabId);
  },
  { urls: ['<all_urls>'], types: ['main_frame'] },
);

// The web tab you were last on: browsers whose popup is its own window (Maxthon, …) don't
// always say which tab the popup was opened over.
function remember(tab) {
  if (tab?.id >= 0 && /^https?:/i.test(tab.url || '')) chrome.storage.session.set({ lastTab: tab.id }).catch(() => {});
}
chrome.tabs.onActivated.addListener(({ tabId }) => chrome.tabs.get(tabId).then(remember, () => {}));
chrome.tabs.onUpdated.addListener((_id, change, tab) => {
  if (tab.active && (change.url || change.status === 'complete')) remember(tab);
});
chrome.windows.onFocusChanged.addListener((windowId) => {
  if (windowId >= 0) chrome.tabs.query({ active: true, windowId }).then((t) => remember(t[0]), () => {});
});

chrome.tabs.onRemoved.addListener(async (tabId) => {
  await ready;
  tabs.delete(tabId);
  chrome.storage.session.remove('tab:' + tabId);
});

chrome.webRequest.onSendHeaders.addListener(
  (d) => {
    if (d.tabId < 0) return;
    const h = {};
    for (const { name, value } of d.requestHeaders || []) {
      const n = name.toLowerCase();
      if (n === 'referer' || n === 'origin' || n === 'user-agent') h[n] = value;
    }
    asked.set(d.requestId, h);
    if (asked.size > 3000) asked.delete(asked.keys().next().value);
  },
  WATCH,
  ['requestHeaders', 'extraHeaders'],
);

// onResponseStarted rather than onHeadersReceived: it also fires for answers from the
// browser cache (a reloaded page gets its playlist from there).
chrome.webRequest.onResponseStarted.addListener((d) => {
  if (d.tabId >= 0) watched.set(d.tabId, (watched.get(d.tabId) || 0) + 1);
  void seen(d);
}, WATCH, ['responseHeaders']);
chrome.webRequest.onErrorOccurred.addListener((d) => asked.delete(d.requestId), WATCH);

async function seen(d) {
  const redirect = d.statusCode >= 300 && d.statusCode < 400 && d.statusCode !== 304;
  if (redirect) return; // the next hop reports in again
  const h = asked.get(d.requestId) || {};
  asked.delete(d.requestId);
  if (d.tabId < 0 || d.statusCode >= 400) return;

  let type = '';
  let size = 0;
  for (const { name, value } of d.responseHeaders || []) {
    const n = name.toLowerCase();
    if (n === 'content-type') type = value;
    else if (n === 'content-length' && !size) size = +value || 0;
    else if (n === 'content-range') size = +(/\/(\d+)/.exec(value) || [])[1] || size;
  }
  if (classifySub(d.url, type)) return void sawSub(d.tabId, d.url);
  const kind = classify(d.url, type);
  if (!kind) return;

  await ready;
  const t = tabState(d.tabId);
  if (t.items.some((i) => i.url === d.url)) return; // players refetch (range requests, live playlists)

  // From the cache there are no request headers: a cross-origin player sends its origin.
  const crossOrigin = d.initiator && !d.url.startsWith(d.initiator + '/');
  const item = {
    url: d.url,
    kind,
    size,
    referer: h.referer ?? (crossOrigin ? d.initiator + '/' : ''),
    origin: h.origin ?? (crossOrigin ? d.initiator : ''),
    ua: h['user-agent'] || navigator.userAgent,
    frameId: d.frameId,
    seen: Date.now(),
  };
  const shape = shapeOf(d.url);
  const manifest = kind === 'HLS' || kind === 'DASH';
  if (manifest) {
    // Same playlist with a fresh token: keep what we learned, take the newer link.
    const old = t.items.find((i) => i.kind === kind && keyOf(i.url) === keyOf(d.url));
    if (old) {
      Object.assign(old, { url: item.url, referer: item.referer, origin: item.origin, ua: item.ua });
      return save(d.tabId);
    }
  } else {
    // seg-1.mp4, seg-2.mp4, …: pieces of a stream, not videos. Whole episodes (ep1.mp4,
    // ep2.mp4) look alike too, but they're big: only small files count as pieces.
    const small = (i) => !i.size || i.size < 20e6;
    if (small(item) && t.segments.includes(shape)) return;
    if (small(item) && t.items.some((i) => !['HLS', 'DASH'].includes(i.kind) && small(i) && shapeOf(i.url) === shape)) {
      t.segments.push(shape);
      t.items = t.items.filter((i) => !(small(i) && shapeOf(i.url) === shape));
      return save(d.tabId);
    }
  }
  markParts(t, item);
  t.items.push(item);
  if (t.items.length > MAX_ITEMS) t.items = sorted(t.items).slice(0, MAX_ITEMS);
  save(d.tabId);
  if (manifest) inspect(d.tabId, d.url, kind);
  else if ((kind === 'MP4' || kind === 'MOV') && !(size && size < 3e6)) inspectFile(d.tabId, d.url);
}

function tabState(tabId) {
  let t = tabs.get(tabId);
  if (!t) tabs.set(tabId, (t = { items: [] }));
  t.segments ||= [];
  t.subs ||= [];
  return t;
}

/** A subtitle file the player loaded: the track it's showing. */
async function sawSub(tabId, url) {
  await ready;
  const t = tabState(tabId);
  if (t.subs.some((s) => keyOf(s.url) === keyOf(url))) return;
  t.subs.push({ url });
  if (t.subs.length > 30) t.subs.shift();
  save(tabId);
}

/** Runs in the page itself (every frame): the subtitle tracks its player offers, with
 *  labels, including languages it hasn't downloaded. JW Player (most anime embeds),
 *  video.js, and plain <track> elements. */
function pageSubtitles() {
  const out = [];
  const add = (file, label, lang, isDefault) => {
    try {
      if (!file) return;
      const url = new URL(file, location.href).href;
      if (/^https?:/.test(url)) out.push({ url, label: label || '', lang: lang || '', default: !!isDefault });
    } catch {}
  };
  const isSub = (kind) => !kind || /captions|subtitles/i.test(kind);
  for (const t of document.querySelectorAll('track[src]')) {
    if (isSub(t.kind)) add(t.getAttribute('src'), t.label, t.srclang, t.track?.mode === 'showing' || t.default);
  }
  try {
    const jw = typeof window.jwplayer === 'function' ? window.jwplayer() : null;
    if (jw?.getPlaylistItem) {
      const list = jw.getCaptionsList?.() || [];
      const showing = list[jw.getCurrentCaptions?.()]?.label;
      for (const t of jw.getPlaylistItem()?.tracks || []) {
        if (isSub(t.kind)) add(t.file || t.src, t.label, t.language || t.srclang, showing ? t.label === showing : t.default);
      }
    }
  } catch {}
  try {
    for (const p of Object.values(window.videojs?.getPlayers?.() || {})) {
      for (const t of Array.from(p?.remoteTextTracks?.() || [])) if (isSub(t.kind)) add(t.src, t.label, t.language, t.mode === 'showing');
    }
  } catch {}
  return out;
}

/** Quality levels and audio tracks of a master we know: not the whole video on their own. */
function markParts(t, item) {
  const k = keyOf(item.url);
  for (const m of t.items) {
    if (m.parts?.includes(k)) item.variant = true;
    if (m.audioParts?.includes(k)) item.audio = true;
  }
}

/** Gives up on `promise` after `ms` (a stalled host must not hold up the list). */
function within(ms, promise) {
  return Promise.race([promise, new Promise((_, no) => setTimeout(() => no(new Error(`timed out after ${ms / 1000} s`)), ms))]);
}

/** Runs inside the page: the playlist's text, or why not. Self-contained. */
async function pageFetchText(u) {
  try {
    const r = await fetch(u, { credentials: 'include', signal: AbortSignal.timeout(8000) });
    if (!r.ok) return { why: `host answered ${r.status}` };
    return { text: (await r.text()).slice(0, 1_000_000) };
  } catch (e) {
    return { why: String(e?.message || e) };
  }
}

let ruleSeq = 0;

/** Runs `run` while our own requests to `url`'s host carry the headers the page's player
 *  used (`src.referer`, `src.origin`): hosts that only answer their player check them.
 *  A short-lived session rule, for requests that aren't from a tab (ours). */
async function asThePage(src, url, run) {
  const set = [];
  if (src?.referer) set.push({ header: 'referer', operation: 'set', value: src.referer });
  set.push(src?.origin ? { header: 'origin', operation: 'set', value: src.origin } : { header: 'origin', operation: 'remove' });
  const id = 1 + (ruleSeq++ % 100000);
  try {
    await chrome.declarativeNetRequest.updateSessionRules({
      removeRuleIds: [id],
      addRules: [{
        id,
        priority: 1,
        action: { type: 'modifyHeaders', requestHeaders: set },
        condition: { requestDomains: [new URL(url).hostname], tabIds: [chrome.tabs.TAB_ID_NONE], resourceTypes: ['xmlhttprequest', 'other'] },
      }],
    });
  } catch {
    return run(); // no rule: ask plainly
  }
  try {
    return await run();
  } finally {
    chrome.declarativeNetRequest.updateSessionRules({ removeRuleIds: [id] }).catch(() => {});
  }
}

/** A playlist's text, asked for the way the page's player asked (same Referer / Origin);
 *  else from inside the frame that loaded it. `{ text }` or `{ why }` (each attempt's
 *  reason, shown when hovering the card). `src`: the item, for its headers and frame. */
async function fetchText(tabId, src, url) {
  const why = [];
  const own = await asThePage(src, url, () => pageFetchText(url));
  if (typeof own.text === 'string') return own;
  why.push(`with the page's headers: ${own.why}`);
  try {
    const [r] = await within(9000, chrome.scripting.executeScript({ target: { tabId, frameIds: [src?.frameId ?? 0] }, func: pageFetchText, args: [url] }));
    if (typeof r?.result?.text === 'string') return { text: r.result.text };
    why.push(`from the page: ${r?.result?.why || 'no answer'}`);
  } catch (e) {
    why.push(`from the page: ${e?.message || e}`);
  }
  return { why: why.join('; ') };
}

/** Up to `count` bytes of a file from `from` on, by HTTP range. Self-contained: it also runs
 *  inside the page. Stops reading after `count` bytes even if the server ignores the range,
 *  so a whole video is never downloaded. Base64, as results must be plain data. */
async function readRange(u, from, count) {
  try {
    const r = await fetch(u, { credentials: 'include', headers: { Range: `bytes=${from}-${from + count - 1}` }, signal: AbortSignal.timeout(15000) });
    if (!r.ok || !r.body || (from > 0 && r.status !== 206)) return null;
    const reader = r.body.getReader();
    const all = new Uint8Array(count);
    let n = 0;
    while (n < count) {
      const { done, value } = await reader.read();
      if (done) break;
      const take = Math.min(value.length, count - n);
      all.set(value.subarray(0, take), n);
      n += take;
    }
    reader.cancel().catch(() => {});
    let s = '';
    for (let i = 0; i < n; i += 0x8000) s += String.fromCharCode.apply(null, all.subarray(i, Math.min(n, i + 0x8000)));
    return btoa(s);
  } catch {
    return null;
  }
}

async function fetchBytes(tabId, src, url, from, count) {
  let b64 = await asThePage(src, url, () => readRange(url, from, count));
  if (b64 === null) {
    try {
      const [r] = await within(20000, chrome.scripting.executeScript({ target: { tabId, frameIds: [src?.frameId ?? 0] }, func: readRange, args: [url, from, count] }));
      b64 = r?.result ?? null;
    } catch {}
  }
  return b64 === null ? null : Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
}

/** Length, resolution and codecs of an MP4/MOV, from its moov box: at the start of the file
 *  (web-optimized), or after the video data, which the box sizes lead us to. */
async function inspectFile(tabId, url) {
  await ready;
  const src = tabs.get(tabId)?.items.find((i) => i.url === url);
  const head = await fetchBytes(tabId, src, url, 0, 1 << 20);
  if (!head) return;
  const boxes = mp4Boxes(head);
  if (!['ftyp', 'moov', 'free', 'wide', 'skip', 'mdat'].includes(boxes[0]?.type)) return; // not an MP4
  let moov = boxes.find((b) => b.type === 'moov');
  let facts = null;
  if (moov && moov.end <= head.length) facts = parseMoov(head, moov.body, moov.end);
  let next = boxes.at(-1).at + boxes.at(-1).size;
  for (let hop = 0; !facts && hop < 6; hop++) {
    if (moov) {
      if (moov.size > 64e6) break;
      const b = await fetchBytes(tabId, src, url, moov.at, moov.size);
      const m = b && mp4Boxes(b)[0];
      if (m?.type === 'moov' && m.end <= b.length) facts = parseMoov(b, m.body, m.end);
      break;
    }
    const b = await fetchBytes(tabId, src, url, next, 16);
    const box = b && mp4Boxes(b, 0, b.length, next)[0];
    if (!box) break;
    if (box.type === 'moov') moov = box;
    else next = box.at + box.size;
  }
  if (!facts || !Object.keys(facts).length) return;
  const item = tabs.get(tabId)?.items.find((i) => i.url === url);
  if (item) {
    Object.assign(item, facts);
    save(tabId);
  }
}

/** Reads a playlist to tell the full stream from one quality of it, and spot DRM. */
async function inspect(tabId, url, kind) {
  await ready;
  const find = () => tabs.get(tabId)?.items.find((i) => i.url === url || keyOf(i.url) === keyOf(url));
  const src = find();
  const got = await fetchText(tabId, src, url);
  const facts = got.text ? inspectPlaylist(kind, got.text) : {};
  if (!got.text || !Object.keys(facts).length) {
    // The host only answers its own player: say so (hover the card for why).
    const item = find();
    if (item) {
      item.unread = got.why || 'not a playlist';
      save(tabId);
    }
    return;
  }
  const text = got.text;
  if (facts.master && kind === 'HLS') {
    const refs = playlistRefs(text, url);
    facts.parts = refs.variants;
    facts.audioParts = refs.audio;
  }
  const t = tabs.get(tabId);
  const item = find();
  if (!item) return;
  delete item.unread;
  Object.assign(item, facts);
  for (const other of t.items) if (other !== item) markParts(t, other);
  save(tabId); // show what we know now; the length may take another request
  if (facts.master && kind === 'HLS' && !facts.duration) {
    // A master doesn't say how long it is; its first quality level does.
    const lines = text.split(/\r?\n/);
    const at = lines.findIndex((l) => l.startsWith('#EXT-X-STREAM-INF'));
    const uri = lines.slice(at + 1).find((l) => l.trim() && !l.startsWith('#'));
    const level = uri ? await fetchText(tabId, src, new URL(uri.trim(), url).href) : {};
    const lf = level.text ? inspectPlaylist('HLS', level.text) : {};
    if (lf.duration || lf.live) {
      Object.assign(item, lf.duration ? { duration: lf.duration } : {}, lf.live ? { live: true } : {});
      save(tabId);
    }
  }
  if (kind === 'HLS' && item.variant) discoverMaster(tabId, item);
}

/** The player only loaded one quality level (or an audio track): find the master now, so
 *  the list shows the whole stream with all its details, not just one piece of it. */
async function discoverMaster(tabId, item) {
  const t = tabs.get(tabId);
  const k = keyOf(item.url);
  if (!t || t.items.some((m) => m.master && (m.parts?.includes(k) || m.audioParts?.includes(k)))) return;
  const dir = keyOf(new URL('.', item.url).href);
  t.probed ||= [];
  if (t.probed.includes(dir)) return; // each folder once
  t.probed.push(dir);
  const master = await findMaster(tabId, item).catch(() => null);
  if (!master || t.items.some((i) => keyOf(i.url) === keyOf(master.url))) return;
  const { url, referer, origin, ua, frameId } = master;
  // Listed just before the piece it was found from, so it sorts ahead of it.
  t.items.push({ url, kind: 'HLS', size: 0, referer, origin, ua, frameId, seen: item.seen - 1 });
  save(tabId);
  inspect(tabId, url, 'HLS');
}

/** The master playlist behind one quality level or audio track: quality levels often have
 *  no sound (it's a separate track), so Vexel must get the master. Either one we caught, or
 *  one sitting next to it under a usual name, if it really lists this playlist. */
async function findMaster(tabId, item) {
  await ready;
  const k = keyOf(item.url);
  const lists = (m) => m.parts?.includes(k) || m.audioParts?.includes(k);
  const caught = tabs.get(tabId)?.items.find((m) => m.kind === 'HLS' && m.master && lists(m));
  if (caught) return caught;
  const query = new URL(item.url).search;
  for (const name of MASTER_NAMES) {
    for (const q of query ? [query, ''] : ['']) {
      const u = new URL(name, item.url);
      u.search = q;
      if (keyOf(u.href) === k) continue;
      const { text } = await fetchText(tabId, item, u.href);
      if (!text || !inspectPlaylist('HLS', text).master) continue;
      const refs = playlistRefs(text, u.href);
      if (refs.variants.includes(k) || refs.audio.includes(k)) return { ...item, url: u.href, master: true };
    }
  }
  return null;
}

// ─── Handing a stream to Vexel ───

/** Runs in the page (every frame): pauses its videos, says where the main one was. */
function pauseVideos() {
  let at = null;
  for (const v of document.querySelectorAll('video')) {
    if (!(v.duration > 60)) continue; // skips ads, previews and live streams (Infinity is fine to pause)
    if (!v.paused) v.pause();
    if (Number.isFinite(v.duration) && (at === null || v.currentTime > at)) at = v.currentTime;
  }
  for (const v of document.querySelectorAll('video')) if (v.duration === Infinity && !v.paused) v.pause();
  return at;
}

async function play(tabId, item) {
  if (item.kind === 'HLS' && !item.master) {
    const master = await findMaster(tabId, item).catch(() => null);
    if (master) item = { ...item, url: master.url, referer: master.referer ?? item.referer, origin: master.origin ?? item.origin };
  }
  const { pause = true } = await chrome.storage.local.get('pause');
  let start;
  if (pause) {
    try {
      const frames = await chrome.scripting.executeScript({ target: { tabId, allFrames: true }, func: pauseVideos });
      const times = frames.map((f) => f.result).filter((t) => typeof t === 'number');
      if (times.length) start = Math.max(...times);
    } catch {
      // A page we may not touch (the Web Store, a PDF): play from where Vexel remembers.
    }
  }
  const tab = await chrome.tabs.get(tabId);
  // Subtitles, unless it's the page itself going to yt-dlp (that finds its own).
  let subs = [];
  if (item.url !== tab.url) {
    let fromPage = [];
    try {
      const frames = await chrome.scripting.executeScript({ target: { tabId, allFrames: true }, world: 'MAIN', func: pageSubtitles });
      fromPage = frames.flatMap((f) => f.result || []);
    } catch {}
    await ready;
    subs = mergeSubs(fromPage, tabs.get(tabId)?.subs);
  }
  const link = vexelLink({ url: item.url, referer: item.referer, origin: item.origin, ua: item.ua, title: tab.title, start, subs });
  // Windows passes the link to Vexel (Chrome asks "Open Vexel?" the first time). The page stays.
  await chrome.tabs.update(tabId, { url: link });
}

// For the automated test (scratchpad drive.mjs): lets it check findMaster without a click.
globalThis.vexelTest = { findMaster, pageSubtitles, play };

chrome.runtime.onMessage.addListener((msg, _sender, reply) => {
  if (msg?.type === 'status') {
    reply({ watched: watched.get(msg.tabId) || 0 });
    return;
  }
  if (msg?.type === 'play') {
    play(msg.tabId, msg.item).then(() => reply({ ok: true }), (e) => reply({ ok: false, error: String(e) }));
    return true;
  }
});

// ─── Right-click menu ───

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: 'media', title: 'Play in Vexel', contexts: ['video', 'audio'] });
    chrome.contextMenus.create({ id: 'link', title: 'Play link in Vexel', contexts: ['link'] });
    chrome.contextMenus.create({ id: 'page', title: 'Open this page in Vexel (yt-dlp)', contexts: ['page'] });
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (!tab?.id) return;
  const referer = info.frameUrl || info.pageUrl || '';
  let item = null;
  if (info.menuItemId === 'media') {
    if (info.srcUrl && /^https?:/i.test(info.srcUrl)) {
      item = { url: info.srcUrl, referer };
    } else {
      // A blob: player (hls.js, dash.js, …): the stream behind it is the best one we caught.
      await ready;
      item = sorted(tabs.get(tab.id)?.items).find((i) => !i.drm) || null;
    }
  } else if (info.menuItemId === 'link') {
    item = { url: info.linkUrl, referer };
  } else {
    item = { url: info.pageUrl };
  }
  if (item?.url) play(tab.id, item);
});
