//! The smart library: watch history with resume points, the user's media folders,
//! and thumbnails made in the background by a hidden mpv instance.
//!
//! Files:
//! - `%APPDATA%\Vexel\library.json` — history, folders, volume
//! - `%LOCALAPPDATA%\Vexel\thumbs\` — `<hash>.jpg` (frame from the file),
//!   `<hash>-r.jpg` (where you stopped watching), `meta.json` (durations)

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::mpv::{Event, Mpv};

pub const VIDEO_EXTS: &[&str] = &["mkv", "mp4", "m4v", "webm", "avi", "mov", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "vob", "ogv", "3gp", "hevc"];
pub const AUDIO_EXTS: &[&str] = &["mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "wma", "alac", "ape"];
pub const SUB_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "sup", "idx", "smi"];

pub fn is_subtitle(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).is_some_and(|e| SUB_EXTS.contains(&e.as_str()))
}
const MAX_HISTORY: usize = 300;

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `VEXEL_HOME` overrides where everything is kept (portable installs, testing).
fn home_override() -> Option<PathBuf> {
    std::env::var_os("VEXEL_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn data_dir() -> Option<PathBuf> {
    home_override().or_else(|| std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("Vexel")))
}

pub fn cache_dir() -> Option<PathBuf> {
    home_override().map(|h| h.join("thumbs")).or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Vexel").join("thumbs")))
}

/// Case-insensitive identity for a path (Windows paths are case-insensitive).
pub fn key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Thumbnail of the file itself, or (`resume`) a snapshot of where you stopped.
pub fn thumb_path(path: &str, resume: bool) -> Option<PathBuf> {
    cache_dir().map(|d| d.join(format!("{:016x}{}.jpg", fnv(&key(path)), if resume { "-r" } else { "" })))
}

pub fn is_video(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).is_some_and(|e| VIDEO_EXTS.contains(&e.as_str()))
}

/// mpv's media-title is the file name (with extension) when a file has no title tag.
pub fn clean_title(title: &str) -> String {
    match title.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && (VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str()) || AUDIO_EXTS.contains(&ext.to_ascii_lowercase().as_str())) => stem.to_string(),
        _ => title.to_string(),
    }
}

pub fn file_name(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

// ───────────────────────────── History ─────────────────────────────

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub path: String,
    pub title: String,
    pub duration: f64,
    pub position: f64,
    /// Unix seconds.
    pub last_played: i64,
    pub finished: bool,
    /// Track / delay choices made for this file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefs: Option<TrackPrefs>,
}

/// Per-file choices, re-applied when the file is opened again.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TrackPrefs {
    /// mpv track id, or "no" for off. None = automatic.
    #[serde(default)]
    pub sid: Option<String>,
    #[serde(default)]
    pub aid: Option<String>,
    #[serde(default)]
    pub sub_delay: f64,
    #[serde(default)]
    pub audio_delay: f64,
    /// A subtitle file the user loaded by hand (selected when it was chosen).
    #[serde(default)]
    pub sub_file: Option<String>,
}

/// How subtitles look, everywhere.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SubStyle {
    pub preset: usize,
    /// mpv sub-scale.
    pub scale: f64,
    /// Lift above the bottom edge, in % of the screen height.
    pub raise: f64,
    /// Restyle ASS/SSA subtitles too (they normally keep their own look).
    pub override_ass: bool,
}

impl Default for SubStyle {
    fn default() -> Self {
        SubStyle { preset: 0, scale: 1.0, raise: 0.0, override_ass: false }
    }
}

/// Audio extras, everywhere.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioFx {
    /// Dynamic range compression: quieter explosions, louder dialogue.
    pub night: bool,
    pub stereo: bool,
}

impl Entry {
    pub fn progress(&self) -> f32 {
        if self.duration > 0.0 { (self.position / self.duration).clamp(0.0, 1.0) as f32 } else { 0.0 }
    }
    pub fn remaining(&self) -> f64 {
        (self.duration - self.position).max(0.0)
    }
    /// Worth offering to resume: started, not (nearly) done.
    pub fn resumable(&self) -> bool {
        !self.finished && self.duration > 0.0 && self.position > 20.0 && self.remaining() > 20.0
    }
}

