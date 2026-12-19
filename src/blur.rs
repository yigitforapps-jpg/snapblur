use crate::capture::{CapturedImage, RectI};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurMode {
    Gaussian,
    Mosaic,
    FrostedGlass,
    Motion,
    SolidRedact,
}

impl BlurMode {
    pub fn label(&self) -> &'static str {
        match self {
            BlurMode::Gaussian => "Gaussian",
            BlurMode::Mosaic => "Mozaik",
            BlurMode::FrostedGlass => "Buzlu",
            BlurMode::Motion => "Hareket",
            BlurMode::SolidRedact => "Sansur",
        }
    }
}

/// Applies the requested blur mode directly to `rect` inside `img`.
/// `intensity` is in 1..=100.
pub fn apply_blur_rect(img: &mut CapturedImage, rect: RectI, mode: BlurMode, intensity: i32) {
    let r = rect.clamp_to(img.width, img.height);
    if r.is_empty() {
        return;
    }

    let intensity = intensity.clamp(1, 100);
    let mut region = img.crop(r);
    apply_mode_to_buffer(&mut region.pixels, region.width, region.height, mode, intensity);

    let dst_w = img.width as usize;
    let src_w = region.width as usize;
    for row in 0..(region.height as usize) {
        let dst_start = ((r.y as usize) + row) * dst_w + (r.x as usize);
        let src_start = row * src_w;
        img.pixels[dst_start..dst_start + src_w]
            .copy_from_slice(&region.pixels[src_start..src_start + src_w]);
    }
}

/// Applies the requested blur mode smoothly along a freehand brush polyline without
/// double-blurring seams by blurring the stroke's padded bounding box once and masking.
pub fn apply_blur_brush(
    img: &mut CapturedImage,
    points: &[(i32, i32)],
    brush_radius: i32,
    clip_rect: RectI,
    mode: BlurMode,
    intensity: i32,
) -> Option<RectI> {
    if points.is_empty() {
        return None;
    }

    let radius = brush_radius.clamp(6, 96);
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for &(px, py) in points {
        min_x = min_x.min(px - radius);
        min_y = min_y.min(py - radius);
        max_x = max_x.max(px + radius + 1);
        max_y = max_y.max(py + radius + 1);
    }

    let clip = clip_rect.clamp_to(img.width, img.height);
    let bx0 = min_x.max(clip.x);
    let by0 = min_y.max(clip.y);
    let bx1 = max_x.min(clip.right());
    let by1 = max_y.min(clip.bottom());
    let dirty = RectI {
        x: bx0,
        y: by0,
        w: (bx1 - bx0).max(0),
        h: (by1 - by0).max(0),
    };
    if dirty.is_empty() {
        return None;
    }

    // Pad slightly so blur kernels near stroke edge sample valid neighbors
    let pad = (intensity / 3).clamp(4, 28);
    let padded = RectI {
        x: (dirty.x - pad).max(0),
        y: (dirty.y - pad).max(0),
        w: ((dirty.right() + pad).min(img.width) - (dirty.x - pad).max(0)).max(0),
        h: ((dirty.bottom() + pad).min(img.height) - (dirty.y - pad).max(0)).max(0),
    };

    let mut blurred = img.crop(padded);
    apply_mode_to_buffer(
        &mut blurred.pixels,
        blurred.width,
        blurred.height,
        mode,
        intensity.clamp(1, 100),
    );

    let r_sq = (radius as i64) * (radius as i64);
    let img_w = img.width as usize;
    let blur_w = blurred.width as usize;

    for y in dirty.y..dirty.bottom() {
        for x in dirty.x..dirty.right() {
            if point_near_polyline(x, y, points, r_sq) {
                let bx = (x - padded.x) as usize;
                let by = (y - padded.y) as usize;
                img.pixels[(y as usize) * img_w + (x as usize)] =
                    blurred.pixels[by * blur_w + bx];
            }
        }
    }

    Some(dirty)
}

#[inline]
fn point_near_polyline(px: i32, py: i32, pts: &[(i32, i32)], r_sq: i64) -> bool {
    if pts.len() == 1 {
        let dx = (px - pts[0].0) as i64;
        let dy = (py - pts[0].1) as i64;
        return dx * dx + dy * dy <= r_sq;
    }

    for seg in pts.windows(2) {
        let (x1, y1) = seg[0];
        let (x2, y2) = seg[1];
        let vx = (x2 - x1) as f32;
        let vy = (y2 - y1) as f32;
        let wx = (px - x1) as f32;
        let wy = (py - y1) as f32;
        let len_sq = vx * vx + vy * vy;
        let t = if len_sq <= 0.0001 {
            0.0
        } else {
            ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
        };
        let cx = x1 as f32 + t * vx;
        let cy = y1 as f32 + t * vy;
        let dx = px as f32 - cx;
        let dy = py as f32 - cy;
        if (dx * dx + dy * dy) <= (r_sq as f32) {
            return true;
        }
    }
    false
}

