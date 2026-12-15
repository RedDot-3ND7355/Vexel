// node --test extension/detect.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { codecNames, formatBitrate, formatDuration, mp4Boxes, parseMoov, resolutionName, classifySub, describeSub, guessLang, mergeSubs, classify, inspectPlaylist, isMain, keyOf, playlistRefs, rank, shapeOf, sorted, vexelLink } from './detect.js';

test('classify', () => {
  assert.equal(classify('https://cdn.x/hls/master.m3u8?t=1', 'text/plain'), 'HLS');
  assert.equal(classify('https://cdn.x/api/stream', 'application/vnd.apple.mpegurl'), 'HLS');
  assert.equal(classify('https://cdn.x/a/manifest.mpd', ''), 'DASH');
  assert.equal(classify('https://cdn.x/ep5.mp4', 'video/mp4'), 'MP4');
  assert.equal(classify('https://cdn.x/getvideo?id=9', 'video/webm'), 'WEBM');
  assert.equal(classify('https://cdn.x/ep5.mkv', 'application/octet-stream'), 'MKV');
  // pieces of streams and other things
  assert.equal(classify('https://cdn.x/seg-1.ts', 'video/mp2t'), null);
  assert.equal(classify('https://cdn.x/chunk-1.m4s', 'video/iso.segment'), null);
  assert.equal(classify('https://cdn.x/thumb.jpg', 'image/jpeg'), null);
  assert.equal(classify('https://cdn.x/api', 'application/json'), null);
  assert.equal(classify('blob:https://site/abc', 'video/mp4'), null);
});

test('segments share a shape', () => {
  assert.equal(shapeOf('https://cdn.x/v/seg-1-v1.mp4?a=1'), shapeOf('https://cdn.x/v/seg-22-v1.mp4?a=9'));
  assert.notEqual(shapeOf('https://cdn.x/v/ep1.mp4'), shapeOf('https://cdn.y/v/ep1.mp4'));
});

test('playlists', () => {
  const master = '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="aac",NAME="Japanese",LANGUAGE="ja",URI="a/ja.m3u8"\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="aac",NAME="English",LANGUAGE="en",URI="a/en.m3u8"\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="s",NAME="English CC",LANGUAGE="en",URI="s/en.m3u8"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS="avc1.4d401e,mp4a.40.2"\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5500000,AVERAGE-BANDWIDTH=5000000,RESOLUTION=1920x1080,FRAME-RATE=23.976,CODECS="avc1.640028,mp4a.40.2",AUDIO="aac"\nhi.m3u8\n';
  const m = inspectPlaylist('HLS', master);
  assert.equal(m.master, true);
  assert.equal(m.quality, '1080p');
  assert.equal(m.variants, 2);
  assert.deepEqual(m.qualities, [{ h: 1080, bw: 5000000 }, { h: 360, bw: 800000 }]);
  assert.deepEqual([m.width, m.height, m.vcodec, m.acodec, m.fps, m.bitrate], [1920, 1080, 'H.264', 'AAC', 23.98, 5000000]);
  assert.deepEqual(m.audios.map((a) => a.name), ['Japanese', 'English']);
  assert.deepEqual(m.subtitles.map((a) => a.name), ['English CC']);
  assert.equal(m.drm, false);
  assert.equal(inspectPlaylist('HLS', '#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=9,RESOLUTION=3840x2160,CODECS="hvc1.2.4.L150",VIDEO-RANGE=PQ\nx.m3u8\n').hdr, true);

  const vod = '#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI="k.key"\n#EXTINF:600.0,\na.ts\n#EXTINF:840.5,\nb.ts\n#EXT-X-ENDLIST\n';
  assert.deepEqual(inspectPlaylist('HLS', vod), { variant: true, live: false, duration: 1440.5, drm: false });
  const fair = '#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://x",KEYFORMAT="com.apple.streamingkeydelivery"\n#EXTINF:6,\na.ts\n';
  assert.equal(inspectPlaylist('HLS', fair).drm, true);

  const mpd = `<?xml version="1.0"?><MPD type="static" mediaPresentationDuration="PT23M40.2S"><Period>
    <AdaptationSet contentType="video" frameRate="24000/1001"><Representation id="1" width="1280" height="720" bandwidth="2000000" codecs="av01.0.08M.08"/><Representation id="2" width="1920" height="1080" bandwidth="4500000" codecs="av01.0.09M.08"/></AdaptationSet>
    <AdaptationSet contentType="audio" lang="ja" codecs="opus"><Representation id="3" bandwidth="128000"/></AdaptationSet>
    <AdaptationSet contentType="audio" lang="en" label="English"><Representation id="4" bandwidth="128000" codecs="opus"/></AdaptationSet></Period></MPD>`;
  const d = inspectPlaylist('DASH', mpd);
  assert.deepEqual([d.quality, d.duration, d.vcodec, d.acodec, d.fps, d.live, d.drm], ['1080p', 1420.2, 'AV1', 'Opus', 23.98, false, false]);
  assert.deepEqual(d.audios, [{ name: 'ja', lang: 'ja' }, { name: 'English', lang: 'en' }]);
  assert.equal(inspectPlaylist('DASH', '<MPD type="static"><ContentProtection schemeIdUri="urn:uuid:edef8ba9"/></MPD>').drm, true);
});

