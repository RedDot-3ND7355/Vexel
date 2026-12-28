//! Packs the app into setup, and gives setup the app's icon, version and manifest.
//!
//! `SETUP_PAYLOAD` is the folder to install (everything in it, subfolders too;
//! build-setup.ps1 makes it). Without it setup is built empty and says so when
//! run. The icon is the app's own, drawn by ../src/icon_art.rs; the version is
//! the app's, from ../Cargo.toml.

#[path = "src/pack.rs"]
mod pack;

include!("../src/icon_art.rs");

use std::io::Write;
use std::path::{Path, PathBuf};

const ICO_SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];

/// .ico with one 32-bpp BMP image per size (alpha channel, empty AND mask).
fn ico_bytes() -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = ICO_SIZES.iter().map(|&s| (s, bmp_entry(s))).collect();
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, data) in &images {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &images {
        out.extend_from_slice(data);
    }
    out
}

fn bmp_entry(size: u32) -> Vec<u8> {
    let rgba = icon_rgba(size);
    let mask_row = size.div_ceil(32) * 4;
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(size as i32).to_le_bytes());
    v.extend_from_slice(&(size as i32 * 2).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&(size * size * 4 + mask_row * size).to_le_bytes());
    v.extend_from_slice(&[0u8; 16]);
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    v.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
    v
}

/// Every file under `dir`, as ('/'-separated relative path, full path), sorted.
fn files(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("SETUP_PAYLOAD: can't read {}: {e}", dir.display()))
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        if path.is_dir() {
            files(&path, &r, out);
        } else {
            out.push((r, path));
        }
    }
}

fn app_version(root: &Path) -> String {
    let toml = std::fs::read_to_string(root.join("../Cargo.toml")).unwrap_or_default();
    toml.lines()
        .find_map(|l| l.trim().strip_prefix("version").map(|v| v.trim_start_matches([' ', '=']).trim().trim_matches('"').to_string()))
        .unwrap_or_else(|| "0.0.0".into())
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=SETUP_PAYLOAD");
    println!("cargo:rerun-if-changed=../src/icon_art.rs");
    println!("cargo:rerun-if-changed=../Cargo.toml");
    println!("cargo:rerun-if-changed=res");

    // The payload.
    let mut list = Vec::new();
    if let Some(dir) = std::env::var_os("SETUP_PAYLOAD").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        println!("cargo:rerun-if-changed={}", dir.display());
        files(&dir, "", &mut list);
    }
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    let mut total = 0u64;
    for (rel, path) in &list {
        println!("cargo:rerun-if-changed={}", path.display());
        let data = std::fs::read(path).unwrap_or_else(|e| panic!("SETUP_PAYLOAD: {}: {e}", path.display()));
        total += data.len() as u64;
        pack::write_entry(&mut enc, rel, &data).unwrap();
    }
    let bytes = if list.is_empty() { Vec::new() } else { enc.finish().unwrap() };
    std::fs::File::create(out.join("payload.deflate")).unwrap().write_all(&bytes).unwrap();
    let names: Vec<&str> = list.iter().map(|(r, _)| r.as_str()).collect();
    println!("cargo:rustc-env=SETUP_PAYLOAD_SIZE={total}");
    println!("cargo:rustc-env=SETUP_PAYLOAD_FILES={}", names.join("|"));

    // The app's icon: for the window and title bar, and on Setup.exe.
    std::fs::write(out.join("icon-64.rgba"), icon_rgba(64)).unwrap();
    let ico = out.join("setup.ico");
    std::fs::write(&ico, ico_bytes()).unwrap();

    let version = app_version(&root);
    println!("cargo:rustc-env=SETUP_APP_VERSION={version}");
    let name = std::env::var("CARGO_PKG_DESCRIPTION").unwrap_or_default();
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let (a, b, c) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
    // Release setup asks for admin if the app needs it; debug builds never do.
    let manifest = if std::env::var("PROFILE").as_deref() == Ok("release") { "setup.manifest" } else { "setup-debug.manifest" };
    let rc = format!(
        r#"1 ICON "{ico}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{name}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "{name}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = fwd(&ico),
        manifest = fwd(&root.join("res").join(manifest)),
    );
    let rc_path = out.join("setup.rc");
    std::fs::write(&rc_path, rc).unwrap();
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed Windows resources");
}
