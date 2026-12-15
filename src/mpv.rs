//! Minimal libmpv binding, loaded at runtime from libmpv-2.dll next to the exe.
//!
//! `Mpv` is the player (commands, properties, events); `Renderer` draws video
//! frames through OpenGL into a texture that egui shows like any image, so our
//! floating UI can sit on top of the video.

use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::sync::Arc;

use eframe::egui;
use eframe::glow::{self, HasContext};
use libloading::Library;

type Handle = *mut c_void;
type Callback = Option<unsafe extern "C" fn(*mut c_void)>;

const FORMAT_NONE: c_int = 0;
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;

const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_START_FILE: c_int = 6;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_COMMAND_REPLY: c_int = 5;
const EVENT_VIDEO_RECONFIG: c_int = 17;
const EVENT_PLAYBACK_RESTART: c_int = 21;
const EVENT_PROPERTY_CHANGE: c_int = 22;

const RENDER_PARAM_INVALID: c_int = 0;
const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const RENDER_PARAM_OPENGL_FBO: c_int = 3;
const RENDER_PARAM_FLIP_Y: c_int = 4;
const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
const RENDER_PARAM_SW_SIZE: c_int = 17;
const RENDER_PARAM_SW_FORMAT: c_int = 18;
const RENDER_PARAM_SW_STRIDE: c_int = 19;
const RENDER_PARAM_SW_POINTER: c_int = 20;
const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawEndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct RenderParam {
    ty: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct OpenGlInitParams {
    get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    ctx: *mut c_void,
}

#[repr(C)]
struct OpenGlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

macro_rules! api {
    ($($name:ident : $ty:ty),* $(,)?) => {
        struct Api {
            _lib: Library,
            $($name: $ty),*
        }
        impl Api {
            /// SAFETY: `lib` must be libmpv; the signatures below match client.h / render.h (API 2.x).
            unsafe fn load(lib: Library) -> Result<Api, String> {
                $(
                    let $name: $ty = unsafe {
                        *lib.get::<$ty>(concat!("mpv_", stringify!($name), "\0").as_bytes())
                            .map_err(|e| format!("libmpv-2.dll has no mpv_{}: {e}", stringify!($name)))?
                    };
                )*
                Ok(Api { _lib: lib, $($name),* })
            }
        }
    };
}

api! {
    client_api_version: unsafe extern "C" fn() -> c_ulong,
    create: unsafe extern "C" fn() -> Handle,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *mut *const c_char) -> c_int,
    command_async: unsafe extern "C" fn(Handle, u64, *mut *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    observe_property: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut RawEvent,
    set_wakeup_callback: unsafe extern "C" fn(Handle, Callback, *mut c_void),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    render_context_create: unsafe extern "C" fn(*mut Handle, Handle, *mut RenderParam) -> c_int,
    render_context_set_update_callback: unsafe extern "C" fn(Handle, Callback, *mut c_void),
    render_context_update: unsafe extern "C" fn(Handle) -> u64,
    render_context_render: unsafe extern "C" fn(Handle, *mut RenderParam) -> c_int,
    render_context_free: unsafe extern "C" fn(Handle),
}

/// A property value from a change event.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Flag(bool),
    Num(f64),
    Str(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    StartFile,
    FileLoaded,
    /// reason: 0 eof, 2 stop, 3 quit, 4 error, 5 redirect; error code when reason is 4.
    EndFile { reason: i32, error: Option<String> },
    VideoReconfig,
    /// A seek (or the start of playback) finished; the new frame is ready.
    PlaybackRestart,
    /// An async command finished (its id).
    CommandReply(u64),
    Property(&'static str, Value),
    Shutdown,
}

/// Properties the UI follows. Lists (chapters, tracks) only notify; the UI re-reads them.
const OBSERVED: &[(&str, c_int)] = &[
    ("time-pos", FORMAT_DOUBLE),
    ("duration", FORMAT_DOUBLE),
    ("pause", FORMAT_FLAG),
    ("volume", FORMAT_DOUBLE),
    ("mute", FORMAT_FLAG),
    ("media-title", FORMAT_STRING),
    ("path", FORMAT_STRING),
    ("idle-active", FORMAT_FLAG),
    ("eof-reached", FORMAT_FLAG),
    ("paused-for-cache", FORMAT_FLAG),
    ("seeking", FORMAT_FLAG),
    ("speed", FORMAT_DOUBLE),
    ("width", FORMAT_INT64),
    ("height", FORMAT_INT64),
    ("chapter", FORMAT_DOUBLE),
    ("chapter-list", FORMAT_NONE),
    ("track-list", FORMAT_NONE),
    ("demuxer-cache-time", FORMAT_DOUBLE),
    ("sub-delay", FORMAT_DOUBLE),
    ("audio-delay", FORMAT_DOUBLE),
    ("ab-loop-a", FORMAT_DOUBLE),
    ("ab-loop-b", FORMAT_DOUBLE),
    ("loop-file", FORMAT_STRING),
];

fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// Wakes egui (from mpv's threads) so the UI drains events / draws the new frame.
unsafe extern "C" fn wake_egui(data: *mut c_void) {
    // SAFETY: `data` is the Box<egui::Context> owned by Mpv / Renderer, freed only after the callback is cleared.
    let ctx = unsafe { &*(data as *const egui::Context) };
    ctx.request_repaint();
}

pub struct Mpv {
    api: Arc<Api>,
    h: Handle,
    wake: *mut egui::Context,
}

// SAFETY: the libmpv client API is thread-safe; `wake` is only read by mpv's callback.
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

fn dll_path() -> std::path::PathBuf {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    exe_dir.join("libmpv-2.dll")
}

/// yt-dlp next to vexel.exe, or on PATH (e.g. installed with `winget install yt-dlp`).
pub fn find_ytdl() -> Option<std::path::PathBuf> {
    let names = ["yt-dlp.exe", "yt-dlp_x86.exe"];
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf()));
    let path_dirs = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    exe_dir.into_iter().chain(path_dirs).flat_map(|d| names.map(|n| d.join(n))).find(|p| p.is_file())
}

