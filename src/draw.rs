use crate::capture::{CapturedImage, RectI};
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    DrawTextW, SetBkMode, SetTextColor, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, HDC, TRANSPARENT,
};

#[inline]
pub fn rgb_to_bgra(r: u8, g: u8, b: u8) -> u32 {
    0xFF000000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

#[inline]
pub fn blend_pixel(dst: u32, src: u32, alpha: u8) -> u32 {
    let a = alpha as u32;
    let inv = 255 - a;
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;
    let sr = (src >> 16) & 0xFF;
    let sg = (src >> 8) & 0xFF;
    let sb = src & 0xFF;
    let r = (sr * a + dr * inv) / 255;
    let g = (sg * a + dg * inv) / 255;
    let b = (sb * a + db * inv) / 255;
    0xFF000000 | (r << 16) | (g << 8) | b
}

/// Copies `src` into `dst` while dimming pixels outside `bright_rect` (or whole image if None).
pub fn blit_with_dim(
    dst: &mut [u32],
    src: &CapturedImage,
    bright_rect: Option<RectI>,
    dim_alpha: u8,
) {
    let w = src.width as usize;
    let h = src.height as usize;
    let inv = (255 - dim_alpha as u32) as u32;

    for y in 0..h {
        let row = y * w;
        let yi = y as i32;
        if let Some(br) = bright_rect {
            if yi >= br.y && yi < br.bottom() {
                let x0 = br.x.clamp(0, src.width) as usize;
                let x1 = br.right().clamp(0, src.width) as usize;
                for x in 0..x0 {
                    dst[row + x] = dim_px(src.pixels[row + x], inv);
                }
                dst[row + x0..row + x1].copy_from_slice(&src.pixels[row + x0..row + x1]);
                for x in x1..w {
                    dst[row + x] = dim_px(src.pixels[row + x], inv);
                }
                continue;
            }
        }
        for x in 0..w {
            dst[row + x] = dim_px(src.pixels[row + x], inv);
        }
    }
}

#[inline]
fn dim_px(p: u32, keep_scale: u32) -> u32 {
    let r = (((p >> 16) & 0xFF) * keep_scale) >> 8;
    let g = (((p >> 8) & 0xFF) * keep_scale) >> 8;
    let b = ((p & 0xFF) * keep_scale) >> 8;
    0xFF000000 | (r << 16) | (g << 8) | b
}

pub fn fill_rect_alpha(buf: &mut [u32], bw: i32, bh: i32, rect: RectI, color: u32, alpha: u8) {
    let r = rect.clamp_to(bw, bh);
    if r.is_empty() {
        return;
    }
    let w = bw as usize;
    if alpha == 255 {
        for y in r.y..r.bottom() {
            let row = (y as usize) * w;
            for x in r.x..r.right() {
                buf[row + (x as usize)] = color;
            }
        }
    } else {
        for y in r.y..r.bottom() {
            let row = (y as usize) * w;
            for x in r.x..r.right() {
                let idx = row + (x as usize);
                buf[idx] = blend_pixel(buf[idx], color, alpha);
            }
        }
    }
}

pub fn fill_rounded_rect(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    rect: RectI,
    radius: i32,
    fill_color: u32,
    alpha: u8,
    border_color: Option<u32>,
) {
    let r = rect.clamp_to(bw, bh);
    if r.is_empty() {
        return;
    }
    let rad = radius.min(rect.w / 2).min(rect.h / 2).max(0);
    let rad_f = rad as f32;
    let w = bw as usize;

    for y in r.y..r.bottom() {
        let row = (y as usize) * w;
        let ly = y - rect.y;
        let dy = if ly < rad {
            (rad - ly) as f32 - 0.5
        } else if ly >= rect.h - rad {
            (ly - (rect.h - rad)) as f32 + 0.5
        } else {
            0.0
        };

        for x in r.x..r.right() {
            let lx = x - rect.x;
            let dx = if lx < rad {
                (rad - lx) as f32 - 0.5
            } else if lx >= rect.w - rad {
                (lx - (rect.w - rad)) as f32 + 0.5
            } else {
                0.0
            };

            let dist = (dx * dx + dy * dy).sqrt();
            if dist > rad_f {
                continue;
            }

            let is_border = if border_color.is_some() {
                lx == 0
                    || ly == 0
                    || lx == rect.w - 1
                    || ly == rect.h - 1
                    || (rad > 0 && dist >= rad_f - 1.25)
            } else {
                false
            };

            let idx = row + (x as usize);
            if is_border {
                if let Some(bc) = border_color {
                    buf[idx] = blend_pixel(buf[idx], bc, alpha.max(230));
                }
            } else if alpha == 255 {
                buf[idx] = fill_color;
            } else {
                buf[idx] = blend_pixel(buf[idx], fill_color, alpha);
            }
        }
    }
}

pub fn draw_rect_outline(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    rect: RectI,
    thickness: i32,
    color: u32,
) {
    if rect.is_empty() || thickness <= 0 {
        return;
    }
    let t = thickness;
    fill_rect_alpha(buf, bw, bh, RectI { x: rect.x, y: rect.y, w: rect.w, h: t }, color, 255);
    fill_rect_alpha(
        buf,
        bw,
        bh,
        RectI { x: rect.x, y: rect.bottom() - t, w: rect.w, h: t },
        color,
        255,
    );
    fill_rect_alpha(buf, bw, bh, RectI { x: rect.x, y: rect.y, w: t, h: rect.h }, color, 255);
    fill_rect_alpha(
        buf,
        bw,
        bh,
        RectI { x: rect.right() - t, y: rect.y, w: t, h: rect.h },
        color,
        255,
    );
}

pub fn draw_dashed_rect(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    rect: RectI,
    color: u32,
) {
    if rect.is_empty() {
        return;
    }
    let w = bw as usize;
    let set_px = |buf: &mut [u32], x: i32, y: i32, c: u32| {
        if x >= 0 && y >= 0 && x < bw && y < bh {
            buf[(y as usize) * w + (x as usize)] = c;
        }
    };

    for x in rect.x..rect.right() {
        if ((x - rect.x) / 5) % 2 == 0 {
            set_px(buf, x, rect.y, color);
            set_px(buf, x, rect.bottom() - 1, color);
        }
    }
    for y in rect.y..rect.bottom() {
        if ((y - rect.y) / 5) % 2 == 0 {
            set_px(buf, rect.x, y, color);
            set_px(buf, rect.right() - 1, y, color);
        }
    }
}

pub fn draw_circle_outline(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    cx: i32,
    cy: i32,
    radius: i32,
    color: u32,
) {
    if radius <= 1 {
        return;
    }
    let w = bw as usize;
    let r_out = radius as f32;
    let r_in = (radius - 2).max(0) as f32;
    let y0 = (cy - radius - 1).max(0);
    let y1 = (cy + radius + 1).min(bh - 1);
    let x0 = (cx - radius - 1).max(0);
    let x1 = (cx + radius + 1).min(bw - 1);

    for y in y0..=y1 {
        let dy = (y - cy) as f32;
        let row = (y as usize) * w;
        for x in x0..=x1 {
            let dx = (x - cx) as f32;
            let d = (dx * dx + dy * dy).sqrt();
            if d >= r_in && d <= r_out {
                buf[row + (x as usize)] = color;
            }
        }
    }
}

pub fn draw_thick_line(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    thickness: i32,
    color: u32,
    clip: RectI,
) {
    let rad = (thickness as f32) * 0.5;
    let min_x = (x0.min(x1) - thickness - 2).max(clip.x).max(0);
    let min_y = (y0.min(y1) - thickness - 2).max(clip.y).max(0);
    let max_x = (x0.max(x1) + thickness + 2).min(clip.right() - 1).min(bw - 1);
    let max_y = (y0.max(y1) + thickness + 2).min(clip.bottom() - 1).min(bh - 1);

    let vx = (x1 - x0) as f32;
    let vy = (y1 - y0) as f32;
    let len_sq = vx * vx + vy * vy;
    let w = bw as usize;

    for y in min_y..=max_y {
        let row = (y as usize) * w;
        for x in min_x..=max_x {
            let wx = (x - x0) as f32;
            let wy = (y - y0) as f32;
            let t = if len_sq <= 0.0001 {
                0.0
            } else {
                ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
            };
            let cx = x0 as f32 + t * vx;
            let cy = y0 as f32 + t * vy;
            let dist = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if dist <= rad {
                buf[row + (x as usize)] = color;
            } else if dist < rad + 1.0 {
                let a = ((1.0 - (dist - rad)) * 255.0) as u8;
                buf[row + (x as usize)] = blend_pixel(buf[row + (x as usize)], color, a);
            }
        }
    }
}

pub fn draw_arrow(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    thickness: i32,
    color: u32,
    clip: RectI,
) {
    draw_thick_line(buf, bw, bh, x0, y0, x1, y1, thickness, color, clip);
    let dx = (x1 - x0) as f32;
    let dy = (y1 - y0) as f32;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 6.0 {
        return;
    }
    let angle = dy.atan2(dx);
    let head_len = (thickness as f32 * 4.2).clamp(12.0, 26.0);
    let spread = 0.52f32; // ~30 degrees
    let lx = x1 - (head_len * (angle - spread).cos()).round() as i32;
    let ly = y1 - (head_len * (angle - spread).sin()).round() as i32;
    let rx = x1 - (head_len * (angle + spread).cos()).round() as i32;
    let ry = y1 - (head_len * (angle + spread).sin()).round() as i32;

    draw_thick_line(buf, bw, bh, x1, y1, lx, ly, thickness, color, clip);
    draw_thick_line(buf, bw, bh, x1, y1, rx, ry, thickness, color, clip);
}

/// Renders a crisp GDI UTF-16 string centered or left-aligned inside `rect`.
pub unsafe fn draw_text_gdi(
    hdc: HDC,
    text: &str,
    rect: RectI,
    rgb_color: u32,
    centered: bool,
) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut r = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    };
    // COLORREF is 0x00BBGGRR
    let cr = COLORREF(
        ((rgb_color & 0xFF) << 16) | (rgb_color & 0x0000FF00) | ((rgb_color >> 16) & 0xFF),
    );
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, cr);
    let flags = if centered {
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
    } else {
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
    };
    DrawTextW(hdc, &mut wide, &mut r, flags);
}
