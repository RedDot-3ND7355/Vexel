// Vexel's icon, drawn in code: a violet → cyan "V" on a dark rounded tile.
// Shared by the window icon and build.rs (which turns it into the exe's .ico),
// so they always match. std only: build.rs pulls this file in with include!().

fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let (cx, cy) = (ax + dx * t, ay + dy * t);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// RGBA, `size`×`size`.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let half = s / 2.0;
    let radius = s * 0.22;
    let (ax, ay, bx, by, cx, cy) = (0.25 * s, 0.29 * s, 0.5 * s, 0.75 * s, 0.75 * s, 0.29 * s);
    let thick = (s * 0.085).max(1.1);
    let bg = [12.0, 14.0, 26.0];
    let violet = [140.0, 92.0, 255.0];
    let cyan = [34.0, 211.0, 238.0];
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Rounded-square tile (signed distance, anti-aliased edge).
            let qx = (fx - half).abs() - (half - radius);
            let qy = (fy - half).abs() - (half - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
            let tile = (0.5 - outside).clamp(0.0, 1.0);
            if tile <= 0.0 {
                continue;
            }
            let d = seg_dist(fx, fy, ax, ay, bx, by).min(seg_dist(fx, fy, bx, by, cx, cy));
            let stroke = (thick - d + 0.5).clamp(0.0, 1.0);
            let glow = (-(d - thick).max(0.0) / (s * 0.07)).exp() * 0.35;
            let k = ((fx - ax) / (cx - ax)).clamp(0.0, 1.0);
            let mut out = [0.0f32; 3];
            for c in 0..3 {
                let grad = violet[c] + (cyan[c] - violet[c]) * k;
                let base = bg[c] + (grad - bg[c]) * glow;
                out[c] = base + (grad - base) * stroke;
            }
            let i = ((y * size + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[out[0] as u8, out[1] as u8, out[2] as u8, (tile * 255.0) as u8]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    /// Regenerates the browser extension's icons: `cargo test -- --ignored extension_icons`.
    #[test]
    #[ignore]
    fn extension_icons() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("extension/icons");
        std::fs::create_dir_all(&dir).unwrap();
        for size in [16, 32, 48, 128] {
            let img = image::RgbaImage::from_raw(size, size, super::icon_rgba(size)).unwrap();
            img.save(dir.join(format!("icon{size}.png"))).unwrap();
        }
    }
}
