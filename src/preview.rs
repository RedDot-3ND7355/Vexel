//! Seek previews: a hidden, CPU-decoding mpv instance on its own thread renders small
//! frames into memory. Hovered positions are served first; meanwhile the whole file is
//! filled in coarse-to-fine so scrubbing soon becomes instant. Chapter thumbnails come
//! from the same engine.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use eframe::egui;

use crate::mpv::{Event, Mpv, SwRenderer};

/// Preview frames fit in this box (keeps aspect; ~190 KB each as a texture).
const BOX: (f32, f32) = (288.0, 216.0);
const MAX_BUCKETS: u32 = 240;

#[derive(Clone, Copy, Hash, Eq, PartialEq, Debug)]
pub enum Key {
    /// Evenly spaced slots across the file.
    Bucket(u32),
    /// Start of chapter N.
    Chapter(u32),
}

enum Req {
    Open { generation: u64, path: String, duration: f64, buckets: u32 },
    Want { generation: u64, key: Key, t: f64, exact: bool },
    Close,
}

enum Msg {
    Frame { generation: u64, key: Key, image: egui::ColorImage },
    /// The file has no video (or couldn't be opened): no previews for it.
    Unavailable { generation: u64 },
}

pub struct Previews {
    tx: Sender<Req>,
    rx: Receiver<Msg>,
    generation: u64,
    duration: f64,
    buckets: u32,
    tex: HashMap<Key, egui::TextureHandle>,
    asked: HashSet<Key>,
    active: bool,
}

impl Previews {
    pub fn new(ctx: &egui::Context) -> Previews {
        let (tx, worker_rx) = channel();
        let (worker_tx, rx) = channel();
        let c = ctx.clone();
        std::thread::Builder::new().name("vexel-previews".into()).spawn(move || worker(worker_rx, worker_tx, c)).expect("spawn preview thread");
        Previews { tx, rx, generation: 0, duration: 0.0, buckets: 0, tex: HashMap::new(), asked: HashSet::new(), active: false }
    }

    /// Starts preparing previews for a newly opened video.
    pub fn open(&mut self, path: &str, duration: f64) {
        self.generation += 1;
        self.tex.clear();
        self.asked.clear();
        self.duration = duration;
        self.buckets = ((duration / 2.0) as u32).clamp(1, MAX_BUCKETS);
        self.active = true;
        let _ = self.tx.send(Req::Open { generation: self.generation, path: path.to_string(), duration, buckets: self.buckets });
    }