/** A minimal MP4: ftyp, then moov (mvhd + video trak + audio trak), as real files lay it out. */
function fakeMp4({ seconds, w, h, vfourcc = 'avc1', afourcc = 'mp4a' }) {
  const box = (type, ...parts) => {
    const body = Buffer.concat(parts.map((p) => (Buffer.isBuffer(p) ? p : Buffer.from(p))));
    const head = Buffer.alloc(8);
    head.writeUInt32BE(body.length + 8);
    head.write(type, 4, 'latin1');
    return Buffer.concat([head, body]);
  };
  const mvhd = Buffer.alloc(100);
  mvhd.writeUInt32BE(1000, 12); // timescale
  mvhd.writeUInt32BE(seconds * 1000, 16);
  const tkhd = Buffer.alloc(84);
  tkhd.writeUInt32BE(w * 65536, 76);
  tkhd.writeUInt32BE(h * 65536, 80);
  const hdlr = (t) => { const b = Buffer.alloc(24); b.write(t, 8, 'latin1'); return box('hdlr', b); };
  const stsd = (f) => { const b = Buffer.alloc(16); b.writeUInt32BE(1, 4); b.writeUInt32BE(86, 8); b.write(f, 12, 'latin1'); return box('stsd', b); };
  const trak = (handler, fourcc, head) => box('trak', ...(head ? [box('tkhd', head)] : []), box('mdia', hdlr(handler), box('minf', box('stbl', stsd(fourcc)))));
  return new Uint8Array(Buffer.concat([box('ftyp', 'isom\0\0\0\0isomavc1'), box('moov', box('mvhd', mvhd), trak('vide', vfourcc, tkhd), trak('soun', afourcc)), box('mdat', Buffer.alloc(64))]));
}

test('mp4 header', () => {
  const bytes = fakeMp4({ seconds: 1420, w: 1920, h: 1080 });
  const boxes = mp4Boxes(bytes);
  assert.deepEqual(boxes.map((b) => b.type), ['ftyp', 'moov', 'mdat']);
  const moov = boxes[1];
  assert.deepEqual(parseMoov(bytes, moov.body, moov.end), { duration: 1420, width: 1920, height: 1080, vcodec: 'H.264', acodec: 'AAC', quality: '1080p' });
  const hevc = fakeMp4({ seconds: 60, w: 3840, h: 2160, vfourcc: 'hvc1', afourcc: 'ec-3' });
  const m2 = mp4Boxes(hevc)[1];
  assert.deepEqual([parseMoov(hevc, m2.body, m2.end).vcodec, parseMoov(hevc, m2.body, m2.end).acodec], ['HEVC', 'E-AC-3']);
  const enc = fakeMp4({ seconds: 60, w: 1280, h: 720, vfourcc: 'encv' });
  assert.equal(parseMoov(enc, mp4Boxes(enc)[1].body, mp4Boxes(enc)[1].end).drm, true);
  // A moov at the end of a big file: the boxes we can see still say where it is.
  const partial = bytes.slice(0, 40);
  assert.equal(mp4Boxes(partial).at(-1).type, 'moov');
});

test('formatting', () => {
  assert.equal(formatDuration(1420.4), '23:40');
  assert.equal(formatDuration(4000), '1:06:40');
  assert.equal(formatBitrate(5500000), '5.5 Mb/s');
  assert.equal(resolutionName(2160), '4K');
  assert.deepEqual(codecNames('hvc1.2.4.L150.90,ec-3'), { video: 'HEVC', audio: 'E-AC-3' });
});

