//! Vexel's setup steps. Vexel installs for the current user (no admin) into a
//! folder they can write to, because its built-in updater swaps the files in
//! place (see ../src/update.rs). Setup registers it in Settings → Apps, the
//! vexel:// links its browser extension uses, and, if asked, the media file
//! types (so it shows in "Open with" and Default apps).

use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};

use crate::brand;
use crate::common::{self, Shared, label, note, set};

const EXE: &str = "vexel.exe";
const UNINSTALLER: &str = "Uninstall Vexel.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Vexel";
/// The link type (written by Vexel too, ../src/protocol.rs).
const LINK_KEY: &str = r"Software\Classes\vexel";
/// The file type Vexel's media opens as.
const PROG_ID: &str = "Vexel.Media";
const CAPABILITIES: &str = r"Software\Vexel\Capabilities";
/// Which flag is "launch when setup finishes".
pub const LAUNCH_FLAG: usize = brand::OPT_LAUNCH;

/// The file types Vexel opens (../src/library.rs VIDEO_EXTS and AUDIO_EXTS).
const MEDIA: &[&str] = &[
    "mkv", "mp4", "m4v", "webm", "avi", "mov", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "vob", "ogv", "3gp", "hevc",
    "mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "wma", "alac", "ape",
];

#[derive(Clone)]
pub struct Options {
    pub dir: PathBuf,
    /// brand::INSTALL_OPTS, in order.
    pub flags: Vec<bool>,
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

/// Where Vexel is installed now, from its Settings → Apps entry.
fn registered_dir() -> Option<PathBuf> {
    let l: String = hkcu().open_subkey(UNINSTALL_KEY).ok()?.get_value("InstallLocation").ok()?;
    Some(PathBuf::from(l)).filter(|d| d.join(EXE).exists())
}

/// Where Vexel goes: where it already is, else %LOCALAPPDATA%\Programs\Vexel.
pub fn default_dir() -> PathBuf {
    registered_dir().unwrap_or_else(|| {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\"))
            .join("Programs")
            .join("Vexel")
    })
}

/// Where Vexel is installed (the uninstaller sits in that folder).
pub fn installed_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .filter(|d| d.join(EXE).exists())
        .unwrap_or_else(default_dir)
}

/// The switches' starting positions: brand's, or how an installed Vexel is
/// set up now (reinstalling keeps them).
pub fn initial_flags(uninstall: bool) -> Vec<bool> {
    if uninstall {
        return brand::UNINSTALL_OPTS.iter().map(|o| o.on).collect();
    }
    let mut f: Vec<bool> = brand::INSTALL_OPTS.iter().map(|o| o.on).collect();
    if registered_dir().is_some() {
        f[brand::OPT_DESKTOP] = desktop_link().is_some_and(|l| l.exists());
        f[brand::OPT_FILES] = hkcu().open_subkey(format!(r"Software\Classes\{PROG_ID}")).is_ok();
    }
    f
}

fn start_menu_link() -> Option<PathBuf> {
    common::start_menu().map(|m| m.join("Vexel.lnk"))
}

fn desktop_link() -> Option<PathBuf> {
    common::desktop().map(|d| d.join("Vexel.lnk"))
}

pub fn install(opts: Options, p: Shared) {
    let r = run_install(&opts, &p);
    common::end(&p, r);
}

fn run_install(opts: &Options, p: &Shared) -> Result<(), String> {
    let exe = opts.dir.join(EXE);
    // 1. Copy Vexel. A running Vexel keeps playing: its files are renamed
    //    aside (as its updater does) and it runs the new version next time.
    set(p, 0.0, 0);
    common::extract(&opts.dir, p, 0.0, 60.0)?;

    // 2. Visual C++ runtime.
    set(p, 62.0, 1);
    common::vc_step(p, 1);

    // 3. Shortcuts, and the uninstaller.
    set(p, 80.0, 2);
    let uninstaller = opts.dir.join(UNINSTALLER);
    if let Ok(me) = std::env::current_exe()
        && me != uninstaller
    {
        let _ = std::fs::copy(&me, &uninstaller);
    }
    let desc = "Vexel media player";
    if let Some(link) = start_menu_link() {
        common::shortcut(&link, &exe, desc);
    }
    if let Some(link) = desktop_link() {
        if opts.flags.get(brand::OPT_DESKTOP).copied().unwrap_or(false) {
            common::shortcut(&link, &exe, desc);
        } else {
            let _ = std::fs::remove_file(link);
        }
    }

    // 4. Settings → Apps, vexel:// links, file types.
    set(p, 90.0, 3);
    register(opts, &exe, &uninstaller).map_err(|e| format!("Couldn't register Vexel with Windows: {e}"))?;
    let files = opts.flags.get(brand::OPT_FILES).copied().unwrap_or(false);
    let r = if files { register_media(&exe) } else { unregister_media() };
    if let Err(e) = r {
        note(p, format!("Couldn't register Vexel's file types ({e}). Use \"Open with\" to pick it."));
    }
    common::associations_changed();
    set(p, 100.0, 3);
    Ok(())
}

fn register(opts: &Options, exe: &Path, uninstaller: &Path) -> std::io::Result<()> {
    let (key, _) = hkcu().create_subkey(UNINSTALL_KEY)?;
    let e = exe.to_string_lossy();
    key.set_value("DisplayName", &"Vexel")?;
    key.set_value("DisplayVersion", &common::VERSION)?;
    key.set_value("Publisher", &"Vexel")?;
    key.set_value("DisplayIcon", &format!("{e},0"))?;
    key.set_value("InstallLocation", &opts.dir.to_string_lossy().to_string())?;
    key.set_value("UninstallString", &format!("\"{}\" --uninstall", uninstaller.to_string_lossy()))?;
    key.set_value("URLInfoAbout", &"https://github.com/RedDot-3ND7355/Vexel")?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)?;
    key.set_value("EstimatedSize", &((common::payload_size() / 1024) as u32))?;

    // vexel:// (the same as Vexel writes itself on start).
    let (link, _) = hkcu().create_subkey(LINK_KEY)?;
    link.set_value("", &"URL:Vexel stream link")?;
    link.set_value("URL Protocol", &"")?;
    link.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{e}\",0"))?;
    link.create_subkey(r"shell\open\command")?.0.set_value("", &format!("\"{e}\" \"%1\""))?;
    Ok(())
}