/// Counts as watched when less than 5% (at least 30 s) is left.
pub fn is_finished(position: f64, duration: f64) -> bool {
    duration > 0.0 && duration - position < (duration * 0.05).max(30.0).min(duration * 0.5)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Library {
    pub entries: Vec<Entry>,
    pub folders: Vec<String>,
    #[serde(default)]
    pub volume: Option<f64>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub sub_style: SubStyle,
    #[serde(default)]
    pub audio_fx: AudioFx,
    /// Keep voices at their normal pitch when the speed changes.
    #[serde(default = "yes")]
    pub pitch_correction: bool,
    #[serde(default)]
    pub settings: Settings,
    /// Window placement when Vexel last closed (logical points).
    #[serde(default)]
    pub window: Option<WindowState>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub maximized: bool,
}

/// "Episode 2" before "Episode 10": compares digit runs as numbers, the rest case-insensitively.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (na, nb) = (take(&mut a), take(&mut b));
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// The media files before and after `path` in its folder, in natural order.
pub fn siblings(path: &str) -> (Option<String>, Option<String>) {
    let p = Path::new(path);
    let (Some(dir), Some(me)) = (p.parent(), p.file_name().map(|n| n.to_string_lossy().into_owned())) else { return (None, None) };
    let Ok(rd) = std::fs::read_dir(dir) else { return (None, None) };
    let media = |n: &str| {
        let ext = Path::new(n).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        VIDEO_EXTS.contains(&ext.as_str()) || AUDIO_EXTS.contains(&ext.as_str())
    };
    let mut names: Vec<String> = rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| media(n)).collect();
    names.sort_by(|a, b| natural_cmp(a, b));
    let Some(i) = names.iter().position(|n| n.eq_ignore_ascii_case(&me)) else { return (None, None) };
    let at = |j: usize| names.get(j).map(|n| dir.join(n).to_string_lossy().into_owned());
    (i.checked_sub(1).and_then(at), at(i + 1))
}

/// Everything on the Settings page.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// mpv `hwdec`: "auto-safe" (GPU when it's safe), a specific API, or "no" (CPU).
    pub hwdec: String,
    pub resume: bool,
    /// Return to the library when a video finishes (instead of resting on the last frame).
    pub home_at_end: bool,
    /// Seconds the ← / → keys skip.
    pub seek_step: f64,
    /// Seconds without input before the controls hide.
    pub hide_after: f64,
    pub show_remaining: bool,
    pub fullscreen_on_play: bool,
    /// Thumbnail previews when hovering the timeline.
    pub previews: bool,
    /// 0 fast, 1 balanced, 2 high.
    pub quality: u8,
    pub deband: bool,
    /// "png" or "jpg".
    pub shot_format: String,
    pub shot_dir: Option<String>,
    /// mpv `audio-device` name ("auto" = system default).
    pub audio_device: String,
    pub exclusive: bool,
    pub volume_max: f64,
    /// mpv `alang` / `slang` lists ("" = whatever the file prefers).
    pub alang: String,
    pub slang: String,
    /// Turn subtitles on by themselves (otherwise only when you pick a track).
    pub subs_on: bool,
    /// Load "Movie.srt" next to "Movie.mkv" automatically.
    pub sub_files: bool,
    /// Files opened from Explorer go to the running Vexel instead of a new window.
    pub one_window: bool,
    /// When a file ends, count down and play the next one in its folder.
    pub autoplay_next: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hwdec: "auto-safe".into(),
            resume: true,
            home_at_end: false,
            seek_step: 5.0,
            hide_after: 2.5,
            show_remaining: false,
            fullscreen_on_play: false,
            previews: true,
            quality: 1,
            deband: false,
            shot_format: "png".into(),
            shot_dir: None,
            audio_device: "auto".into(),
            exclusive: false,
            volume_max: 150.0,
            alang: String::new(),
            slang: String::new(),
            subs_on: true,
            sub_files: true,
            one_window: true,
            autoplay_next: true,
        }
    }
}

fn yes() -> bool {
    true
}

impl Default for Library {
    fn default() -> Self {
        Library { entries: Vec::new(), folders: Vec::new(), volume: None, muted: false, sub_style: SubStyle::default(), audio_fx: AudioFx::default(), pitch_correction: true, settings: Settings::default(), window: None }
    }
}

