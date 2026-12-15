import { describeSub, fileName, formatBitrate, formatDuration, formatSize, hostOf, isMain, resolutionName, sorted } from './detect.js';

const $ = (id) => document.getElementById(id);

// `?tab=<id>` lets the popup be opened as a normal page (tests, screenshots).
const param = new URLSearchParams(location.search).get('tab');
const tab = param ? await chrome.tabs.get(+param) : (await chrome.tabs.query({ active: true, currentWindow: true }))[0];

function toast(text) {
  const t = Object.assign(document.createElement('div'), { className: 'toast', textContent: text });
  document.body.append(t);
  setTimeout(() => t.remove(), 1600);
}

async function play(item) {
  const r = await chrome.runtime.sendMessage({ type: 'play', tabId: tab.id, item });
  if (r?.ok) window.close();
  else toast("Couldn't hand it to Vexel");
}

/** Headline: what you'd get. "1080p · 23:40 · 3 qualities" */
function facts(item) {
  if (item.drm) return 'DRM-protected · Vexel can’t play this';
  const f = [];
  if (item.audio) f.push('audio track only');
  else if (item.height) f.push(resolutionName(item.height));
  if (item.live) f.push('live');
  if (item.duration) f.push(formatDuration(item.duration));
  // Distinct resolutions: a master often lists each one several times (per codec / audio).
  const levels = item.qualities?.length || item.variants;
  if (item.master && levels > 1) f.push(`${levels} qualities`);
  else if (item.variant && !item.audio) f.push('one quality');
  if (item.size && item.kind !== 'HLS' && item.kind !== 'DASH') f.push(formatSize(item.size)); // a playlist's own size says nothing
  if (!f.length && (item.kind === 'HLS' || item.kind === 'DASH')) {
    return item.unread ? 'Couldn’t read the details (hover to see why)' : 'Reading the details…';
  }
  return f.join(' · ');
}

/** The technical line: "H.264 · AAC · 23.98 fps · HDR · 5.0 Mb/s · 1920×1080" */
function tech(item) {
  const f = [];
  if (item.vcodec) f.push(item.vcodec);
  if (item.acodec) f.push(item.acodec);
  if (item.fps) f.push(`${item.fps} fps`);
  if (item.hdr) f.push('HDR');
  if (item.bitrate) f.push(formatBitrate(item.bitrate));
  if (item.width && item.height) f.push(`${item.width}×${item.height}`);
  return f.join(' · ');
}

/** [audio line, subtitles line]: in the stream, plus the page's subtitle files. */
function langs(item, pageSubs) {
  const names = (list) => (list || []).map((t) => t.name).filter(Boolean);
  const audio = names(item.audios);
  const subs = [...new Set([...names(item.subtitles), ...pageSubs])];
  return [audio.length ? `Audio: ${audio.join(', ')}` : '', subs.length ? `Subtitles: ${subs.join(', ')}` : ''];
}

/** Hover text: the link and the quality ladder. */
function tooltip(item) {
  const ladder = (item.qualities || []).map((q) => `${resolutionName(q.h).padEnd(6)} ${formatBitrate(q.bw)}`);
  const why = item.unread ? ['', `Details: ${item.unread}`] : [];
  return [item.url, ...(ladder.length > 1 ? ['', 'Qualities:', ...ladder] : []), ...why].join('\n');
}

function row(item, best, pageSubs = []) {
  const el = $('row').content.firstElementChild.cloneNode(true);
  const kind = el.querySelector('.kind');
  kind.textContent = item.drm ? 'DRM' : item.audio ? 'AUDIO' : item.kind;
  kind.classList.add(item.drm ? 'drm' : item.kind === 'HLS' ? 'hls' : item.kind === 'DASH' ? 'dash' : 'file');
  el.querySelector('.facts').textContent = facts(item);
  el.querySelector('.tech').textContent = tech(item);
  const [audio, subs] = langs(item, pageSubs);
  el.querySelector('.audio-langs').textContent = audio;
  el.querySelector('.sub-langs').textContent = subs;
  el.querySelector('.name').textContent = fileName(item.url);
  el.querySelector('.host').textContent = hostOf(item.url);
  el.title = tooltip(item);
  if (best) el.classList.add('best');
  const playBtn = el.querySelector('.play');
  playBtn.disabled = !!item.drm;
  playBtn.addEventListener('click', () => play(item));
  el.querySelector('.copy').addEventListener('click', async () => {
    await navigator.clipboard.writeText(item.url);
    toast('Link copied');
  });
  return el;
}

function render(state) {
  const items = sorted(state?.items);
  const main = items.filter(isMain);
  const rest = items.filter((i) => !isMain(i));
  // The page's subtitle files go with the stream Vexel would play: shown on the top card.
  const pageSubs = (state?.subs || []).map((s) => describeSub(s).label);
  $('list').replaceChildren(...main.map((i, n) => row(i, n === 0, n === 0 ? pageSubs : [])));
  $('more-list').replaceChildren(...rest.map((i) => row(i, false)));
  $('more').hidden = rest.length === 0;
  $('more-title').textContent = `Also on this page (${rest.length}): single qualities, audio tracks, short clips`;
  $('empty').hidden = items.length > 0;
  const subs = state?.subs?.length || 0;
  const parts = [];
  if (main.length) parts.push(`${main.length} video${main.length === 1 ? '' : 's'}`);
  if (subs) parts.push(`${subs} subtitle${subs === 1 ? '' : 's'}`);
  $('count').textContent = parts.length ? parts.join(' · ') + ' found' : '';
}

const key = 'tab:' + tab.id;
render((await chrome.storage.session.get(key))[key]);
chrome.storage.onChanged.addListener((changes, area) => {
  if (area === 'session' && key in changes) render(changes[key].newValue);
});

$('page').disabled = !/^https?:/i.test(tab.url || '');
$('page').addEventListener('click', () => play({ url: tab.url }));

const { pause = true } = await chrome.storage.local.get('pause');
$('pause').checked = pause;
$('pause').addEventListener('change', (e) => chrome.storage.local.set({ pause: e.target.checked }));