fn apply_mode_to_buffer(buf: &mut [u32], w: i32, h: i32, mode: BlurMode, intensity: i32) {
    if w <= 0 || h <= 0 || buf.is_empty() {
        return;
    }
    match mode {
        BlurMode::Gaussian => {
            let radius = ((intensity as f32) * 0.28).round() as i32;
            let radius = radius.clamp(2, 32);
            gaussian_blur_3pass(buf, w as usize, h as usize, radius as usize);
        }
        BlurMode::Mosaic => {
            let block = ((intensity as f32) * 0.34).round() as usize;
            let block = block.clamp(4, 36);
            mosaic_pixelate(buf, w as usize, h as usize, block);
        }
        BlurMode::FrostedGlass => {
            let spread = ((intensity as f32) * 0.24).round() as i32;
            let spread = spread.clamp(2, 24);
            frosted_glass(buf, w as usize, h as usize, spread);
        }
        BlurMode::Motion => {
            let radius = ((intensity as f32) * 0.45).round() as usize;
            let radius = radius.clamp(4, 48);
            motion_blur_horizontal(buf, w as usize, h as usize, radius);
        }
        BlurMode::SolidRedact => {
            // Solid dark redact color (#0F1117)
            buf.fill(0xFF0F1117);
        }
    }
}

/// Fast O(W*H) 3-pass separable box blur approximating a true Gaussian kernel.
fn gaussian_blur_3pass(buf: &mut [u32], w: usize, h: usize, radius: usize) {
    let mut tmp = vec![0u32; w * h];
    for _ in 0..3 {
        box_blur_h(buf, &mut tmp, w, h, radius);
        box_blur_v(&tmp, buf, w, h, radius);
    }
}

fn box_blur_h(src: &[u32], dst: &mut [u32], w: usize, h: usize, radius: usize) {
    let r = radius as isize;
    let diam = (radius * 2 + 1) as u32;
    let wm1 = (w - 1) as isize;

    for y in 0..h {
        let row = y * w;
        let mut r_sum: u32 = 0;
        let mut g_sum: u32 = 0;
        let mut b_sum: u32 = 0;

        for k in -r..=r {
            let sx = k.clamp(0, wm1) as usize;
            let p = src[row + sx];
            r_sum += (p >> 16) & 0xFF;
            g_sum += (p >> 8) & 0xFF;
            b_sum += p & 0xFF;
        }

        for x in 0..w {
            dst[row + x] =
                0xFF000000 | ((r_sum / diam) << 16) | ((g_sum / diam) << 8) | (b_sum / diam);

            let out_x = ((x as isize) - r).clamp(0, wm1) as usize;
            let in_x = ((x as isize) + r + 1).clamp(0, wm1) as usize;
            let p_out = src[row + out_x];
            let p_in = src[row + in_x];

            r_sum = r_sum + ((p_in >> 16) & 0xFF) - ((p_out >> 16) & 0xFF);
            g_sum = g_sum + ((p_in >> 8) & 0xFF) - ((p_out >> 8) & 0xFF);
            b_sum = b_sum + (p_in & 0xFF) - (p_out & 0xFF);
        }
    }
}

fn box_blur_v(src: &[u32], dst: &mut [u32], w: usize, h: usize, radius: usize) {
    let r = radius as isize;
    let diam = (radius * 2 + 1) as u32;
    let hm1 = (h - 1) as isize;

    for x in 0..w {
        let mut r_sum: u32 = 0;
        let mut g_sum: u32 = 0;
        let mut b_sum: u32 = 0;

        for k in -r..=r {
            let sy = k.clamp(0, hm1) as usize;
            let p = src[sy * w + x];
            r_sum += (p >> 16) & 0xFF;
            g_sum += (p >> 8) & 0xFF;
            b_sum += p & 0xFF;
        }

        for y in 0..h {
            dst[y * w + x] =
                0xFF000000 | ((r_sum / diam) << 16) | ((g_sum / diam) << 8) | (b_sum / diam);

            let out_y = ((y as isize) - r).clamp(0, hm1) as usize;
            let in_y = ((y as isize) + r + 1).clamp(0, hm1) as usize;
            let p_out = src[out_y * w + x];
            let p_in = src[in_y * w + x];

            r_sum = r_sum + ((p_in >> 16) & 0xFF) - ((p_out >> 16) & 0xFF);
            g_sum = g_sum + ((p_in >> 8) & 0xFF) - ((p_out >> 8) & 0xFF);
            b_sum = b_sum + (p_in & 0xFF) - (p_out & 0xFF);
        }
    }
}

