use crate::capture::CapturedImage;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

const MAX_OCR_DIM: i32 = 2400;

/// High-accuracy offline Windows OCR pipeline:
/// 1. Catmull-Rom bicubic upscaling (up to 4x for tiny single-line text, capped safely at 2400px)
/// 2. Clean 24px uniform border padding (median edge color for color pass, pure white for high-contrast pass)
/// 3. Multi-pass recognition:
///    - Pass 1: Bicubic color + mild unsharp sharpening
///    - Pass 2: Percentile contrast-normalized grayscale (auto-inverted for dark-mode/colored UI text -> crisp dark ink on white paper)
///    - Pass 3 (fallback when weak): Adaptive Otsu binarized black-on-white
/// 4. Quality scorer picks the cleanest, most complete text automatically!
pub fn recognize_text_offline(img: &CapturedImage) -> Result<String, String> {
    if img.width <= 0 || img.height <= 0 || img.pixels.is_empty() {
        return Err("Yazı kopyalama için geçerli bir alan seçilmedi.".to_string());
    }

    let color_pass = prepare_color_for_ocr(img);
    let contrast_pass = build_high_contrast_paper(&color_pass);
    let binary_pass = build_otsu_binary(&contrast_pass);

    let handle = std::thread::spawn(move || {
        run_ocr_multipass(&color_pass, &contrast_pass, &binary_pass)
    });
    match handle.join() {
        Ok(res) => res,
        Err(_) => Err("OCR iş parçacığı beklenmedik şekilde sonlandı.".to_string()),
    }
}

/// Computes optimal upscale factor (1x..=4x) while staying within Windows OCR safe limits.
pub fn choose_ocr_scale(w: i32, h: i32) -> i32 {
    let desired = if h < 52 || w < 180 {
        4
    } else if h < 110 || w < 380 {
        3
    } else if h < 240 || w < 750 {
        2
    } else {
        1
    };
    let max_dim = w.max(h).max(1);
    let mut s = desired;
    while s > 1 && max_dim * s + 48 > MAX_OCR_DIM {
        s -= 1;
    }
    s
}

/// Catmull-Rom bicubic upscaling + 24px uniform background padding + mild unsharp mask.
pub fn prepare_color_for_ocr(img: &CapturedImage) -> CapturedImage {
    let scale = choose_ocr_scale(img.width, img.height);
    let scaled_w = img.width * scale;
    let scaled_h = img.height * scale;
    let pad = 24;
    let out_w = scaled_w + pad * 2;
    let out_h = scaled_h + pad * 2;

    let border_col = estimate_border_color(img);
    let mut out = vec![border_col; (out_w as usize) * (out_h as usize)];

    for y in 0..scaled_h {
        let dst_row = ((y + pad) as usize) * (out_w as usize) + (pad as usize);
        let fy = (y as f32 + 0.5) / (scale as f32) - 0.5;
        for x in 0..scaled_w {
            let px = if scale == 1 {
                img.pixel_at(x, y)
            } else {
                let fx = (x as f32 + 0.5) / (scale as f32) - 0.5;
                sample_bicubic(img, fx, fy)
            };
            out[dst_row + (x as usize)] = px;
        }
    }

    if scale > 1 {
        sharpen_unsharp(&mut out, out_w as usize, out_h as usize, 55);
    }

    CapturedImage {
        width: out_w,
        height: out_h,
        origin_x: 0,
        origin_y: 0,
        pixels: out,
    }
}

/// Builds a high-contrast dark-ink-on-white-paper version using 2nd..98th percentile
/// luminance normalization + automatic dark-mode inversion.
/// Dramatically improves accuracy on dark-mode apps, terminals, colored code, and muted UI text.
pub fn build_high_contrast_paper(img: &CapturedImage) -> CapturedImage {
    let n = img.pixels.len();
    let mut lumas = Vec::with_capacity(n);
    let mut hist = [0u32; 256];

    for &px in &img.pixels {
        let l = pixel_luma_u8(px);
        lumas.push(l);
        hist[l as usize] += 1;
    }

    let lo = percentile_from_hist(&hist, n, 2) as f32;
    let hi = percentile_from_hist(&hist, n, 98) as f32;
    let span = (hi - lo).max(16.0);

    // Determine whether background (border pixels) is dark or light
    let border_luma = border_average_luma(img);
    let invert = border_luma < 128.0;

    let mut pixels = Vec::with_capacity(n);
    for l in lumas {
        let mut norm = (((l as f32) - lo) / span).clamp(0.0, 1.0);
        if invert {
            norm = 1.0 - norm;
        }
        // Subtle S-curve contrast boost to separate text ink from paper cleanly
        let v = if norm < 0.5 {
            2.0 * norm * norm
        } else {
            1.0 - 2.0 * (1.0 - norm) * (1.0 - norm)
        };
        let g = (v * 255.0).round().clamp(0.0, 255.0) as u32;
        pixels.push(0xFF000000 | (g << 16) | (g << 8) | g);
    }

    let mut out = CapturedImage {
        width: img.width,
        height: img.height,
        origin_x: 0,
        origin_y: 0,
        pixels,
    };
    sharpen_unsharp(&mut out.pixels, out.width as usize, out.height as usize, 40);
    out
}