/// mpv's yt-dlp settings: where yt-dlp is, and which links skip it. Direct media links
/// (.m3u8, .mp4, …) play straight away with the headers we set, instead of waiting for
/// yt-dlp to start up and then refetch them without those headers.
pub fn ytdl_script_opts(ytdl: Option<&std::path::Path>) -> String {
    // Lua patterns matched against the link without its scheme: the extension ends the
    // path. `[.]` rather than `%.`, as a leading % would read as mpv's %length% quoting.
    let exclude: Vec<String> = crate::library::direct_exts().flat_map(|e| [format!("[.]{e}$"), format!("[.]{e}[?#]")]).collect();
    let mut opts = vec![format!("ytdl_hook-exclude={}", quote(&exclude.join("|")))];
    if let Some(p) = ytdl {
        opts.push(format!("ytdl_hook-ytdl_path={}", quote(&p.display().to_string())));
    }
    opts.join(",")
}

/// mpv's `%length%value` quoting, for option values that may contain commas or `=`.
pub fn quote(v: &str) -> String {
    format!("%{}%{v}", v.len())
}

/// Options for the visible player.
const PLAYER_OPTS: &[(&str, &str)] = &[
    ("vo", "libmpv"),
    ("hwdec", "auto-safe"),
    ("config", "no"),
    ("terminal", "no"),
    ("msg-level", "all=warn"),
    ("idle", "yes"),
    ("keep-open", "yes"),
    ("input-default-bindings", "no"),
    ("input-vo-keyboard", "no"),
    ("osc", "no"),
    ("osd-level", "0"),
    // Web pages (YouTube, Twitch, …) go through yt-dlp when it's installed.
    ("ytdl", "yes"),
    ("volume-max", "150"),
    ("audio-client-name", "Vexel"),
    ("background-color", "#000000"),
    ("sub-auto", "fuzzy"),
    ("audio-file-auto", "fuzzy"),
    ("screenshot-directory", "~~desktop/"),
    ("screenshot-jpeg-quality", "85"),
];

/// One `wait_event` result.
enum Polled {
    Empty,
    Ignored,
    Got(Event),
}

impl Mpv {
    /// The visible player: wakes egui on events and reports [`OBSERVED`] properties.
    pub fn new(ctx: &egui::Context) -> Result<Mpv, String> {
        let script_opts = ytdl_script_opts(find_ytdl().as_deref());
        let mut opts = PLAYER_OPTS.to_vec();
        opts.push(("script-opts", script_opts.as_str()));
        Self::create(&opts, Some(ctx), true)
    }

