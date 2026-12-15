//! One window: a second launch (Explorer "Open with", double-clicking a file) hands
//! its file to the running Vexel over a named pipe and exits.
//!
//! The pipe is per user (and per `VEXEL_HOME`, so test profiles stay apart), rejects
//! remote clients, and keeps Windows' default pipe security: only the creating user
//! (plus SYSTEM/admins) may write to it.

use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use eframe::egui;

type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1isize as Handle;
const PIPE_ACCESS_INBOUND: u32 = 0x1;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x8;
const ERROR_PIPE_CONNECTED: i32 = 535;
const ERROR_PIPE_BUSY: i32 = 231;
const ASFW_ANY: u32 = u32::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(name: *const u16, open_mode: u32, pipe_mode: u32, max_instances: u32, out_size: u32, in_size: u32, timeout: u32, sa: *mut c_void) -> Handle;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut c_void) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn AllowSetForegroundWindow(pid: u32) -> i32;
}

fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    // Different VEXEL_HOME profiles are different "apps".
    let home = std::env::var("VEXEL_HOME").unwrap_or_default();
    let tag = home.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let user: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!(r"\\.\pipe\vexel-open-{user}-{tag:016x}")
}

/// Hands `file` (or just "come to the front" when None) to a running Vexel.
/// Returns false when there's none, so this process should open its own window.
pub fn send_to_running(file: Option<&str>) -> bool {
    let name = pipe_name();
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(&name) {
            Ok(mut pipe) => {
                // Let the running window take the foreground (we were just launched by the user, so we may).
                // SAFETY: plain Win32 call.
                unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                return pipe.write_all(file.unwrap_or("").as_bytes()).is_ok();
            }
            // Between two clients the server is re-arming the pipe: try again shortly.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
    false
}

/// Starts listening for files from later launches; each arrives on the receiver ("" = just focus).
/// If another Vexel already owns the pipe, nothing ever arrives.
pub fn listen(ctx: egui::Context) -> Receiver<String> {
    let (tx, rx) = channel();
    let wide: Vec<u16> = pipe_name().encode_utf16().chain(Some(0)).collect();
    let _ = std::thread::Builder::new().name("vexel-instance".into()).spawn(move || {
        loop {
            // SAFETY: valid NUL-terminated name; default security attributes.
            let h = unsafe { CreateNamedPipeW(wide.as_ptr(), PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 64 * 1024, 0, std::ptr::null_mut()) };
            if h == INVALID_HANDLE || h.is_null() {
                return; // another Vexel is the one window
            }
            // SAFETY: h is a fresh pipe handle we own; File closes it on drop.
            let mut pipe = unsafe { std::fs::File::from_raw_handle(h) };
            // SAFETY: synchronous connect on our own handle.
            let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0 || std::io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED);
            if !connected {
                continue;
            }
            let mut buf = Vec::new();
            // Paths only: anything bigger than a long path isn't ours.
            let _ = (&mut pipe).take(64 * 1024).read_to_end(&mut buf);
            drop(pipe);
            let Ok(msg) = String::from_utf8(buf) else { continue };
            if tx.send(msg).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    rx
}
