//! What every app's setup does the same way: unpack the files, make sure the
//! Visual C++ runtime is there, make shortcuts, close a running copy, and
//! clean up after itself when uninstalling. (install.rs has this app's steps.)

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use crate::pack;

/// The app's files, packed and deflated by build.rs.
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.deflate"));
const PAYLOAD_SIZE: &str = env!("SETUP_PAYLOAD_SIZE");
/// The packed files' paths, '|'-separated.
const PAYLOAD_FILES: &str = env!("SETUP_PAYLOAD_FILES");
/// The app's version (setup's is the same).
pub const VERSION: &str = env!("SETUP_APP_VERSION");

pub fn payload_size() -> u64 {
    PAYLOAD_SIZE.parse().unwrap_or(0)
}

pub fn payload_ok() -> bool {
    !PAYLOAD.is_empty() && payload_size() > 0
}

/// The installed files, relative to the install folder ('/'-separated).
pub fn payload_files() -> impl Iterator<Item = &'static str> {
    PAYLOAD_FILES.split('|').filter(|f| !f.is_empty())
}

#[derive(Default)]
pub struct Progress {
    /// 0..=100.
    pub pct: f32,
    /// Which of the four steps is running.
    pub step: usize,
    pub done: bool,
    pub error: Option<String>,
    /// Something worth mentioning that didn't stop setup.
    pub note: Option<String>,
    /// A step's name, once it's known how it went (else brand's).
    pub label: [Option<String>; 4],
}

pub type Shared = Arc<Mutex<Progress>>;

pub fn set(p: &Shared, pct: f32, step: usize) {
    if let Ok(mut g) = p.lock() {
        g.pct = pct;
        g.step = step;
    }
}

pub fn note(p: &Shared, text: String) {
    if let Ok(mut g) = p.lock() {
        g.note = Some(match g.note.take() {
            Some(n) => format!("{n}\n{text}"),
            None => text,
        });
    }
}

pub fn label(p: &Shared, step: usize, text: &str) {
    if let Ok(mut g) = p.lock() {
        g.label[step] = Some(text.to_string());
    }
}

/// The installer thread's ending: done, or failed with `result`'s error.
pub fn end(p: &Shared, result: Result<(), String>) {
    if let Ok(mut g) = p.lock() {
        match result {
            Ok(()) => {
                g.pct = 100.0;
                g.done = true;
            }
            Err(e) => g.error = Some(e),
        }
    }
}

/// A program run without a console window flashing up.
pub fn quiet(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(program);
    c.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    c
}

pub fn powershell(script: &str) -> bool {
    quiet("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .status()
        .is_ok_and(|s| s.success())
}

pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// This user's Start menu programs.
#[allow(dead_code)]
pub fn start_menu() -> Option<PathBuf> {
    env_dir("APPDATA").map(|a| a.join("Microsoft\\Windows\\Start Menu\\Programs"))
}

/// Everyone's Start menu programs.
#[allow(dead_code)]
pub fn common_start_menu() -> Option<PathBuf> {
    env_dir("ProgramData").map(|a| a.join("Microsoft\\Windows\\Start Menu\\Programs"))
}

pub fn desktop() -> Option<PathBuf> {
    env_dir("USERPROFILE").map(|u| u.join("Desktop"))
}

#[allow(dead_code)]
pub fn public_desktop() -> Option<PathBuf> {
    env_dir("PUBLIC").map(|u| u.join("Desktop"))
}

pub fn shortcut(link: &Path, target: &Path, description: &str) -> bool {
    let dir = target.parent().unwrap_or(Path::new("C:\\"));
    powershell(&format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath={}; $s.WorkingDirectory={}; $s.IconLocation={}; $s.Description={}; $s.Save()",
        ps_quote(&link.to_string_lossy()),
        ps_quote(&target.to_string_lossy()),
        ps_quote(&dir.to_string_lossy()),
        ps_quote(&format!("{},0", target.to_string_lossy())),
        ps_quote(description),
    ))
}

/// Close the app if it's running from `exe` (only that copy: one started from
/// somewhere else, like a build folder, is left alone).
pub fn close_running(exe: &Path) {
    let name = exe.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    powershell(&format!(
        "Get-Process -Name {} -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq {} }} | ForEach-Object {{ $_.Kill(); $_.WaitForExit(5000) | Out-Null }}",
        ps_quote(&name),
        ps_quote(&exe.to_string_lossy()),
    ));
}

pub fn vc_runtime_present() -> bool {
    let sys = env_dir("SystemRoot").unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"]
        .iter()
        .all(|f| sys.join("System32").join(f).exists())
}