    /// A hidden instance (e.g. the thumbnailer): no wakeups, no observed properties;
    /// drive it with [`Mpv::wait_event`].
    pub fn headless(opts: &[(&str, &str)]) -> Result<Mpv, String> {
        Self::create(opts, None, false)
    }

    fn create(opts: &[(&str, &str)], ctx: Option<&egui::Context>, observe: bool) -> Result<Mpv, String> {
        let path = dll_path();
        // SAFETY: loading our bundled libmpv; its DllMain has no unusual requirements.
        let lib = unsafe { Library::new(&path) }.map_err(|e| format!("Couldn't load {}: {e}", path.display()))?;
        // SAFETY: lib is libmpv.
        let api = Arc::new(unsafe { Api::load(lib)? });
        // SAFETY: plain calls into libmpv with valid arguments.
        unsafe {
            let major = ((api.client_api_version)() >> 16) & 0xffff;
            if major != 2 {
                return Err(format!("libmpv-2.dll speaks client API {major}.x; Vexel needs 2.x"));
            }
            let h = (api.create)();
            if h.is_null() {
                return Err("libmpv couldn't start (out of memory?)".into());
            }
            let wake = ctx.map_or(std::ptr::null_mut(), |c| Box::into_raw(Box::new(c.clone())));
            let mpv = Mpv { api, h, wake };
            for (k, v) in opts {
                mpv.set_option(k, v);
            }
            let rc = (mpv.api.initialize)(mpv.h);
            if rc < 0 {
                return Err(format!("libmpv failed to initialise: {}", mpv.error(rc)));
            }
            if !mpv.wake.is_null() {
                (mpv.api.set_wakeup_callback)(mpv.h, Some(wake_egui), mpv.wake as *mut c_void);
            }
            if observe {
                for (i, (name, fmt)) in OBSERVED.iter().enumerate() {
                    let n = cstr(name);
                    (mpv.api.observe_property)(mpv.h, i as u64, n.as_ptr(), *fmt);
                }
            }
            Ok(mpv)
        }
    }

    fn error(&self, code: c_int) -> String {
        // SAFETY: mpv_error_string returns a static string.
        unsafe { CStr::from_ptr((self.api.error_string)(code)).to_string_lossy().into_owned() }
    }

    fn set_option(&self, name: &str, value: &str) {
        let (n, v) = (cstr(name), cstr(value));
        // SAFETY: valid handle and NUL-terminated strings.
        unsafe { (self.api.set_option_string)(self.h, n.as_ptr(), v.as_ptr()) };
    }

