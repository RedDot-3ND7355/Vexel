//! The payload: every file of the app, one after another in a single deflate
//! stream. Each file is `[u32 path length][path, UTF-8, '/' separated]
//! [u64 size][bytes]` (little-endian). build.rs writes it with `write_entry`;
//! setup reads it back with `unpack`. std and flate2 only (build.rs includes
//! this file too).

use std::io::{Read, Write};

/// Append one file to the (uncompressed) stream.
#[allow(dead_code)]
pub fn write_entry(out: &mut impl Write, path: &str, data: &[u8]) -> std::io::Result<()> {
    out.write_all(&(path.len() as u32).to_le_bytes())?;
    out.write_all(path.as_bytes())?;
    out.write_all(&(data.len() as u64).to_le_bytes())?;
    out.write_all(data)
}

/// Unpack `payload` (deflated), calling `each(path, reader, size)` per file;
/// `each` must read exactly `size` bytes.
#[allow(dead_code)]
pub fn unpack(
    payload: &[u8],
    mut each: impl FnMut(&str, &mut dyn Read, u64) -> Result<(), String>,
) -> Result<(), String> {
    let mut dec = flate2::read::DeflateDecoder::new(payload);
    loop {
        let mut len = [0u8; 4];
        match read_full(&mut dec, &mut len)? {
            0 => return Ok(()),
            4 => {}
            _ => return Err("The setup file is damaged (cut short). Download it again.".into()),
        }
        let len = u32::from_le_bytes(len) as usize;
        if len == 0 || len > 4096 {
            return Err("The setup file is damaged. Download it again.".into());
        }
        let mut name = vec![0u8; len];
        dec.read_exact(&mut name).map_err(|e| e.to_string())?;
        let name = String::from_utf8(name).map_err(|_| "The setup file is damaged.".to_string())?;
        // Only plain relative paths: never outside the install folder.
        if name.starts_with('/') || name.contains(':') || name.split('/').any(|p| p.is_empty() || p == "..") {
            return Err(format!("The setup file has a bad path ({name})."));
        }
        let mut size = [0u8; 8];
        dec.read_exact(&mut size).map_err(|e| e.to_string())?;
        let size = u64::from_le_bytes(size);
        let mut part = (&mut dec).take(size);
        each(&name, &mut part, size)?;
        if part.limit() != 0 {
            return Err("The setup file is damaged (a file is cut short).".into());
        }
    }
}

/// Like `read_exact`, but says how much it got (0 at a clean end).
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> Result<usize, String> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        for (p, d) in files {
            write_entry(&mut enc, p, d).unwrap();
        }
        enc.finish().unwrap()
    }

    #[test]
    fn round_trip() {
        let big = vec![7u8; 300_000];
        let files: [(&str, &[u8]); 3] = [("app.exe", b"MZ..."), ("ext/icons/a.png", &big), ("empty.txt", b"")];
        let mut got = Vec::new();
        unpack(&packed(&files), |p, r, size| {
            let mut v = Vec::new();
            r.read_to_end(&mut v).map_err(|e| e.to_string())?;
            assert_eq!(v.len() as u64, size);
            got.push((p.to_string(), v));
            Ok(())
        })
        .unwrap();
        assert_eq!(got.len(), 3);
        for ((p, d), (gp, gd)) in files.iter().zip(&got) {
            assert_eq!((*p, *d), (gp.as_str(), gd.as_slice()));
        }
    }

    #[test]
    fn refuses_paths_outside() {
        for bad in ["../x.exe", "/x", "C:/x", "a//b", "a/../../b"] {
            let r = unpack(&packed(&[(bad, b"x")]), |_, r, _| {
                std::io::copy(r, &mut std::io::sink()).unwrap();
                Ok(())
            });
            assert!(r.is_err(), "{bad} was accepted");
        }
    }

    #[test]
    fn empty_payload_is_nothing() {
        assert!(unpack(&packed(&[]), |_, _, _| panic!("no files")).is_ok());
    }
}