/// Adaptive Otsu binarization on the normalized dark-on-white paper image
/// (rescues gradient backgrounds, transparent overlays, and faint anti-aliased text).
pub fn build_otsu_binary(paper: &CapturedImage) -> CapturedImage {
    let mut hist = [0u64; 256];
    for &px in &paper.pixels {
        hist[(px & 0xFF) as usize] += 1;
    }
    let total = paper.pixels.len().max(1) as f64;
    let mut sum_all = 0.0f64;
    for (i, &c) in hist.iter().enumerate() {
        sum_all += (i as f64) * (c as f64);
    }

    let mut sum_b = 0.0f64;
    let mut w_b = 0.0f64;
    let mut max_var = -1.0f64;
    let mut thresh = 140u8;

    for (t, &c) in hist.iter().enumerate() {
        w_b += c as f64;
        if w_b <= 0.0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f <= 0.0 {
            break;
        }
        sum_b += (t as f64) * (c as f64);
        let m_b = sum_b / w_b;
        let m_f = (sum_all - sum_b) / w_f;
        let diff = m_b - m_f;
        let between = w_b * w_f * diff * diff;
        if between > max_var {
            max_var = between;
            thresh = t as u8;
        }
    }

    // Soft binarization keeps a tiny 16-level anti-alias band so strokes don't look jagged
    let t_f = thresh as f32;
    let pixels = paper
        .pixels
        .iter()
        .map(|&px| {
            let v = (px & 0xFF) as f32;
            let g = if v < t_f - 10.0 {
                0u32
            } else if v > t_f + 10.0 {
                255u32
            } else {
                (((v - (t_f - 10.0)) / 20.0) * 255.0).round().clamp(0.0, 255.0) as u32
            };
            0xFF000000 | (g << 16) | (g << 8) | g
        })
        .collect();

    CapturedImage {
        width: paper.width,
        height: paper.height,
        origin_x: 0,
        origin_y: 0,
        pixels,
    }
}

#[inline]
fn pixel_luma_u8(px: u32) -> u8 {
    let r = (px >> 16) & 0xFF;
    let g = (px >> 8) & 0xFF;
    let b = px & 0xFF;
    ((r * 77 + g * 150 + b * 29) >> 8) as u8
}

fn percentile_from_hist(hist: &[u32; 256], total: usize, pct: usize) -> u8 {
    let target = (total * pct) / 100;
    let mut acc = 0usize;
    for (i, &c) in hist.iter().enumerate() {
        acc += c as usize;
        if acc >= target {
            return i as u8;
        }
    }
    255
}

fn estimate_border_color(img: &CapturedImage) -> u32 {
    if img.width <= 0 || img.height <= 0 {
        return 0xFFFFFFFF;
    }
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut count = 0u64;

    for x in 0..img.width {
        for y in [0, img.height - 1] {
            let p = img.pixel_at(x, y);
            r_sum += ((p >> 16) & 0xFF) as u64;
            g_sum += ((p >> 8) & 0xFF) as u64;
            b_sum += (p & 0xFF) as u64;
            count += 1;
        }
    }
    for y in 0..img.height {
        for x in [0, img.width - 1] {
            let p = img.pixel_at(x, y);
            r_sum += ((p >> 16) & 0xFF) as u64;
            g_sum += ((p >> 8) & 0xFF) as u64;
            b_sum += (p & 0xFF) as u64;
            count += 1;
        }
    }
    let c = count.max(1);
    0xFF000000
        | (((r_sum / c) as u32) << 16)
        | (((g_sum / c) as u32) << 8)
        | ((b_sum / c) as u32)
}

fn border_average_luma(img: &CapturedImage) -> f32 {
    pixel_luma_u8(estimate_border_color(img)) as f32
}