/// Classic mosaic/pixelate censorship with averaged blocks.
fn mosaic_pixelate(buf: &mut [u32], w: usize, h: usize, block: usize) {
    let mut by = 0;
    while by < h {
        let y_end = (by + block).min(h);
        let mut bx = 0;
        while bx < w {
            let x_end = (bx + block).min(w);
            let mut r_sum: u64 = 0;
            let mut g_sum: u64 = 0;
            let mut b_sum: u64 = 0;
            let mut count: u64 = 0;

            for y in by..y_end {
                let row = y * w;
                for x in bx..x_end {
                    let p = buf[row + x];
                    r_sum += ((p >> 16) & 0xFF) as u64;
                    g_sum += ((p >> 8) & 0xFF) as u64;
                    b_sum += (p & 0xFF) as u64;
                    count += 1;
                }
            }

            let avg = 0xFF000000
                | (((r_sum / count) as u32) << 16)
                | (((g_sum / count) as u32) << 8)
                | ((b_sum / count) as u32);

            for y in by..y_end {
                let row = y * w;
                for x in bx..x_end {
                    buf[row + x] = avg;
                }
            }

            bx += block;
        }
        by += block;
    }
}

/// Frosted glass distortion: deterministic spatial jitter + light smoothing.
fn frosted_glass(buf: &mut [u32], w: usize, h: usize, spread: i32) {
    let src = buf.to_vec();
    let span = (spread * 2 + 1) as u32;
    let wm1 = (w as i32) - 1;
    let hm1 = (h as i32) - 1;

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let h1 = hash_u32((x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263));
            let h2 = hash_u32(h1 ^ 0x9E3779B9);
            let dx = (h1 % span) as i32 - spread;
            let dy = (h2 % span) as i32 - spread;
            let sx = (x as i32 + dx).clamp(0, wm1) as usize;
            let sy = (y as i32 + dy).clamp(0, hm1) as usize;
            buf[row + x] = src[sy * w + sx];
        }
    }

    // Subtle frosted smoothness
    let smooth_r = (spread / 4).clamp(1, 4) as usize;
    let mut tmp = vec![0u32; w * h];
    box_blur_h(buf, &mut tmp, w, h, smooth_r);
    box_blur_v(&tmp, buf, w, h, smooth_r);
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846CA68B);
    x ^= x >> 16;
    x
}

/// Directional horizontal motion blur (2 passes for smoother falloff).
fn motion_blur_horizontal(buf: &mut [u32], w: usize, h: usize, radius: usize) {
    let mut tmp = vec![0u32; w * h];
    box_blur_h(buf, &mut tmp, w, h, radius);
    box_blur_h(&tmp, buf, w, h, (radius / 2).max(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkerboard(w: i32, h: i32) -> CapturedImage {
        let mut pixels = vec![0u32; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let c = if ((x / 4) + (y / 4)) % 2 == 0 {
                    0xFFFFFFFF
                } else {
                    0xFF102030
                };
                pixels[(y * w + x) as usize] = c;
            }
        }
        CapturedImage {
            width: w,
            height: h,
            origin_x: 0,
            origin_y: 0,
            pixels,
        }
    }

    #[test]
    fn all_five_blur_modes_modify_region_and_preserve_outside() {
        let modes = [
            BlurMode::Gaussian,
            BlurMode::Mosaic,
            BlurMode::FrostedGlass,
            BlurMode::Motion,
            BlurMode::SolidRedact,
        ];
        let region = RectI { x: 16, y: 16, w: 48, h: 48 };
        for mode in modes {
            let orig = checkerboard(80, 80);
            let mut img = orig.clone();
            apply_blur_rect(&mut img, region, mode, 50);

            // Pixel outside region must remain untouched
            assert_eq!(img.pixel_at(2, 2), orig.pixel_at(2, 2));
            // Region must differ from original checkerboard
            let changed = (region.y..region.bottom()).any(|y| {
                (region.x..region.right()).any(|x| img.pixel_at(x, y) != orig.pixel_at(x, y))
            });
            assert!(changed, "Mode {:?} did not alter target region", mode);
        }
    }

    #[test]
    fn blur_brush_modifies_stroke_only() {
        let orig = checkerboard(80, 80);
        let mut img = orig.clone();
        let clip = RectI { x: 0, y: 0, w: 80, h: 80 };
        let dirty = apply_blur_brush(&mut img, &[(30, 30), (50, 50)], 10, clip, BlurMode::SolidRedact, 60);
        assert!(dirty.is_some());
        assert_eq!(img.pixel_at(30, 30), 0xFF0F1117);
        assert_eq!(img.pixel_at(2, 2), orig.pixel_at(2, 2));
    }
}
