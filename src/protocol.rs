//! The `vexel://` link type. The browser extension hands streams over as
//! `vexel://play?url=…&referer=…`; Windows starts Vexel with the link (or a running Vexel
//! gets it through [`crate::instance`]), and [`crate::library::parse_vexel_link`] reads it.

use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const KEY: &str = r"Software\Classes\vexel";

/// Makes `vexel://` links open this vexel.exe (per user, no admin needed). Only writes
/// when the registration is missing or points somewhere else (Vexel was moved).
#[cfg_attr(debug_assertions, allow(dead_code))]
pub fn register() {
    let Ok(exe) = std::env::current_exe() else { return };
    let command = format!("\"{}\" \"%1\"", exe.display());
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let current = hkcu.open_subkey(format!(r"{KEY}\shell\open\command")).and_then(|k| k.get_value::<String, _>(""));
    if current.is_ok_and(|c| c == command) {
        return;
    }
    let write = || -> std::io::Result<()> {
        let (root, _) = hkcu.create_subkey(KEY)?;
        root.set_value("", &"URL:Vexel stream link")?;
        root.set_value("URL Protocol", &"")?;
        root.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{}\",0", exe.display()))?;
        root.create_subkey(r"shell\open\command")?.0.set_value("", &command)?;
        Ok(())
    };
    let _ = write();
}

/// Vexel Setup's entry in Settings → Apps. The built-in updater swaps the files without
/// Setup, so a Vexel started from the installed folder keeps the version shown there
/// current. Does nothing for a copy that wasn't installed (or runs from elsewhere).
#[cfg_attr(debug_assertions, allow(dead_code))]
pub fn sync_installed_version() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Vexel",
        winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
    ) else {
        return;
    };
    let same_dir = key
        .get_value::<String, _>("InstallLocation")
        .is_ok_and(|l| l.trim_end_matches('\\').eq_ignore_ascii_case(dir.to_string_lossy().trim_end_matches('\\')));
    let version = env!("CARGO_PKG_VERSION");
    if same_dir && key.get_value::<String, _>("DisplayVersion").ok().as_deref() != Some(version) {
        let _ = key.set_value("DisplayVersion", &version);
    }
}