    /// Runs an mpv command, e.g. `["seek", "10", "relative"]`.
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: NULL-terminated array of valid C strings that outlive the call.
        let rc = unsafe { (self.api.command)(self.h, ptrs.as_mut_ptr()) };
        if rc < 0 { Err(self.error(rc)) } else { Ok(()) }
    }

    /// Runs a command on mpv's side without waiting; `Event::CommandReply(id)` follows.
    pub fn command_async(&self, id: u64, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: mpv copies the arguments before returning.
        let rc = unsafe { (self.api.command_async)(self.h, id, ptrs.as_mut_ptr()) };
        if rc < 0 { Err(self.error(rc)) } else { Ok(()) }
    }

    /// Like [`Mpv::set`], reporting whether mpv accepted it.
    pub fn try_set(&self, name: &str, value: &str) -> bool {
        let (n, v) = (cstr(name), cstr(value));
        // SAFETY: valid handle and NUL-terminated strings.
        unsafe { (self.api.set_property_string)(self.h, n.as_ptr(), v.as_ptr()) >= 0 }
    }

    pub fn set(&self, name: &str, value: &str) {
        let (n, v) = (cstr(name), cstr(value));
        // SAFETY: valid handle and NUL-terminated strings.
        unsafe { (self.api.set_property_string)(self.h, n.as_ptr(), v.as_ptr()) };
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        let n = cstr(name);
        let mut v = 0.0f64;
        // SAFETY: FORMAT_DOUBLE writes one f64 into `v`.
        let rc = unsafe { (self.api.get_property)(self.h, n.as_ptr(), FORMAT_DOUBLE, &mut v as *mut f64 as *mut c_void) };
        (rc >= 0).then_some(v)
    }

    pub fn get_str(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        // SAFETY: returns an mpv-allocated string (or NULL) that we free with mpv_free.
        unsafe {
            let p = (self.api.get_property_string)(self.h, n.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.api.free)(p as *mut c_void);
            Some(s)
        }
    }

    fn poll(&self, timeout: f64) -> Polled {
        // SAFETY: the event stays valid until the next wait_event call on this handle.
        let ev = unsafe { &*(self.api.wait_event)(self.h, timeout) };
        let e = match ev.event_id {
            EVENT_NONE => return Polled::Empty,
            EVENT_SHUTDOWN => Event::Shutdown,
            EVENT_START_FILE => Event::StartFile,
            EVENT_FILE_LOADED => Event::FileLoaded,
            EVENT_VIDEO_RECONFIG => Event::VideoReconfig,
            EVENT_PLAYBACK_RESTART => Event::PlaybackRestart,
            EVENT_COMMAND_REPLY => Event::CommandReply(ev.reply_userdata),
            EVENT_END_FILE if !ev.data.is_null() => {
                // SAFETY: END_FILE carries mpv_event_end_file.
                let e = unsafe { &*(ev.data as *const RawEndFile) };
                Event::EndFile { reason: e.reason, error: (e.reason == 4).then(|| self.error(e.error)) }
            }
            EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                let Some((name, _)) = OBSERVED.get(ev.reply_userdata as usize) else { return Polled::Ignored };
                // SAFETY: PROPERTY_CHANGE carries mpv_event_property; data matches `format`.
                let p = unsafe { &*(ev.data as *const RawProperty) };
                let value = unsafe {
                    match p.format {
                        FORMAT_DOUBLE if !p.data.is_null() => Value::Num(*(p.data as *const f64)),
                        FORMAT_FLAG if !p.data.is_null() => Value::Flag(*(p.data as *const c_int) != 0),
                        FORMAT_INT64 if !p.data.is_null() => Value::Num(*(p.data as *const i64) as f64),
                        FORMAT_STRING if !p.data.is_null() => {
                            let s = *(p.data as *const *const c_char);
                            if s.is_null() { Value::None } else { Value::Str(CStr::from_ptr(s).to_string_lossy().into_owned()) }
                        }
                        _ => Value::None,
                    }
                };
                Event::Property(name, value)
            }
            _ => return Polled::Ignored,
        };
        Polled::Got(e)
    }

    /// Drains pending events without blocking.
    pub fn events(&self) -> Vec<Event> {
        let mut out = Vec::new();
        loop {
            match self.poll(0.0) {
                Polled::Empty => break,
                Polled::Ignored => {}
                Polled::Got(e) => out.push(e),
            }
        }
        out
    }

    /// Waits up to `timeout` seconds for the next event we understand.
    pub fn wait_event(&self, timeout: f64) -> Option<Event> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs_f64(timeout);
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now()).as_secs_f64();
            match self.poll(left) {
                Polled::Got(e) => return Some(e),
                Polled::Empty if left <= 0.0 => return None,
                _ => {}
            }
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: clear the callback before freeing its data; then destroy the core.
        unsafe {
            (self.api.set_wakeup_callback)(self.h, None, std::ptr::null_mut());
            (self.api.terminate_destroy)(self.h);
            if !self.wake.is_null() {
                drop(Box::from_raw(self.wake));
            }
        }
    }
}

// ───────────────────────────── Rendering ─────────────────────────────

#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglGetProcAddress(name: *const c_char) -> *mut c_void;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// GL loader for mpv: wglGetProcAddress for extensions, opengl32.dll for GL 1.1 functions.
unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    // SAFETY: called by mpv on the GL thread with a NUL-terminated name.
    unsafe {
        let p = wglGetProcAddress(name);
        if !p.is_null() && ![1, 2, 3, -1].contains(&(p as isize)) {
            return p;
        }
        let gl = GetModuleHandleA(c"opengl32.dll".as_ptr());
        if gl.is_null() { std::ptr::null_mut() } else { GetProcAddress(gl, name) }
    }
}