/// Catmull-Rom cubic kernel (a = -0.5) for crisp text upscaling.
#[inline]
fn cubic_weight(t: f32) -> f32 {
    let x = t.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

#[inline]
fn sample_bicubic(img: &CapturedImage, fx: f32, fy: f32) -> u32 {
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;

    let wx = [
        cubic_weight(tx + 1.0),
        cubic_weight(tx),
        cubic_weight(tx - 1.0),
        cubic_weight(tx - 2.0),
    ];
    let wy = [
        cubic_weight(ty + 1.0),
        cubic_weight(ty),
        cubic_weight(ty - 1.0),
        cubic_weight(ty - 2.0),
    ];

    let mut r = 0.0f32;
    let mut g = 0.0f32;
    let mut b = 0.0f32;

    for j in 0..4 {
        let sy = (iy + j as i32 - 1).clamp(0, img.height - 1);
        let wj = wy[j];
        for i in 0..4 {
            let sx = (ix + i as i32 - 1).clamp(0, img.width - 1);
            let w = wx[i] * wj;
            let p = img.pixel_at(sx, sy);
            r += (((p >> 16) & 0xFF) as f32) * w;
            g += (((p >> 8) & 0xFF) as f32) * w;
            b += ((p & 0xFF) as f32) * w;
        }
    }

    0xFF000000
        | ((r.round().clamp(0.0, 255.0) as u32) << 16)
        | ((g.round().clamp(0.0, 255.0) as u32) << 8)
        | (b.round().clamp(0.0, 255.0) as u32)
}

fn sharpen_unsharp(buf: &mut [u32], w: usize, h: usize, amount_pct: i32) {
    if w < 3 || h < 3 {
        return;
    }
    let src = buf.to_vec();
    for y in 1..(h - 1) {
        let row = y * w;
        for x in 1..(w - 1) {
            let c = src[row + x];
            let l = src[row + x - 1];
            let r = src[row + x + 1];
            let u = src[row - w + x];
            let d = src[row + w + x];

            let sharp_ch = |shift: u32| -> u32 {
                let cv = ((c >> shift) & 0xFF) as i32;
                let avg = (((l >> shift) & 0xFF)
                    + ((r >> shift) & 0xFF)
                    + ((u >> shift) & 0xFF)
                    + ((d >> shift) & 0xFF)) as i32
                    / 4;
                let v = cv + ((cv - avg) * amount_pct) / 100;
                v.clamp(0, 255) as u32
            };

            buf[row + x] = 0xFF000000 | (sharp_ch(16) << 16) | (sharp_ch(8) << 8) | sharp_ch(0);
        }
    }
}

/// Scores OCR output quality: strongly rewards alphanumeric characters & real words,
/// while penalizing isolated symbol noise so the cleanest candidate wins.
pub fn score_ocr_text(text: &str) -> i64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let mut score: i64 = 0;
    for ch in trimmed.chars() {
        if ch.is_alphanumeric() {
            score += 4;
        } else if ch.is_whitespace() {
            score += 1;
        } else if matches!(ch, '.' | ',' | ':' | ';' | '-' | '_' | '/' | '@' | '(' | ')' | '?' | '!' | '+' | '=' | '#' | '%') {
            score += 2;
        } else {
            // Rare stray OCR artifact symbol
            score -= 2;
        }
    }
    // Bonus for multi-letter words
    for word in trimmed.split_whitespace() {
        let alnum = word.chars().filter(|c| c.is_alphanumeric()).count();
        if alnum >= 2 {
            score += 3;
        }
    }
    score
}

fn run_ocr_multipass(
    color_img: &CapturedImage,
    contrast_img: &CapturedImage,
    binary_img: &CapturedImage,
) -> Result<String, String> {
    let ro_inited = unsafe { RoInitialize(RO_INIT_MULTITHREADED).is_ok() };

    let result = (|| -> Result<String, String> {
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().or_else(|_| {
            let langs = OcrEngine::AvailableRecognizerLanguages()
                .map_err(|e| format!("OCR dilleri alınamadı: {e}"))?;
            let first = langs
                .GetAt(0)
                .map_err(|_| "Windows OCR dil paketi yüklü değil.".to_string())?;
            OcrEngine::TryCreateFromLanguage(&first)
                .map_err(|e| format!("OCR motoru başlatılamadı: {e}"))
        })?;

        let c1 = recognize_single(&engine, color_img).unwrap_or_default();
        let c2 = recognize_single(&engine, contrast_img).unwrap_or_default();
        let c3 = recognize_single(&engine, binary_img).unwrap_or_default();

        let candidates = [c1, c2, c3];
        let best = candidates
            .into_iter()
            .max_by_key(|t| score_ocr_text(t))
            .unwrap_or_default();

        Ok(best)
    })();

    if ro_inited {
        unsafe {
            RoUninitialize();
        }
    }

    result
}

