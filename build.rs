// Embeds the app icon, manifest and version info, and puts libmpv-2.dll next
// to the built exe so `cargo run` just works.
//
// The icon is drawn by src/icon_art.rs (same code as the window icon) and written
// as a multi-size .ico into OUT_DIR, so there's no binary to keep in sync.

include!("src/icon_art.rs");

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

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=vendor/libmpv/libmpv-2.dll");

    // libmpv next to the exe: OUT_DIR is target/<profile>/build/<pkg>/out.
    let dll = root.join("vendor").join("libmpv").join("libmpv-2.dll");
    if let Some(profile_dir) = out.ancestors().nth(3) {
        let dest = profile_dir.join("libmpv-2.dll");
        let same = std::fs::metadata(&dest).ok().map(|m| m.len()) == std::fs::metadata(&dll).ok().map(|m| m.len());
        if dll.exists() && !same {
            std::fs::copy(&dll, &dest).expect("copy libmpv-2.dll");
        }
    }

    let ico = out.join("vexel.ico");
    std::fs::write(&ico, ico_bytes()).expect("write icon");

    let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let mut parts = version.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let (a, b, c) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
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
      VALUE "CompanyName", "Vexel"
      VALUE "FileDescription", "Vexel media player"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Vexel"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "vexel.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = fwd(&ico),
        manifest = fwd(&root.join("res").join("vexel.manifest")),
    );
    let rc_path = out.join("vexel.rc");
    std::fs::write(&rc_path, rc).expect("write rc");
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("failed to embed Windows resources");
}