    pub fn close(&mut self) {
        if self.active {
            self.generation += 1;
            self.active = false;
            self.tex.clear();
            self.asked.clear();
            let _ = self.tx.send(Req::Close);
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        loop {
            match self.rx.try_recv() {
                Ok(Msg::Frame { generation, key, image }) if generation == self.generation => {
                    self.tex.insert(key, ctx.load_texture(format!("preview-{key:?}"), image, egui::TextureOptions::LINEAR));
                }
                Ok(Msg::Unavailable { generation }) if generation == self.generation => self.active = false,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }

    fn bucket_of(&self, t: f64) -> u32 {
        ((t / self.duration.max(0.001)) * self.buckets as f64).floor().clamp(0.0, (self.buckets - 1) as f64) as u32
    }

    /// The preview for time `t`: the exact slot when ready, otherwise the nearest one
    /// we already have (the exact slot is requested with priority).
    pub fn at(&mut self, t: f64) -> Option<&egui::TextureHandle> {
        if !self.active || self.buckets == 0 {
            return None;
        }
        let b = self.bucket_of(t);
        if !self.tex.contains_key(&Key::Bucket(b)) && self.asked.insert(Key::Bucket(b)) {
            let centre = (b as f64 + 0.5) * self.duration / self.buckets as f64;
            let _ = self.tx.send(Req::Want { generation: self.generation, key: Key::Bucket(b), t: centre, exact: false });
        }
        let best = (0..self.buckets).flat_map(|d| [b.checked_sub(d), Some(b + d)]).flatten().find(|i| self.tex.contains_key(&Key::Bucket(*i)))?;
        self.tex.get(&Key::Bucket(best))
    }

    /// Thumbnail for chapter `i` starting at `t`.
    pub fn chapter(&mut self, i: usize, start: f64, end: f64) -> Option<&egui::TextureHandle> {
        if !self.active {
            return None;
        }
        let key = Key::Chapter(i as u32);
        if !self.tex.contains_key(&key) && self.asked.insert(key) {
            // A moment in, so we don't land on a black transition frame.
            let t = (start + ((end - start) * 0.1).min(3.0)).min(self.duration - 0.1).max(0.0);
            let _ = self.tx.send(Req::Want { generation: self.generation, key, t, exact: true });
        }
        self.tex.get(&key)
    }
}

/// mpv options for the hidden preview player: CPU decode, no audio, paused, fast seeks.
const PREVIEW_OPTS: &[(&str, &str)] = &[
    ("vo", "libmpv"),
    ("hwdec", "no"),
    ("config", "no"),
    ("terminal", "no"),
    ("msg-level", "all=no"),
    ("idle", "yes"),
    ("pause", "yes"),
    ("keep-open", "always"),
    ("audio", "no"),
    ("sid", "no"),
    ("osc", "no"),
    ("osd-level", "0"),
    ("load-scripts", "no"),
    ("ytdl", "no"),
    ("input-default-bindings", "no"),
    ("sub-auto", "no"),
    ("audio-file-auto", "no"),
    ("cache", "no"),
    ("demuxer-readahead-secs", "1"),
    ("hr-seek-framedrop", "yes"),
    ("vd-lavc-skiploopfilter", "all"),
    ("vd-lavc-fast", "yes"),
    ("vd-lavc-threads", "2"),
];

struct Engine {
    // Field order matters: the renderer must be freed before its mpv.
    renderer: SwRenderer,
    mpv: Mpv,
}

struct Loaded {
    generation: u64,
    size: (i32, i32),
    duration: f64,
    /// Coarse-to-fine fill order for the evenly spaced slots.
    fill: VecDeque<u32>,
    buckets: u32,
    /// Most recent hover requests (newest last); older ones are dropped.
    hover: VecDeque<(Key, f64)>,
    chapters: VecDeque<(Key, f64)>,
    done: HashSet<Key>,
    last: Option<(f64, egui::ColorImage)>,
}

/// 0, N/2, N/4, 3N/4, N/8 … so early previews are spread over the whole file.
fn coarse_to_fine(n: u32) -> VecDeque<u32> {
    let mut order = VecDeque::with_capacity(n as usize);
    let mut seen = vec![false; n as usize];
    let mut step = n.next_power_of_two();
    while step >= 1 {
        let mut i = 0;
        while i < n {
            if !seen[i as usize] {
                seen[i as usize] = true;
                order.push_back(i);
            }
            i += step;
        }
        if step == 1 {
            break;
        }
        step /= 2;
    }
    order
}

fn worker(rx: Receiver<Req>, tx: Sender<Msg>, ctx: egui::Context) {
    let mut engine: Option<Engine> = None;
    let mut cur: Option<Loaded> = None;
    loop {
        // Take every pending request; block only when there's nothing left to do.
        let idle = cur.as_ref().is_none_or(|c| c.hover.is_empty() && c.chapters.is_empty() && c.fill.is_empty());
        let first = if idle {
            match rx.recv() {
                Ok(r) => Some(r),
                Err(_) => return,
            }
        } else {
            None
        };
        let mut pending: Vec<Req> = first.into_iter().collect();
        loop {
            match rx.try_recv() {
                Ok(r) => pending.push(r),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        for req in pending {
            match req {
                Req::Open { generation, path, duration, buckets } => {
                    cur = None;
                    if engine.is_none() {
                        engine = Mpv::headless(PREVIEW_OPTS).ok().and_then(|mpv| SwRenderer::new(&mpv).ok().map(|renderer| Engine { renderer, mpv }));
                    }
                    if let Some(e) = &engine {
                        let size = load(e, &path);
                        if size.is_none() {
                            let _ = tx.send(Msg::Unavailable { generation });
                            ctx.request_repaint();
                        }
                        if let Some(size) = size {
                            cur = Some(Loaded {
                                generation,
                                size,
                                duration,
                                fill: coarse_to_fine(buckets),
                                buckets,
                                hover: VecDeque::new(),
                                chapters: VecDeque::new(),
                                done: HashSet::new(),
                                last: None,
                            });
                        }
                    }
                }
                Req::Want { generation, key, t, exact } => {
                    if let Some(c) = cur.as_mut().filter(|c| c.generation == generation) {
                        if exact {
                            c.chapters.push_back((key, t));
                        } else {
                            c.hover.push_back((key, t));
                            while c.hover.len() > 3 {
                                c.hover.pop_front();
                            }
                        }
                    }
                }
                Req::Close => {
                    cur = None;
                    if let Some(e) = &engine {
                        let _ = e.mpv.command(&["stop"]);
                    }
                }
            }
        }
        let (Some(e), Some(c)) = (engine.as_mut(), cur.as_mut()) else { continue };
        // Priority: chapter thumbnails, the newest hover, then background fill.
        let job = if let Some(j) = c.chapters.pop_front() {
            Some((j.0, j.1, true))
        } else if let Some(j) = c.hover.pop_back() {
            Some((j.0, j.1, false))
        } else {
            // Background fill: leave breathing room for the main player's decoding.
            std::thread::sleep(Duration::from_millis(15));
            c.fill.pop_front().map(|b| (Key::Bucket(b), (b as f64 + 0.5) * c.duration / c.buckets as f64, false))
        };
        let Some((key, t, exact)) = job else { continue };
        if !c.done.insert(key) {
            continue;
        }
        if let Some(image) = grab(e, c, t, exact) {
            let _ = tx.send(Msg::Frame { generation: c.generation, key, image });
            ctx.request_repaint();
        }
    }
}

/// Loads `path` paused and returns the preview size, or None for files without video.
fn load(e: &Engine, path: &str) -> Option<(i32, i32)> {
    e.mpv.command(&["loadfile", path]).ok()?;
    let until = std::time::Instant::now() + Duration::from_secs(15);
    let mut configured = false;
    while std::time::Instant::now() < until {
        match e.mpv.wait_event(0.25) {
            Some(Event::EndFile { reason, .. }) if reason != 2 => return None,
            Some(Event::VideoReconfig) => configured = true,
            Some(Event::PlaybackRestart) if configured => break,
            _ => {}
        }
    }
    let num = |n: &str| e.mpv.get_str(n).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0);
    let (w, h) = (num("video-params/dw")?, num("video-params/dh")?);
    let scale = (BOX.0 / w).min(BOX.1 / h);
    Some((((w * scale) as i32 / 2 * 2).max(2), ((h * scale) as i32 / 2 * 2).max(2)))
}

fn grab(e: &mut Engine, c: &mut Loaded, t: f64, exact: bool) -> Option<egui::ColorImage> {
    e.renderer.clear();
    let mode = if exact { "absolute+exact" } else { "absolute+keyframes" };
    e.mpv.command(&["seek", &format!("{t:.3}"), mode]).ok()?;
    let until = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now()).as_secs_f64();
        if left <= 0.0 {
            return None;
        }
        match e.mpv.wait_event(left) {
            Some(Event::PlaybackRestart) => break,
            Some(Event::EndFile { .. }) | Some(Event::Shutdown) => return None,
            _ => {}
        }
    }
    // Long keyframe gaps: neighbouring slots often land on the same frame — reuse it.
    let pos = e.mpv.get_f64("time-pos").unwrap_or(t);
    if let Some((last_pos, img)) = &c.last {
        if (last_pos - pos).abs() < 0.001 {
            return Some(img.clone());
        }
    }
    e.renderer.wait_frame(Duration::from_millis(300));
    let (w, h) = c.size;
    let rgba = e.renderer.render(w, h);
    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    c.last = Some((pos, img.clone()));
    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_order_covers_everything_once_coarse_first() {
        for n in [1, 2, 7, 100, 240] {
            let o: Vec<u32> = coarse_to_fine(n).into();
            assert_eq!(o.len(), n as usize);
            let mut s = o.clone();
            s.sort();
            s.dedup();
            assert_eq!(s.len(), n as usize);
            assert_eq!(o[0], 0);
        }
        let o: Vec<u32> = coarse_to_fine(100).into();
        // First few previews are spread over the file, not clustered at the start.
        assert!(o[..4].iter().any(|&i| i >= 50));
    }
}