test('ranking puts the episode first', () => {
  const items = [
    { kind: 'MP4', size: 1.2e6, seen: 1 }, // an ad
    { kind: 'HLS', variant: true, seen: 2 },
    { kind: 'HLS', master: true, seen: 3 },
    { kind: 'HLS', master: true, drm: true, seen: 4 },
  ];
  assert.deepEqual(sorted(items).map((i) => i.seen), [3, 2, 1, 4]);
  assert.equal(isMain(items[0]), false);
  assert.equal(isMain(items[2]), true);
  assert.ok(rank({ kind: 'MP4', size: 4e8 }) > rank({ kind: 'MP4', size: 5e7 }));
});

test('vexel link', () => {
  const l = vexelLink({ url: 'https://cdn.x/m.m3u8?t=a+b', referer: 'https://p.y/e/1', title: 'Episode 5 – Show', start: 123.45, origin: '' });
  assert.equal(l, 'vexel://play?url=https%3A%2F%2Fcdn.x%2Fm.m3u8%3Ft%3Da%2Bb&referer=https%3A%2F%2Fp.y%2Fe%2F1&title=Episode%205%20%E2%80%93%20Show&start=123.5');
  assert.ok(!vexelLink({ url: 'https://a/b.mp4', start: 2 }).includes('start'));
});

test('a master lists its qualities and its separate audio', () => {
  const base = 'https://cdn.x/anime/ep5/master.m3u8';
  const text = '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="aac",NAME="Japanese",DEFAULT=YES,URI="audio/ja/index.m3u8"\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="aac",NAME="English",URI="audio/en/index.m3u8"\n#EXT-X-STREAM-INF:BANDWIDTH=5500000,RESOLUTION=1920x1080,AUDIO="aac"\nindex-f1.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720,AUDIO="aac"\r\nindex-f2.m3u8?tok=1\n';
  const r = playlistRefs(text, base);
  assert.deepEqual(r.variants, ['cdn.x/anime/ep5/index-f1.m3u8', 'cdn.x/anime/ep5/index-f2.m3u8']);
  assert.deepEqual(r.audio, ['cdn.x/anime/ep5/audio/ja/index.m3u8', 'cdn.x/anime/ep5/audio/en/index.m3u8']);
  assert.ok(r.variants.includes(keyOf('https://cdn.x/anime/ep5/index-f2.m3u8?other=2')));
  assert.equal(rank({ kind: 'HLS', audio: true }) < rank({ kind: 'HLS', variant: true }), true);
});

test('subtitles', () => {
  assert.equal(classifySub('https://s.x/subs/eng-2.vtt', 'text/vtt'), 'VTT');
  assert.equal(classifySub('https://s.x/api/sub?id=3', 'text/vtt; charset=utf-8'), 'VTT');
  assert.equal(classifySub('https://s.x/ep5.srt', ''), 'SRT');
  assert.equal(classifySub('https://s.x/thumbnails.vtt', 'text/vtt'), null);
  assert.equal(classifySub('https://s.x/sprite-ep5.vtt', ''), null);
  assert.equal(guessLang('Español (Latino)'), 'es');
  assert.equal(guessLang('eng-2.vtt'), 'en');
  assert.equal(guessLang('Episode 5'), '');
  assert.deepEqual(describeSub({ url: 'https://s.x/por-3.vtt' }), { url: 'https://s.x/por-3.vtt', lang: 'pt', label: 'Portuguese', default: false });

  // The page lists two; the player only loaded the English one: that's the one showing.
  const page = [{ url: 'https://s.x/eng-2.vtt', label: 'English', lang: '' }, { url: 'https://s.x/spa-4.vtt', label: 'Spanish', lang: 'es' }];
  const merged = mergeSubs(page, [{ url: 'https://s.x/eng-2.vtt?cache=1' }, { url: 'https://s.x/fre.vtt' }]);
  assert.deepEqual(merged.map((s) => [s.label, s.lang, s.default]), [['English', 'en', true], ['Spanish', 'es', false], ['French', 'fr', false]]);
});

test('vexel link carries subtitles', () => {
  const l = vexelLink({ url: 'https://a/m.m3u8', subs: [{ url: 'https://s.x/a.vtt?x|y', label: 'Eng|lish', lang: 'en', default: true }] });
  assert.equal(l, 'vexel://play?url=https%3A%2F%2Fa%2Fm.m3u8&sub=' + encodeURIComponent('en|Eng lish|1|https://s.x/a.vtt?x|y'));
});
