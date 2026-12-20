use crate::capture::CapturedImage;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

/// Recognizes text from a CapturedImage using Windows' built-in offline OCR engine.
/// Automatically upscales small selections (up to 3x), sharpens edges, pads borders,
/// and automatically runs a dark-mode inverted pass when the region is dark — picking
/// the richer recognition result for dramatically higher accuracy on dark-mode apps.
pub fn recognize_text_offline(img: &CapturedImage) -> Result<String, String> {
    if img.width <= 0 || img.height <= 0 || img.pixels.is_empty() {
        return Err("Yazı kopyalama için geçerli bir alan seçilmedi.".to_string());
    }

    let prepared = prepare_for_ocr(img);
    let is_dark = average_luma(&prepared) < 135.0;
    let inverted = if is_dark {
        Some(invert_image(&prepared))
    } else {
        None
    };

    let handle = std::thread::spawn(move || run_ocr_mta(&prepared, inverted.as_ref()));
    match handle.join() {
        Ok(res) => res,
        Err(_) => Err("OCR iş parçacığı beklenmedik şekilde sonlandı.".to_string()),
    }
}

/// Upscales small regions (2x or 3x bilinear) with gentle edge sharpening and adds a
/// 16px edge-replicated margin so Windows OCR reads tiny UI labels and edge-touching text cleanly.
pub fn prepare_for_ocr(img: &CapturedImage) -> CapturedImage {
    let scale = if img.height < 80 || img.width < 260 {
        3
    } else if img.height < 180 || img.width < 600 {
        2
    } else {
        1
    };

    let scaled_w = img.width * scale;
    let scaled_h = img.height * scale;
    let pad = 16;
    let out_w = scaled_w + pad * 2;
    let out_h = scaled_h + pad * 2;

    let mut out = vec![0xFFFFFFFFu32; (out_w as usize) * (out_h as usize)];

    for y in 0..out_h {
        let sy_scaled = (y - pad).clamp(0, scaled_h - 1);
        let row = (y as usize) * (out_w as usize);
        for x in 0..out_w {
            let sx_scaled = (x - pad).clamp(0, scaled_w - 1);
            let px = if scale == 1 {
                img.pixel_at(sx_scaled, sy_scaled)
            } else {
                sample_bilinear(
                    img,
                    sx_scaled as f32 / scale as f32,
                    sy_scaled as f32 / scale as f32,
                )
            };
            out[row + (x as usize)] = px;
        }
    }

    // Light unsharp-mask contrast enhancement when upscaled so glyph strokes stay crisp
    if scale > 1 {
        sharpen_mild(&mut out, out_w as usize, out_h as usize);
    }

    CapturedImage {
        width: out_w,
        height: out_h,
        origin_x: 0,
        origin_y: 0,
        pixels: out,
    }
}

pub fn average_luma(img: &CapturedImage) -> f32 {
    if img.pixels.is_empty() {
        return 255.0;
    }
    let mut sum = 0u64;
    let step = (img.pixels.len() / 2048).max(1);
    let mut count = 0u64;
    let mut i = 0;
    while i < img.pixels.len() {
        let px = img.pixels[i];
        let r = (px >> 16) & 0xFF;
        let g = (px >> 8) & 0xFF;
        let b = px & 0xFF;
        sum += ((r * 77 + g * 150 + b * 29) >> 8) as u64;
        count += 1;
        i += step;
    }
    (sum as f32) / (count.max(1) as f32)
}

pub fn invert_image(img: &CapturedImage) -> CapturedImage {
    let pixels = img
        .pixels
        .iter()
        .map(|&px| {
            let r = 255 - ((px >> 16) & 0xFF);
            let g = 255 - ((px >> 8) & 0xFF);
            let b = 255 - (px & 0xFF);
            0xFF000000 | (r << 16) | (g << 8) | b
        })
        .collect();
    CapturedImage {
        width: img.width,
        height: img.height,
        origin_x: img.origin_x,
        origin_y: img.origin_y,
        pixels,
    }
}

fn sharpen_mild(buf: &mut [u32], w: usize, h: usize) {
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
                // Gentle 0.45x unsharp boost
                let v = cv + ((cv - avg) * 45) / 100;
                v.clamp(0, 255) as u32
            };

            buf[row + x] = 0xFF000000 | (sharp_ch(16) << 16) | (sharp_ch(8) << 8) | sharp_ch(0);
        }
    }
}

#[inline]
fn sample_bilinear(img: &CapturedImage, fx: f32, fy: f32) -> u32 {
    let x0 = (fx.floor() as i32).clamp(0, img.width - 1);
    let y0 = (fy.floor() as i32).clamp(0, img.height - 1);
    let x1 = (x0 + 1).clamp(0, img.width - 1);
    let y1 = (y0 + 1).clamp(0, img.height - 1);

    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);

    let p00 = img.pixel_at(x0, y0);
    let p10 = img.pixel_at(x1, y0);
    let p01 = img.pixel_at(x0, y1);
    let p11 = img.pixel_at(x1, y1);

    let interp = |shift: u32| -> u32 {
        let c00 = ((p00 >> shift) & 0xFF) as f32;
        let c10 = ((p10 >> shift) & 0xFF) as f32;
        let c01 = ((p01 >> shift) & 0xFF) as f32;
        let c11 = ((p11 >> shift) & 0xFF) as f32;
        let top = c00 + (c10 - c00) * tx;
        let bot = c01 + (c11 - c01) * tx;
        (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u32
    };

    0xFF000000 | (interp(16) << 16) | (interp(8) << 8) | interp(0)
}

fn run_ocr_mta(primary: &CapturedImage, inverted: Option<&CapturedImage>) -> Result<String, String> {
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

        let text_a = recognize_single(&engine, primary)?;
        if let Some(inv_img) = inverted {
            if let Ok(text_b) = recognize_single(&engine, inv_img) {
                let score_a = text_a.chars().filter(|c| !c.is_whitespace()).count();
                let score_b = text_b.chars().filter(|c| !c.is_whitespace()).count();
                if score_b > score_a {
                    return Ok(text_b);
                }
            }
        }
        Ok(text_a)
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

    let mut out_lines = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(line) = lines.GetAt(i) {
            if let Ok(text) = line.Text() {
                out_lines.push(text.to_string());
            }
        }
    }
    Ok(out_lines.join("\r\n"))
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
    fn small_image_is_upscaled_3x_and_padded_for_ocr() {
        let img = CapturedImage {
            width: 100,
            height: 40,
            origin_x: 0,
            origin_y: 0,
            pixels: vec![0xFF112233; 4000],
        };
        let prep = prepare_for_ocr(&img);
        assert_eq!(prep.width, 100 * 3 + 32);
        assert_eq!(prep.height, 40 * 3 + 32);
        assert!(average_luma(&prep) < 100.0);
        let inv = invert_image(&prep);
        assert!(average_luma(&inv) > 200.0);
    }

    #[test]
    fn preview_snippet_truncates_cleanly() {
        let s = preview_snippet("Merhaba   dünya\r\nnasılsın bugün", 15);
        assert_eq!(s, "Merhaba dünya n…");
    }
}
