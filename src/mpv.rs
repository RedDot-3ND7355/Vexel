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
const EVENT_VIDEO_RECONFIG: c_int = 17;
const EVENT_PROPERTY_CHANGE: c_int = 22;

const RENDER_PARAM_INVALID: c_int = 0;
const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const RENDER_PARAM_OPENGL_FBO: c_int = 3;
const RENDER_PARAM_FLIP_Y: c_int = 4;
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

impl Mpv {
    pub fn new(ctx: &egui::Context) -> Result<Mpv, String> {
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
            let wake = Box::into_raw(Box::new(ctx.clone()));
            let mpv = Mpv { api, h, wake };
            for (k, v) in [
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
                ("ytdl", "no"),
                ("volume-max", "150"),
                ("audio-client-name", "Vexel"),
                ("background-color", "#000000"),
                ("sub-auto", "fuzzy"),
                ("audio-file-auto", "fuzzy"),
                ("screenshot-directory", "~~desktop/"),
            ] {
                mpv.set_option(k, v);
            }
            let rc = (mpv.api.initialize)(mpv.h);
            if rc < 0 {
                return Err(format!("libmpv failed to initialise: {}", mpv.error(rc)));
            }
            (mpv.api.set_wakeup_callback)(mpv.h, Some(wake_egui), mpv.wake as *mut c_void);
            for (i, (name, fmt)) in OBSERVED.iter().enumerate() {
                let n = cstr(name);
                (mpv.api.observe_property)(mpv.h, i as u64, n.as_ptr(), *fmt);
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

    /// Drains pending events without blocking.
    pub fn events(&self) -> Vec<Event> {
        let mut out = Vec::new();
        loop {
            // SAFETY: timeout 0 = non-blocking; the event stays valid until the next wait_event call.
            let ev = unsafe { &*(self.api.wait_event)(self.h, 0.0) };
            match ev.event_id {
                EVENT_NONE => break,
                EVENT_SHUTDOWN => out.push(Event::Shutdown),
                EVENT_START_FILE => out.push(Event::StartFile),
                EVENT_FILE_LOADED => out.push(Event::FileLoaded),
                EVENT_VIDEO_RECONFIG => out.push(Event::VideoReconfig),
                EVENT_END_FILE if !ev.data.is_null() => {
                    // SAFETY: END_FILE carries mpv_event_end_file.
                    let e = unsafe { &*(ev.data as *const RawEndFile) };
                    out.push(Event::EndFile { reason: e.reason, error: (e.reason == 4).then(|| self.error(e.error)) });
                }
                EVENT_PROPERTY_CHANGE if !ev.data.is_null() => {
                    let Some((name, _)) = OBSERVED.get(ev.reply_userdata as usize) else { continue };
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
                    out.push(Event::Property(name, value));
                }
                _ => {}
            }
        }
        out
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: clear the callback before freeing its data; then destroy the core.
        unsafe {
            (self.api.set_wakeup_callback)(self.h, None, std::ptr::null_mut());
            (self.api.terminate_destroy)(self.h);
            drop(Box::from_raw(self.wake));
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
            let mut params = [
                RenderParam { ty: RENDER_PARAM_OPENGL_FBO, data: &mut fbo as *mut _ as *mut c_void },
                RenderParam { ty: RENDER_PARAM_FLIP_Y, data: &mut flip as *mut _ as *mut c_void },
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
