use crate::capture::CapturedImage;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

/// Recognizes text from a CapturedImage using Windows' built-in offline OCR engine.
/// Automatically upscales small selections and adds edge padding for better accuracy.
/// Runs on a dedicated MTA thread to avoid interfering with the UI thread's STA apartment.
pub fn recognize_text_offline(img: &CapturedImage) -> Result<String, String> {
    if img.width <= 0 || img.height <= 0 || img.pixels.is_empty() {
        return Err("Yazı kopyalama için geçerli bir alan seçilmedi.".to_string());
    }

    let prepared = prepare_for_ocr(img);
    let handle = std::thread::spawn(move || run_ocr_mta(&prepared));
    match handle.join() {
        Ok(res) => res,
        Err(_) => Err("OCR iş parçacığı beklenmedik şekilde sonlandı.".to_string()),
    }
}

/// Upscales small regions (2x bilinear) and adds a small edge-replicated margin so
/// Windows OCR reads small UI labels and edge-touching characters cleanly.
pub fn prepare_for_ocr(img: &CapturedImage) -> CapturedImage {
    let scale = if img.width < 500 || img.height < 140 {
        2
    } else {
        1
    };

    let scaled_w = img.width * scale;
    let scaled_h = img.height * scale;
    let pad = 12;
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
                sample_bilinear(img, sx_scaled as f32 / scale as f32, sy_scaled as f32 / scale as f32)
            };
            out[row + (x as usize)] = px;
        }
    }

    CapturedImage {
        width: out_w,
        height: out_h,
        origin_x: 0,
        origin_y: 0,
        pixels: out,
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

fn run_ocr_mta(img: &CapturedImage) -> Result<String, String> {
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
    })();

    if ro_inited {
        unsafe {
            RoUninitialize();
        }
    }

    result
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
    fn small_image_is_upscaled_and_padded_for_ocr() {
        let img = CapturedImage {
            width: 100,
            height: 40,
            origin_x: 0,
            origin_y: 0,
            pixels: vec![0xFF112233; 4000],
        };
        let prep = prepare_for_ocr(&img);
        assert_eq!(prep.width, 100 * 2 + 24);
        assert_eq!(prep.height, 40 * 2 + 24);
        assert_eq!(prep.pixel_at(0, 0), 0xFF112233);
    }

    #[test]
    fn preview_snippet_truncates_cleanly() {
        let s = preview_snippet("Merhaba   dünya\r\nnasılsın bugün", 15);
        assert_eq!(s, "Merhaba dünya n…");
    }
}
