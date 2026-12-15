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