fn recognize_single(engine: &OcrEngine, img: &CapturedImage) -> Result<String, String> {
    let mut bytes = Vec::with_capacity(img.pixels.len() * 4);
    for &px in &img.pixels {
        bytes.push((px & 0xFF) as u8);         // B
        bytes.push(((px >> 8) & 0xFF) as u8);  // G
        bytes.push(((px >> 16) & 0xFF) as u8); // R
        bytes.push(255u8);                     // A
    }

    let writer = DataWriter::new().map_err(|e| format!("DataWriter hatası: {e}"))?;
    writer
        .WriteBytes(&bytes)
        .map_err(|e| format!("Piksel tamponu yazılamadı: {e}"))?;
    let ibuffer = writer
        .DetachBuffer()
        .map_err(|e| format!("IBuffer oluşturulamadı: {e}"))?;

    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &ibuffer,
        BitmapPixelFormat::Bgra8,
        img.width,
        img.height,
    )
    .map_err(|e| format!("SoftwareBitmap hatası: {e}"))?;

    let async_op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("OCR çalıştırılamadı: {e}"))?;
    let ocr_result = async_op
        .get()
        .map_err(|e| format!("OCR sonucu alınamadı: {e}"))?;

    let lines = ocr_result
        .Lines()
        .map_err(|e| format!("OCR satırları okunamadı: {e}"))?;
    let count = lines.Size().unwrap_or(0);
    if count == 0 {
        return Ok(String::new());
    }

    // Sort lines top-to-bottom (and left-to-right on same row) using first word's bounding rect
    let mut positioned: Vec<(i32, i32, String)> = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(line) = lines.GetAt(i) {
            let text = line.Text().map(|s| s.to_string()).unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let (top_y, left_x) = line
                .Words()
                .ok()
                .and_then(|w| w.GetAt(0).ok())
                .and_then(|w0| w0.BoundingRect().ok())
                .map(|r| ((r.Y / 6.0).round() as i32, r.X.round() as i32))
                .unwrap_or((i as i32, 0));
            positioned.push((top_y, left_x, clean_ocr_line(&text)));
        }
    }

    positioned.sort_by_key(|(y, x, _)| (*y, *x));
    let out_lines: Vec<String> = positioned.into_iter().map(|(_, _, t)| t).collect();
    Ok(out_lines.join("\r\n"))
}

/// Cleans common Windows OCR spacing quirks (e.g. stray spaces before punctuation or inside URLs).
pub fn clean_ocr_line(line: &str) -> String {
    let s = line.trim();
    s.replace(" ,", ",")
        .replace(" .", ".")
        .replace(" ;", ";")
        .replace(" :", ":")
        .replace(" !", "!")
        .replace(" ?", "?")
        .replace("( ", "(")
        .replace(" )", ")")
        .replace("https: //", "https://")
        .replace("http: //", "http://")
}

/// Formats a short single-line preview for toasts and tray notifications.
pub fn preview_snippet(text: &str, max_chars: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = compact.chars().take(max_chars).collect();
    if compact.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_dark_image_upscales_bicubic_and_inverts_to_light_paper() {
        let mut pixels = vec![0xFF141820u32; 4000];
        // Draw bright text-like bar in the middle
        for y in 15..25 {
            for x in 20..80 {
                pixels[y * 100 + x] = 0xFFF0F4F8;
            }
        }
        let img = CapturedImage {
            width: 100,
            height: 40,
            origin_x: 0,
            origin_y: 0,
            pixels,
        };
        assert_eq!(choose_ocr_scale(100, 40), 4);
        let color = prepare_color_for_ocr(&img);
        assert_eq!(color.width, 100 * 4 + 48);
        assert_eq!(color.height, 40 * 4 + 48);

        let paper = build_high_contrast_paper(&color);
        // Dark border should become bright white paper (>200), bright text should become dark ink (<60)
        assert!(pixel_luma_u8(paper.pixel_at(2, 2)) > 200);
        assert!(pixel_luma_u8(paper.pixel_at(paper.width / 2, paper.height / 2)) < 60);

        let bin = build_otsu_binary(&paper);
        assert_eq!(bin.width, paper.width);
    }

    #[test]
    fn scorer_prefers_clean_words_over_noise() {
        assert!(score_ocr_text("Merhaba Dünya 2026") > score_ocr_text("||| ~~~ ^^^"));
        assert_eq!(clean_ocr_line("https: //example .com , test !"), "https://example.com, test!");
    }

    #[test]
    fn preview_snippet_truncates_cleanly() {
        let s = preview_snippet("Merhaba   dünya\r\nnasılsın bugün", 15);
        assert_eq!(s, "Merhaba dünya n…");
    }
}