/// Renders mpv's video into a GL texture registered with egui.
pub struct Renderer {
    api: Arc<Api>,
    rc: Handle,
    wake: *mut egui::Context,
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    pub texture_id: egui::TextureId,
    size: [i32; 2],
}

impl Renderer {
    /// Must run with eframe's GL context current (inside `App::ui`).
    pub fn new(mpv: &Mpv, gl: &glow::Context, frame: &mut eframe::Frame, ctx: &egui::Context) -> Result<Renderer, String> {
        // SAFETY: GL calls on the current context; mpv render API with valid params.
        unsafe {
            let tex = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            for (k, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, 16, 16, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.bind_texture(glow::TEXTURE_2D, None);

            let mut init = OpenGlInitParams { get_proc_address, ctx: std::ptr::null_mut() };
            let api_type = c"opengl";
            let mut params = [
                RenderParam { ty: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
                RenderParam { ty: RENDER_PARAM_OPENGL_INIT_PARAMS, data: &mut init as *mut _ as *mut c_void },
                RenderParam { ty: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
            ];
            let mut rc: Handle = std::ptr::null_mut();
            let code = (mpv.api.render_context_create)(&mut rc, mpv.h, params.as_mut_ptr());
            if code < 0 {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(tex);
                return Err(format!("Video output failed: {}", mpv.error(code)));
            }
            let wake = Box::into_raw(Box::new(ctx.clone()));
            (mpv.api.render_context_set_update_callback)(rc, Some(wake_egui), wake as *mut c_void);
            let texture_id = frame.register_native_glow_texture(tex);
            Ok(Renderer { api: mpv.api.clone(), rc, wake, fbo, tex, texture_id, size: [16, 16] })
        }
    }

    /// Draws the current video frame at `size` (physical pixels) when mpv has a new one
    /// or the size changed. Returns true when the texture was updated.
    pub fn render(&mut self, gl: &glow::Context, size: [i32; 2]) -> bool {
        let size = [size[0].max(16), size[1].max(16)];
        // SAFETY: GL context is current; rc is a live render context.
        unsafe {
            let flags = (self.api.render_context_update)(self.rc);
            let resized = size != self.size;
            if resized {
                gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size[0], size[1], 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                gl.bind_texture(glow::TEXTURE_2D, None);
                self.size = size;
            }
            if flags & RENDER_UPDATE_FRAME == 0 && !resized {
                return false;
            }
            let mut fbo = OpenGlFbo { fbo: self.fbo.0.get() as c_int, w: size[0], h: size[1], internal_format: 0 };
            let mut flip: c_int = 0;
            // By default mpv sleeps in render() until the frame's display time (up to
            // video-timing-offset, 50 ms). We render on the UI thread, so that would stall
            // every hover, animation and drag once per video frame.
            let mut block: c_int = 0;
            let mut params = [
                RenderParam { ty: RENDER_PARAM_OPENGL_FBO, data: &mut fbo as *mut _ as *mut c_void },
                RenderParam { ty: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
                RenderParam { ty: RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: &mut block as *mut _ as *mut c_void },
                RenderParam { ty: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
            ];
            (self.api.render_context_render)(self.rc, params.as_mut_ptr());
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        true
    }

    /// Frees the render context; call from `App::on_exit` with the GL context current,
    /// before the Mpv it belongs to is dropped.
    pub fn destroy(self, gl: &glow::Context) {
        // SAFETY: clear the callback before freeing its data; GL objects are ours.
        unsafe {
            (self.api.render_context_set_update_callback)(self.rc, None, std::ptr::null_mut());
            (self.api.render_context_free)(self.rc);
            drop(Box::from_raw(self.wake));
            gl.delete_framebuffer(self.fbo);
            // The texture belongs to egui since register_native_glow_texture.
        }
    }
}

// ───────────────────────── Software rendering ─────────────────────────

/// Set by mpv's render-update callback (any thread), consumed by [`SwRenderer::wait_frame`].
struct Signal {
    flag: std::sync::Mutex<bool>,
    cv: std::sync::Condvar,
}

unsafe extern "C" fn sw_update(data: *mut c_void) {
    // SAFETY: `data` is the Arc<Signal> leaked in SwRenderer::new, alive until free.
    let s = unsafe { &*(data as *const Signal) };
    *s.flag.lock().unwrap() = true;
    s.cv.notify_all();
}

/// Renders an mpv instance's video into memory (CPU), for hidden helpers like seek
/// previews. Must be dropped before the [`Mpv`] it was created from.
pub struct SwRenderer {
    api: Arc<Api>,
    rc: Handle,
    signal: *const Signal,
    buf: Vec<u8>,
}

impl SwRenderer {
    pub fn new(mpv: &Mpv) -> Result<SwRenderer, String> {
        let api_type = c"sw";
        let mut params = [
            RenderParam { ty: RENDER_PARAM_API_TYPE, data: api_type.as_ptr() as *mut c_void },
            RenderParam { ty: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        let mut rc: Handle = std::ptr::null_mut();
        // SAFETY: valid handle and a terminated param list.
        let code = unsafe { (mpv.api.render_context_create)(&mut rc, mpv.h, params.as_mut_ptr()) };
        if code < 0 {
            return Err(format!("Software renderer failed: {}", mpv.error(code)));
        }
        let signal = Arc::into_raw(Arc::new(Signal { flag: std::sync::Mutex::new(false), cv: std::sync::Condvar::new() }));
        // SAFETY: rc is live; `signal` outlives the callback (cleared in Drop first).
        unsafe { (mpv.api.render_context_set_update_callback)(rc, Some(sw_update), signal as *mut c_void) };
        Ok(SwRenderer { api: mpv.api.clone(), rc, signal, buf: Vec::new() })
    }

    /// Forgets any frame update mpv announced so far.
    pub fn clear(&self) {
        // SAFETY: signal and rc are live for self's lifetime.
        unsafe {
            *(*self.signal).flag.lock().unwrap() = false;
            (self.api.render_context_update)(self.rc);
        }
    }

    /// Waits until mpv has a new video frame to show (true) or `timeout` passes.
    pub fn wait_frame(&self, timeout: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + timeout;
        // SAFETY: signal and rc are live for self's lifetime.
        let sig = unsafe { &*self.signal };
        let mut flag = sig.flag.lock().unwrap();
        loop {
            if *flag {
                *flag = false;
                // SAFETY: as above; update must be called after every callback.
                if unsafe { (self.api.render_context_update)(self.rc) } & RENDER_UPDATE_FRAME != 0 {
                    return true;
                }
                continue;
            }
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            flag = sig.cv.wait_timeout(flag, left).unwrap().0;
        }
    }

    /// Renders the current frame scaled into `w`×`h` (letterboxed), as RGBA.
    pub fn render(&mut self, w: i32, h: i32) -> Vec<u8> {
        let (w, h) = (w.max(2), h.max(2));
        // Stride and pointer 64-byte aligned for mpv's SIMD paths.
        let stride = ((w as usize * 4) + 63) & !63;
        self.buf.resize(stride * h as usize + 64, 0);
        let off = self.buf.as_ptr().align_offset(64);
        let ptr = self.buf[off..].as_mut_ptr();
        let mut size = [w as c_int, h as c_int];
        let mut stride_v: usize = stride;
        let format = c"rgb0";
        let mut params = [
            RenderParam { ty: RENDER_PARAM_SW_SIZE, data: size.as_mut_ptr() as *mut c_void },
            RenderParam { ty: RENDER_PARAM_SW_FORMAT, data: format.as_ptr() as *mut c_void },
            RenderParam { ty: RENDER_PARAM_SW_STRIDE, data: &mut stride_v as *mut usize as *mut c_void },
            RenderParam { ty: RENDER_PARAM_SW_POINTER, data: ptr as *mut c_void },
            RenderParam { ty: RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        // SAFETY: buffer holds stride*h bytes from `ptr`; params are valid for the call.
        unsafe { (self.api.render_context_render)(self.rc, params.as_mut_ptr()) };
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let row = &self.buf[off + y * stride..off + y * stride + w as usize * 4];
            for px in row.chunks_exact(4) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        out
    }
}

impl Drop for SwRenderer {
    fn drop(&mut self) {
        // SAFETY: stop callbacks before freeing the context and the signal.
        unsafe {
            (self.api.render_context_set_update_callback)(self.rc, None, std::ptr::null_mut());
            (self.api.render_context_free)(self.rc);
            drop(Arc::from_raw(self.signal));
        }
    }
}