impl Library {
    pub fn load() -> Library {
        data_dir()
            .and_then(|d| std::fs::read_to_string(d.join("library.json")).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Atomic save: write a temp file, then rename over the old one.
    pub fn save(&self) {
        let Some(dir) = data_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let Ok(json) = serde_json::to_string_pretty(self) else { return };
        let tmp = dir.join("library.json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("library.json"));
        }
    }

    pub fn get(&self, path: &str) -> Option<&Entry> {
        let k = key(path);
        self.entries.iter().find(|e| key(&e.path) == k)
    }

    /// Records progress for `path` (creating or updating its entry, moving it to the front).
    pub fn record(&mut self, path: &str, title: &str, duration: f64, position: f64) {
        let k = key(path);
        let mut e = match self.entries.iter().position(|e| key(&e.path) == k) {
            Some(i) => self.entries.remove(i),
            None => Entry { path: path.to_string(), ..Default::default() },
        };
        if !title.is_empty() {
            e.title = clean_title(title);
        }
        if duration > 0.0 {
            e.duration = duration;
        }
        e.position = position.max(0.0);
        e.finished = is_finished(e.position, e.duration);
        e.last_played = now_secs();
        self.entries.insert(0, e);
        self.entries.truncate(MAX_HISTORY);
    }

    /// Stores (or clears, when all default) the per-file choices for `path`, if it's in history.
    pub fn set_prefs(&mut self, path: &str, prefs: &TrackPrefs) {
        let k = key(path);
        if let Some(e) = self.entries.iter_mut().find(|e| key(&e.path) == k) {
            e.prefs = (*prefs != TrackPrefs::default()).then(|| prefs.clone());
        }
    }

    pub fn prefs(&self, path: &str) -> TrackPrefs {
        self.get(path).and_then(|e| e.prefs.clone()).unwrap_or_default()
    }

    pub fn resume_point(&self, path: &str) -> Option<f64> {
        self.get(path).filter(|e| e.resumable()).map(|e| e.position)
    }

    pub fn forget(&mut self, path: &str) {
        let k = key(path);
        self.entries.retain(|e| key(&e.path) != k);
    }

    pub fn continue_watching(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.resumable()).collect()
    }
}

// ───────────────────────────── Folder scan ─────────────────────────────

#[derive(Clone, Debug)]
pub struct MediaFile {
    pub path: String,
    pub name: String,
    pub folder: String,
    /// Unix seconds.
    pub modified: i64,
}

#[derive(Default)]
pub struct ScanState {
    pub files: Vec<MediaFile>,
    pub busy: bool,
    /// Folders changed while a scan was running: scan again with these.
    pending: Option<Vec<String>>,
}

pub type SharedScan = Arc<Mutex<ScanState>>;

const SKIP_DIRS: &[&str] = &["$recycle.bin", "system volume information", "node_modules", ".git", "windows", "appdata"];

fn walk(dir: &Path, depth: u32, out: &mut Vec<MediaFile>, root_label: &str) {
    if depth > 6 || out.len() >= 20_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if !name.starts_with('.') && !SKIP_DIRS.contains(&name.to_lowercase().as_str()) {
                walk(&path, depth + 1, out, root_label);
            }
        } else if ft.is_file() && is_video(&path) {
            let modified = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            out.push(MediaFile {
                name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name),
                folder: path.parent().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| root_label.to_string()),
                path: path.to_string_lossy().into_owned(),
                modified,
            });
        }
    }
}

/// Rescans `folders` on a worker thread; newest files first.
pub fn scan(folders: Vec<String>, state: SharedScan, ctx: egui::Context) {
    {
        let mut s = state.lock().unwrap();
        if s.busy {
            s.pending = Some(folders);
            return;
        }
        s.busy = true;
    }
    std::thread::Builder::new()
        .name("vexel-scan".into())
        .spawn(move || {
            let mut folders = folders;
            loop {
                let mut files = Vec::new();
                for f in &folders {
                    let p = Path::new(f);
                    let label = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| f.clone());
                    walk(p, 0, &mut files, &label);
                }
                let mut seen = HashSet::new();
                files.retain(|m| seen.insert(key(&m.path)));
                files.sort_by_key(|m| std::cmp::Reverse(m.modified));
                let mut s = state.lock().unwrap();
                if let Some(next) = s.pending.take() {
                    folders = next;
                    continue;
                }
                s.files = files;
                s.busy = false;
                ctx.request_repaint();
                break;
            }
        })
        .expect("spawn scan thread");
}

// ───────────────────────────── Thumbnails ─────────────────────────────

pub enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    Missing,
}

enum Job {
    /// Decode an existing jpg.
    Load { id: String, file: PathBuf },
    /// Grab a frame from the media with the hidden mpv, then decode it.
    Make { id: String, media: String, out: PathBuf },
}

struct Done {
    id: String,
    image: Option<egui::ColorImage>,
}

/// Thumbnail cache: textures for the UI, a worker thread that makes / decodes them.
pub struct Thumbs {
    textures: HashMap<String, Thumb>,
    queue: Arc<(Mutex<VecDeque<Job>>, Condvar)>,
    rx: Receiver<Done>,
    durations: Arc<Mutex<HashMap<String, f64>>>,
}

