use crate::capture::CapturedImage;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;

/// Copies a CapturedImage to the Windows Clipboard as a standard 32-bit CF_DIB.
pub fn copy_image_to_clipboard(img: &CapturedImage) -> Result<(), String> {
    if img.width <= 0 || img.height <= 0 || img.pixels.is_empty() {
        return Err("Boş görüntü kopyalanamaz.".to_string());
    }

    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let row_bytes = (img.width as usize) * 4;
    let pixel_bytes = row_bytes * (img.height as usize);
    let total_size = header_size + pixel_bytes;

    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, total_size)
            .map_err(|e| format!("GlobalAlloc hatası: {e}"))?;

        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return Err("GlobalLock hatası.".to_string());
        }

        // Standard bottom-up DIB (positive biHeight) for maximum app compatibility
        let header = BITMAPINFOHEADER {
            biSize: header_size as u32,
            biWidth: img.width,
            biHeight: img.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pixel_bytes as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        std::ptr::write_unaligned(ptr as *mut BITMAPINFOHEADER, header);

        let dst_pixels = std::slice::from_raw_parts_mut(
            ptr.add(header_size) as *mut u32,
            (img.width as usize) * (img.height as usize),
        );

        let w = img.width as usize;
        let h = img.height as usize;
        for y in 0..h {
            let src_row = (h - 1 - y) * w;
            let dst_row = y * w;
            dst_pixels[dst_row..dst_row + w].copy_from_slice(&img.pixels[src_row..src_row + w]);
        }

        let _ = GlobalUnlock(hmem);

        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(hmem);
            return Err("Pano açılamadı.".to_string());
        }

        let _ = EmptyClipboard();
        let res = SetClipboardData(CF_DIB, HANDLE(hmem.0));
        let _ = CloseClipboard();

        if res.is_err() {
            let _ = GlobalFree(hmem);
            return Err("Görüntü panoya yazılamadı.".to_string());
        }

        Ok(())
    }
}

/// Copies UTF-8 text to the Windows Clipboard as CF_UNICODETEXT (full Turkish support).
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * 2;

    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, byte_len)
            .map_err(|e| format!("GlobalAlloc hatası: {e}"))?;

        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return Err("GlobalLock hatası.".to_string());
        }

        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        let _ = GlobalUnlock(hmem);

        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(hmem);
            return Err("Pano açılamadı.".to_string());
        }

        let _ = EmptyClipboard();
        let res = SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0));
        let _ = CloseClipboard();

        if res.is_err() {
            let _ = GlobalFree(hmem);
            return Err("Metin panoya yazılamadı.".to_string());
        }

        Ok(())
    }
}