/// Vexel as a media player Windows knows: its file type, "Open with" for
/// each extension, and the Capabilities Default apps lists. (Windows doesn't
/// let a program make itself the default: the user confirms that.)
/// `Applications\vexel.exe` is left alone: Windows makes it when someone
/// picks any vexel.exe in "Open with", and their defaults may point at it.
fn register_media(exe: &Path) -> std::io::Result<()> {
    let e = exe.to_string_lossy();
    let classes = hkcu().create_subkey(r"Software\Classes")?.0;
    let (prog, _) = classes.create_subkey(PROG_ID)?;
    prog.set_value("", &"Vexel media")?;
    prog.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{e}\",0"))?;
    prog.create_subkey(r"shell\open")?.0.set_value("FriendlyAppName", &"Vexel")?;
    prog.create_subkey(r"shell\open\command")?.0.set_value("", &format!("\"{e}\" \"%1\""))?;

    let (caps, _) = hkcu().create_subkey(CAPABILITIES)?;
    caps.set_value("ApplicationName", &"Vexel")?;
    caps.set_value("ApplicationDescription", &"A media player from the future")?;
    caps.set_value("ApplicationIcon", &format!("\"{e}\",0"))?;
    let (assoc, _) = caps.create_subkey("FileAssociations")?;
    for ext in MEDIA {
        let dot = format!(".{ext}");
        classes.create_subkey(format!(r"{dot}\OpenWithProgids"))?.0.set_value(PROG_ID, &"")?;
        assoc.set_value(&dot, &PROG_ID)?;
    }
    hkcu().create_subkey(r"Software\RegisteredApplications")?.0.set_value("Vexel", &CAPABILITIES)?;
    Ok(())
}

/// Undo `register_media` (only those entries: other players' and
/// `Applications\vexel.exe` stay).
fn unregister_media() -> std::io::Result<()> {
    let classes = hkcu().open_subkey_with_flags(r"Software\Classes", KEY_READ | KEY_WRITE)?;
    let _ = classes.delete_subkey_all(PROG_ID);
    for ext in MEDIA {
        if let Ok(k) = classes.open_subkey_with_flags(format!(r".{ext}\OpenWithProgids"), KEY_READ | KEY_WRITE) {
            let _ = k.delete_value(PROG_ID);
        }
    }
    if let Ok(k) = hkcu().open_subkey_with_flags("Software", KEY_READ | KEY_WRITE) {
        let _ = k.delete_subkey_all("Vexel");
    }
    if let Ok(k) = hkcu().open_subkey_with_flags(r"Software\RegisteredApplications", KEY_READ | KEY_WRITE) {
        let _ = k.delete_value("Vexel");
    }
    Ok(())
}

/// After setup: open Default apps on Vexel (Windows asks the user to confirm
/// a default player) and/or start Vexel.
pub fn finish(opts: &Options) {
    if opts.flags.get(brand::OPT_FILES).copied().unwrap_or(false) {
        // `start` hands the settings link to Windows.
        let _ = common::quiet("cmd").args(["/C", "start", "", "ms-settings:defaultapps?registeredAppUser=Vexel"]).spawn();
    }
    if opts.flags.get(brand::OPT_LAUNCH).copied().unwrap_or(false) {
        launch(opts);
    }
}

pub fn launch(opts: &Options) {
    let _ = std::process::Command::new(opts.dir.join(EXE)).current_dir(&opts.dir).spawn();
}

/// `flags`: brand::UNINSTALL_OPTS (remove my data).
pub fn uninstall(dir: PathBuf, flags: Vec<bool>, p: Shared) {
    let exe = dir.join(EXE);
    set(&p, 10.0, 0);
    common::close_running(&exe);

    set(&p, 30.0, 1);
    for link in [start_menu_link(), desktop_link()].into_iter().flatten() {
        let _ = std::fs::remove_file(link);
    }

    set(&p, 55.0, 2);
    let _ = unregister_media();
    // vexel:// only if it's this Vexel's (a copy elsewhere may own it now).
    let ours = hkcu()
        .open_subkey(format!(r"{LINK_KEY}\shell\open\command"))
        .and_then(|k| k.get_value::<String, _>(""))
        .is_ok_and(|c| c.to_lowercase().contains(&exe.to_string_lossy().to_lowercase()));
    if ours && let Ok(k) = hkcu().open_subkey_with_flags(r"Software\Classes", KEY_READ | KEY_WRITE) {
        let _ = k.delete_subkey_all("vexel");
    }
    if let Ok(k) = hkcu().open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Uninstall", KEY_READ | KEY_WRITE) {
        let _ = k.delete_subkey_all("Vexel");
    }
    common::associations_changed();

    set(&p, 75.0, 3);
    common::remove_files(&dir);
    if flags.first().copied().unwrap_or(false) {
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(data) = std::env::var_os(var).map(|a| PathBuf::from(a).join("Vexel"))
                && let Err(e) = std::fs::remove_dir_all(&data)
                && data.exists()
            {
                note(&p, format!("Couldn't remove all of {}: {e}", data.display()));
            }
        }
    }
    label(&p, 3, "Files");
    common::end(&p, Ok(()));
}