impl Thumbs {
    pub fn new(ctx: &egui::Context) -> Thumbs {
        let queue: Arc<(Mutex<VecDeque<Job>>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        let durations: Arc<Mutex<HashMap<String, f64>>> = Arc::new(Mutex::new(
            cache_dir().and_then(|d| std::fs::read_to_string(d.join("meta.json")).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
        ));
        let (q, d, c) = (queue.clone(), durations.clone(), ctx.clone());
        std::thread::Builder::new().name("vexel-thumbs".into()).spawn(move || worker(q, tx, d, c)).expect("spawn thumbnail thread");
        Thumbs { textures: HashMap::new(), queue, rx, durations }
    }

    /// Uploads finished thumbnails; call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.rx.try_recv() {
            let t = match done.image {
                Some(img) => Thumb::Ready(ctx.load_texture(format!("thumb-{}", done.id), img, egui::TextureOptions::LINEAR)),
                None => Thumb::Missing,
            };
            self.textures.insert(done.id, t);
        }
    }

    /// The thumbnail for `path` (a resume snapshot if `resume` and one exists), queuing work if needed.
    pub fn get(&mut self, path: &str, resume: bool) -> Option<&egui::TextureHandle> {
        let base = key(path);
        let resume_id = format!("{base}-r");
        if resume && !self.textures.contains_key(&resume_id) {
            match thumb_path(path, true).filter(|p| p.exists()) {
                Some(file) => {
                    self.textures.insert(resume_id.clone(), Thumb::Loading);
                    self.push(Job::Load { id: resume_id.clone(), file }, true);
                }
                None => {
                    self.textures.insert(resume_id.clone(), Thumb::Missing);
                }
            }
        }
        // Use the snapshot when it's ready; fall back to the file's own thumbnail
        // only when there is no snapshot at all (avoids flicker while it loads).
        let use_resume = resume && !matches!(self.textures.get(&resume_id), Some(Thumb::Missing));
        if !use_resume && !self.textures.contains_key(&base) {
            self.textures.insert(base.clone(), Thumb::Loading);
            match thumb_path(path, false) {
                Some(file) if file.exists() => self.push(Job::Load { id: base.clone(), file }, true),
                Some(out) => self.push(Job::Make { id: base.clone(), media: path.to_string(), out }, false),
                None => {
                    self.textures.insert(base.clone(), Thumb::Missing);
                }
            }
        }
        match self.textures.get(if use_resume { &resume_id } else { &base }) {
            Some(Thumb::Ready(t)) => Some(t),
            _ => None,
        }
    }

    /// Forget a cached resume snapshot so the next `get` reloads it (after a new screenshot).
    pub fn refresh_resume(&mut self, path: &str) {
        self.textures.remove(&format!("{}-r", key(path)));
    }

    pub fn duration(&self, path: &str) -> Option<f64> {
        self.durations.lock().unwrap().get(&key(path)).copied()
    }

    /// Loads jump the queue (cheap); new frame grabs wait their turn.
    fn push(&self, job: Job, front: bool) {
        let (lock, cv) = &*self.queue;
        let mut q = lock.lock().unwrap();
        if front { q.push_front(job) } else { q.push_back(job) }
        cv.notify_one();
    }
}

