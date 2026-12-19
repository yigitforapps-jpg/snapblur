use std::ffi::c_void;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectI {
    pub fn from_points(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        let left = x0.min(x1);
        let top = y0.min(y1);
        let right = x0.max(x1);
        let bottom = y0.max(y1);
        Self {
            x: left,
            y: top,
            w: (right - left).max(0),
            h: (bottom - top).max(0),
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    pub fn clamp_to(&self, max_w: i32, max_h: i32) -> Self {
        let x0 = self.x.clamp(0, max_w);
        let y0 = self.y.clamp(0, max_h);
        let x1 = self.right().clamp(0, max_w);
        let y1 = self.bottom().clamp(0, max_h);
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0),
            h: (y1 - y0).max(0),
        }
    }
}

/// 32-bit BGRA (0xAARRGGBB as little-endian u32) pixel image.
#[derive(Clone)]
pub struct CapturedImage {
    pub width: i32,
    pub height: i32,
    pub origin_x: i32,
    pub origin_y: i32,
    pub pixels: Vec<u32>,
}

impl CapturedImage {
    pub fn pixel_at(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0xFF000000;
        }
        self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
    }

    pub fn crop(&self, rect: RectI) -> Self {
        let r = rect.clamp_to(self.width, self.height);
        if r.is_empty() {
            return Self {
                width: 0,
                height: 0,
                origin_x: self.origin_x + r.x,
                origin_y: self.origin_y + r.y,
                pixels: Vec::new(),
            };
        }

        let mut out = vec![0u32; (r.w as usize) * (r.h as usize)];
        let src_w = self.width as usize;
        let dst_w = r.w as usize;
        for row in 0..(r.h as usize) {
            let src_start = ((r.y as usize) + row) * src_w + (r.x as usize);
            let dst_start = row * dst_w;
            out[dst_start..dst_start + dst_w]
                .copy_from_slice(&self.pixels[src_start..src_start + dst_w]);
        }

        Self {
            width: r.w,
            height: r.h,
            origin_x: self.origin_x + r.x,
            origin_y: self.origin_y + r.y,
            pixels: out,
        }
    }
}

/// Captures the entire virtual screen (all monitors, physical pixels under PerMonitorV2).
pub fn capture_virtual_screen() -> Result<CapturedImage, String> {
    unsafe {
        let origin_x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let origin_y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);

        if width <= 0 || height <= 0 {
            return Err("Ekran boyutları alınamadı.".to_string());
        }

        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err("Ekran DC alınamadı.".to_string());
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            ReleaseDC(None, screen_dc);
            return Err("Bellek DC oluşturulamadı.".to_string());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // Top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default(); 1],
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(h) => h,
            Err(e) => {
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return Err(format!("DIB oluşturulamadı: {e}"));
            }
        };

        if bits.is_null() {
            let _ = DeleteObject(hbm);
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);
            return Err("DIB bellek adresi geçersiz.".to_string());
        }

        let old_obj = SelectObject(mem_dc, hbm);
        let blt_res = BitBlt(
            mem_dc,
            0,
            0,
            width,
            height,
            screen_dc,
            origin_x,
            origin_y,
            SRCCOPY | CAPTUREBLT,
        );

        let pixel_count = (width as usize) * (height as usize);
        let mut pixels = vec![0u32; pixel_count];

        if blt_res.is_ok() {
            let src_slice = std::slice::from_raw_parts(bits as *const u32, pixel_count);
            for (dst, &src) in pixels.iter_mut().zip(src_slice.iter()) {
                *dst = src | 0xFF000000;
            }
        }

        SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);

        if let Err(e) = blt_res {
            return Err(format!("BitBlt başarısız: {e}"));
        }

        Ok(CapturedImage {
            width,
            height,
            origin_x,
            origin_y,
            pixels,
        })
    }
}
