use crate::capture::CapturedImage;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Cursor};
use std::path::Path;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const MAX_HISTORY: usize = 15;

#[derive(Clone)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub width: i32,
    pub height: i32,
    pub png_bytes: Vec<u8>,
}

pub struct CaptureHistory {
    entries: VecDeque<HistoryEntry>,
}

impl CaptureHistory {
    pub fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(MAX_HISTORY),
        }
    }

    pub fn push(&mut self, img: &CapturedImage) -> Result<(), String> {
        let png_bytes = encode_png_bytes(img)?;
        let ts = local_time_string();
        let entry = HistoryEntry {
            timestamp: ts,
            width: img.width,
            height: img.height,
            png_bytes,
        };
        self.entries.push_front(entry);
        while self.entries.len() > MAX_HISTORY {
            self.entries.pop_back();
        }
        Ok(())
    }

    pub fn entries(&self) -> &VecDeque<HistoryEntry> {
        &self.entries
    }

    pub fn get_image(&self, index: usize) -> Option<Result<CapturedImage, String>> {
        self.entries.get(index).map(|e| decode_png_bytes(&e.png_bytes))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

pub fn local_time_string() -> String {
    unsafe {
        let st = GetLocalTime();
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
}

pub fn default_filename() -> String {
    unsafe {
        let st = GetLocalTime();
        format!(
            "SnapBlur_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    }
}

pub fn encode_png_bytes(img: &CapturedImage) -> Result<Vec<u8>, String> {
    if img.width <= 0 || img.height <= 0 || img.pixels.is_empty() {
        return Err("Boş görüntü PNG olarak kodlanamaz.".to_string());
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, img.width as u32, img.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG başlık hatası: {e}"))?;

        let mut rgba = Vec::with_capacity(img.pixels.len() * 4);
        for &px in &img.pixels {
            rgba.push(((px >> 16) & 0xFF) as u8); // R
            rgba.push(((px >> 8) & 0xFF) as u8);  // G
            rgba.push((px & 0xFF) as u8);         // B
            rgba.push(255u8);                     // A
        }
        writer
            .write_image_data(&rgba)
            .map_err(|e| format!("PNG veri hatası: {e}"))?;
    }
    Ok(out)
}

pub fn decode_png_bytes(bytes: &[u8]) -> Result<CapturedImage, String> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG okunamadı: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG karesi çözülemedi: {e}"))?;
    let raw = &buf[..info.buffer_size()];

    let w = info.width as i32;
    let h = info.height as i32;
    let count = (w as usize) * (h as usize);
    let mut pixels = Vec::with_capacity(count);

    match info.color_type {
        png::ColorType::Rgba => {
            for chunk in raw.chunks_exact(4) {
                let r = chunk[0] as u32;
                let g = chunk[1] as u32;
                let b = chunk[2] as u32;
                pixels.push(0xFF000000 | (r << 16) | (g << 8) | b);
            }
        }
        png::ColorType::Rgb => {
            for chunk in raw.chunks_exact(3) {
                let r = chunk[0] as u32;
                let g = chunk[1] as u32;
                let b = chunk[2] as u32;
                pixels.push(0xFF000000 | (r << 16) | (g << 8) | b);
            }
        }
        _ => return Err("Desteklenmeyen PNG renk formatı.".to_string()),
    }

    Ok(CapturedImage {
        width: w,
        height: h,
        origin_x: 0,
        origin_y: 0,
        pixels,
    })
}

pub fn save_image_as_png(img: &CapturedImage, path: &Path) -> Result<(), String> {
    let bytes = encode_png_bytes(img)?;
    let file = File::create(path).map_err(|e| format!("Dosya oluşturulamadı: {e}"))?;
    let mut writer = BufWriter::new(file);
    std::io::Write::write_all(&mut writer, &bytes)
        .map_err(|e| format!("Dosya yazılamadı: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_png_roundtrip_and_limit() {
        let img = CapturedImage {
            width: 12,
            height: 8,
            origin_x: 0,
            origin_y: 0,
            pixels: (0..96)
                .map(|i| 0xFF000000 | ((i * 2) << 16) | ((i * 3) << 8) | i)
                .collect(),
        };

        let mut hist = CaptureHistory::new();
        for _ in 0..(MAX_HISTORY + 5) {
            hist.push(&img).expect("push history");
        }
        assert_eq!(hist.entries().len(), MAX_HISTORY);

        let decoded = hist.get_image(0).unwrap().expect("decode png");
        assert_eq!(decoded.width, img.width);
        assert_eq!(decoded.height, img.height);
        assert_eq!(decoded.pixels, img.pixels);
    }
}