fn decode(file: &Path) -> Option<egui::ColorImage> {
    let img = image::open(file).ok()?;
    let img = if img.width() > 480 { img.thumbnail(480, 480 * img.height() / img.width().max(1)) } else { img };
    let rgba = img.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

const THUMB_OPTS: &[(&str, &str)] = &[
    ("vo", "image"),
    ("vo-image-format", "jpg"),
    ("vo-image-jpeg-quality", "82"),
    ("frames", "1"),
    ("start", "25%"),
    ("ao", "null"),
    ("aid", "no"),
    ("sid", "no"),
    ("hwdec", "no"),
    ("vf", "scale=480:-2"),
    ("config", "no"),
    ("terminal", "no"),
    ("msg-level", "all=no"),
    ("idle", "yes"),
    ("ytdl", "no"),
    ("load-scripts", "no"),
    ("sub-auto", "no"),
    ("audio-file-auto", "no"),
    ("hr-seek", "no"),
];

fn worker(queue: Arc<(Mutex<VecDeque<Job>>, Condvar)>, tx: Sender<Done>, durations: Arc<Mutex<HashMap<String, f64>>>, ctx: egui::Context) {
    let mut mpv: Option<Mpv> = None;
    let Some(cache) = cache_dir() else { return };
    let _ = std::fs::create_dir_all(&cache);
    let scratch = cache.join("tmp");
    loop {
        let job = {
            let (lock, cv) = &*queue;
            let mut q = lock.lock().unwrap();
            while q.is_empty() {
                q = cv.wait(q).unwrap();
            }
            // Loads (cheap, pushed to the front) first; then the most recently requested
            // grab, so whatever is on screen now beats cards scrolled past long ago.
            if matches!(q.front(), Some(Job::Load { .. })) { q.pop_front().unwrap() } else { q.pop_back().unwrap() }
        };
        let done = match job {
            Job::Load { id, file } => Done { id, image: decode(&file) },
            Job::Make { id, media, out } => {
                if mpv.is_none() {
                    let mut opts = THUMB_OPTS.to_vec();
                    let dir = scratch.to_string_lossy().into_owned();
                    opts.push(("vo-image-outdir", &dir));
                    mpv = Mpv::headless(&opts).ok();
                }
                let (image, duration) = match &mpv {
                    Some(m) => grab(m, &media, &scratch, &out),
                    None => (None, None),
                };
                if let Some(d) = duration {
                    let mut map = durations.lock().unwrap();
                    map.insert(key(&media), d);
                    if let Ok(json) = serde_json::to_string(&*map) {
                        let _ = std::fs::write(cache.join("meta.json"), json);
                    }
                }
                Done { id, image }
            }
        };
        if tx.send(done).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// One frame (25% in) via mpv's image output, moved to `out`; also reports the duration.
fn grab(m: &Mpv, media: &str, scratch: &Path, out: &Path) -> (Option<egui::ColorImage>, Option<f64>) {
    let _ = std::fs::create_dir_all(scratch);
    if let Ok(rd) = std::fs::read_dir(scratch) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    if m.command(&["loadfile", media, "replace"]).is_err() {
        return (None, None);
    }
    let mut duration = None;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now()).as_secs_f64();
        if left <= 0.0 {
            // Stop, and swallow the resulting EndFile so it can't end the next grab early.
            let _ = m.command(&["stop"]);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while std::time::Instant::now() < until {
                if let Some(Event::EndFile { .. }) = m.wait_event(0.5) {
                    break;
                }
            }
            break;
        }
        match m.wait_event(left) {
            Some(Event::FileLoaded) => duration = m.get_f64("duration").filter(|d| *d > 0.0),
            Some(Event::EndFile { .. }) => break,
            _ => {}
        }
    }
    let frame = std::fs::read_dir(scratch).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "jpg")));
    let image = frame.and_then(|f| {
        let _ = std::fs::rename(&f, out);
        decode(out)
    });
    (image, duration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["Ep 10.mkv", "ep 2.mkv", "Ep 1.mkv", "Bonus.mkv", "Ep 02b.mkv"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["Bonus.mkv", "Ep 1.mkv", "ep 2.mkv", "Ep 02b.mkv", "Ep 10.mkv"]);
        let dir = std::env::temp_dir().join(format!("vexel-sib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["S01E01.mkv", "S01E02.mkv", "S01E10.mkv", "notes.txt", "S01E02.srt"] {
            std::fs::write(dir.join(n), b"").unwrap();
        }
        let mid = dir.join("S01E02.mkv").to_string_lossy().into_owned();
        let (prev, next) = siblings(&mid);
        assert!(prev.unwrap().ends_with("S01E01.mkv"));
        assert!(next.unwrap().ends_with("S01E10.mkv"));
        let last = dir.join("S01E10.mkv").to_string_lossy().into_owned();
        assert_eq!(siblings(&last).1, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn titles_and_progress() {
        assert_eq!(clean_title("Nebula Drift (2024).mkv"), "Nebula Drift (2024)");
        assert_eq!(clean_title("Dr. Strange"), "Dr. Strange");
        assert_eq!(clean_title("Movie.Name.2024.1080p.MP4"), "Movie.Name.2024.1080p");
        // 2 h film: done with < 6 min left; 3 min clip: done with < 30 s left.
        assert!(is_finished(7000.0, 7200.0));
        assert!(!is_finished(6500.0, 7200.0));
        assert!(is_finished(160.0, 180.0));
        assert!(!is_finished(100.0, 180.0));
        let mut lib = Library::default();
        lib.record("C:\\A\\film.mkv", "film.mkv", 7200.0, 1200.0);
        lib.record("c:/a/FILM.mkv", "", 0.0, 1500.0);
        assert_eq!(lib.entries.len(), 1, "same file, different case/slashes");
        assert_eq!(lib.entries[0].title, "film");
        assert_eq!(lib.resume_point("C:\\A\\film.mkv"), Some(1500.0));
        lib.record("C:\\A\\film.mkv", "", 0.0, 7150.0);
        assert_eq!(lib.resume_point("C:\\A\\film.mkv"), None, "finished films don't resume");
    }
}