/// Download Microsoft's Visual C++ runtime installer and run it (it asks
/// Windows for permission itself).
pub fn install_vc_runtime() -> Result<(), String> {
    let url = "https://aka.ms/vs/17/release/vc_redist.x64.exe";
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let mut resp = agent.get(url).call().map_err(|e| e.to_string())?;
    let body = resp.body_mut().with_config().limit(256 << 20).read_to_vec().map_err(|e| e.to_string())?;
    let path = std::env::temp_dir().join("setup_vc_redist.x64.exe");
    std::fs::write(&path, body).map_err(|e| e.to_string())?;
    let ok = powershell(&format!(
        "Start-Process -FilePath {} -ArgumentList '/install','/quiet','/norestart' -Verb RunAs -Wait",
        ps_quote(&path.to_string_lossy())
    ));
    let _ = std::fs::remove_file(&path);
    if ok && vc_runtime_present() {
        Ok(())
    } else {
        Err("The Visual C++ runtime wasn't installed".into())
    }
}

/// The runtime step: check, install if missing, and say how it went.
pub fn vc_step(p: &Shared, step: usize) {
    if vc_runtime_present() {
        label(p, step, "Visual C++ runtime · already installed");
        return;
    }
    match install_vc_runtime() {
        Ok(()) => label(p, step, "Visual C++ runtime · installed"),
        Err(e) => {
            label(p, step, "Visual C++ runtime · not installed");
            note(
                p,
                format!(
                    "{e}. If {} doesn't start, install \"Microsoft Visual C++ Redistributable (x64)\" from Microsoft.",
                    crate::brand::NAME
                ),
            );
        }
    }
}

/// Unpack the app into `dir`, moving the bar from `from` to `to` percent. A
/// file Windows won't overwrite because it's in use (a running exe, a loaded
/// DLL) is renamed aside to `*.old` first, as the apps' updaters do.
pub fn extract(dir: &Path, p: &Shared, from: f32, to: f32) -> Result<(), String> {
    if !payload_ok() {
        return Err(format!(
            "This setup was built without {} inside. Download the setup from the latest release.",
            crate::brand::NAME
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let total = payload_size().max(1) as f32;
    let mut written = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    pack::unpack(PAYLOAD, |rel, r, _size| {
        let path = dir.join(rel.replace('/', "\\"));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't create {}: {e}", parent.display()))?;
        }
        let mut out = match std::fs::File::create(&path) {
            Ok(f) => f,
            Err(first) => {
                let old = PathBuf::from(format!("{}.old", path.display()));
                let _ = std::fs::remove_file(&old);
                std::fs::rename(&path, &old)
                    .and_then(|_| std::fs::File::create(&path))
                    .map_err(|_| format!("Couldn't write {} ({first}). Close {} and try again.", path.display(), crate::brand::NAME))?
            }
        };
        loop {
            let n = r.read(&mut buf).map_err(|e| format!("The setup file is damaged ({e}). Download it again."))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
            written += n as u64;
            set(p, from + (to - from) * written as f32 / total, 0);
        }
        Ok(())
    })
}

/// Remove what setup installed into `dir` (and `*.old` leftovers of those
/// files), then the folders it made if they're empty. Never anything else, in
/// case the folder holds other things too.
pub fn remove_files(dir: &Path) {
    let mut folders = Vec::new();
    for rel in payload_files() {
        let path = dir.join(rel.replace('/', "\\"));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}.old", path.display()));
        let mut d = path.parent().map(Path::to_path_buf);
        while let Some(f) = d {
            if f == dir || !f.starts_with(dir) {
                break;
            }
            d = f.parent().map(Path::to_path_buf);
            folders.push(f);
        }
    }
    // Deepest first.
    folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
    folders.dedup();
    for f in folders {
        let _ = std::fs::remove_dir(f);
    }
}

/// The uninstaller runs from the folder it removes: delete it (and the folder,
/// if that's empty now) a moment after it closes.
pub fn remove_self(dir: &Path) {
    use std::os::windows::process::CommandExt;
    let me = std::env::current_exe().unwrap_or_default();
    // Verbatim: cmd doesn't understand the \" Rust would quote the paths with.
    let _ = quiet("cmd")
        .raw_arg(format!(
            "/C ping 127.0.0.1 -n 3 > nul & del /f /q \"{}\" & rmdir /q \"{}\"",
            me.to_string_lossy(),
            dir.to_string_lossy()
        ))
        .spawn();
}

/// Tell Explorer that file types changed (new icons, "Open with").
#[allow(dead_code)]
pub fn associations_changed() {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, a: *const std::ffi::c_void, b: *const std::ffi::c_void);
    }
    // SAFETY: SHCNE_ASSOCCHANGED with no items.
    unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) };
}
