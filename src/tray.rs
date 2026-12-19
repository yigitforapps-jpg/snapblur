use crate::history::CaptureHistory;
use crate::hook::{is_intercept_printscreen, is_intercept_win_shift_s};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 200;

pub const CMD_CAPTURE: usize = 1001;
pub const CMD_CAPTURE_TEXT: usize = 1007;
pub const CMD_COPY_LAST: usize = 1002;
pub const CMD_CLEAR_HISTORY: usize = 1003;
pub const CMD_TOGGLE_WIN_SHIFT_S: usize = 1004;
pub const CMD_TOGGLE_PRINTSCREEN: usize = 1005;
pub const CMD_TOGGLE_STARTUP: usize = 1006;
pub const CMD_EXIT: usize = 1099;
pub const CMD_HISTORY_BASE: usize = 2000;

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "SnapBlur";

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
}

impl TrayIcon {
    pub fn create(hwnd: HWND) -> Result<Self, String> {
        let hicon = create_programmatic_icon()?;
        let mut nid = make_nid(hwnd, hicon);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        write_wide_buf(
            &mut nid.szTip,
            "SnapBlur — Ekran Görüntüsü (Win+Shift+S) • Yazı Kopyala (Win+Shift+T)",
        );

        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                let _ = DestroyIcon(hicon);
                return Err("Sistem tepsisi ikonu eklenemedi.".to_string());
            }
        }

        Ok(Self { hwnd, hicon })
    }

    pub fn show_balloon(&self, title: &str, message: &str) {
        let mut nid = make_nid(self.hwnd, self.hicon);
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        write_wide_buf(&mut nid.szInfoTitle, title);
        write_wide_buf(&mut nid.szInfo, message);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(&self, history: &CaptureHistory) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };

            let _ = append_item(menu, MF_STRING, CMD_CAPTURE, "Ekran Görüntüsü Al  (Win+Shift+S)");
            let _ = append_item(menu, MF_STRING, CMD_CAPTURE_TEXT, "Yazı Kopyala (OCR)  (Win+Shift+T)");

            // History submenu
            if let Ok(hist_menu) = CreatePopupMenu() {
                let entries = history.entries();
                if entries.is_empty() {
                    let _ = append_item(hist_menu, MF_STRING | MF_GRAYED, 0, "(Henüz yakalama yok)");
                } else {
                    let _ = append_item(
                        hist_menu,
                        MF_STRING,
                        CMD_COPY_LAST,
                        "Son Yakalamayı Panoya Kopyala",
                    );
                    let _ = AppendMenuW(hist_menu, MF_SEPARATOR, 0, PCWSTR::null());
                    for (i, entry) in entries.iter().enumerate() {
                        let label = format!(
                            "{}.  {}  —  {}×{}  (Düzenle)",
                            i + 1,
                            entry.timestamp,
                            entry.width,
                            entry.height
                        );
                        let _ = append_item(hist_menu, MF_STRING, CMD_HISTORY_BASE + i, &label);
                    }
                    let _ = AppendMenuW(hist_menu, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ = append_item(hist_menu, MF_STRING, CMD_CLEAR_HISTORY, "Geçmişi Temizle");
                }

                let hist_title = format!("Geçmiş ({})", entries.len());
                let wide_title = to_wide(&hist_title);
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    hist_menu.0 as usize,
                    PCWSTR(wide_title.as_ptr()),
                );
            }

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let wss_flag = if is_intercept_win_shift_s() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = append_item(menu, wss_flag, CMD_TOGGLE_WIN_SHIFT_S, "Win+Shift+S Kısayolunu Yakala");

            let prt_flag = if is_intercept_printscreen() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = append_item(menu, prt_flag, CMD_TOGGLE_PRINTSCREEN, "PrintScreen Tuşunu Yakala");

            let start_flag = if is_startup_enabled() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = append_item(menu, start_flag, CMD_TOGGLE_STARTUP, "Windows ile Başlat");

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = append_item(menu, MF_STRING, CMD_EXIT, "Çıkış");

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let nid = make_nid(self.hwnd, self.hicon);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyIcon(self.hicon);
        }
    }
}

fn make_nid(hwnd: HWND, hicon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.hIcon = hicon;
    nid
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn write_wide_buf(dst: &mut [u16], text: &str) {
    dst.fill(0);
    for (i, ch) in text.encode_utf16().take(dst.len().saturating_sub(1)).enumerate() {
        dst[i] = ch;
    }
}

unsafe fn append_item(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &str,
) -> windows::core::Result<()> {
    let wide = to_wide(text);
    AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()))
}

/// Generates a crisp 32x32 ARGB camera/blur icon in memory (no external .ico file needed).
fn create_programmatic_icon() -> Result<HICON, String> {
    const SIZE: i32 = 32;
    unsafe {
        let screen_dc = GetDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [Default::default(); 1],
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_color: HBITMAP =
            CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("İkon DIB hatası: {e}"))?;
        ReleaseDC(None, screen_dc);

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (SIZE * SIZE) as usize);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let idx = (y * SIZE + x) as usize;
                let dx = (x as f32) - 15.5;
                let dy = (y as f32) - 15.5;
                let dist = (dx * dx + dy * dy).sqrt();

                // Rounded square background (vibrant blue-cyan gradient)
                let rx = (x - 15).abs().max(0);
                let ry = (y - 15).abs().max(0);
                let corner_dx = (rx - 9).max(0) as f32;
                let corner_dy = (ry - 9).max(0) as f32;
                let corner_d = (corner_dx * corner_dx + corner_dy * corner_dy).sqrt();

                if corner_d > 6.2 {
                    pixels[idx] = 0x00000000;
                    continue;
                }

                // Gradient from #2563EB (top-left) to #06B6D4 (bottom-right)
                let t = ((x + y) as f32 / 62.0).clamp(0.0, 1.0);
                let r = (37.0 + t * (6.0 - 37.0)) as u32;
                let g = (99.0 + t * (182.0 - 99.0)) as u32;
                let b = (235.0 + t * (212.0 - 235.0)) as u32;
                let mut col = 0xFF000000 | (r << 16) | (g << 8) | b;

                // Crisp viewfinder brackets
                let in_bracket = ((x == 6 || x == 7) && ((6..=11).contains(&y) || (20..=25).contains(&y)))
                    || ((x == 24 || x == 25) && ((6..=11).contains(&y) || (20..=25).contains(&y)))
                    || ((y == 6 || y == 7) && ((6..=11).contains(&x) || (20..=25).contains(&x)))
                    || ((y == 24 || y == 25) && ((6..=11).contains(&x) || (20..=25).contains(&x)));

                if in_bracket {
                    col = 0xFFFFFFFF;
                } else if (dist - 5.2).abs() < 1.25 {
                    col = 0xFFFFFFFF;
                } else if dist < 2.2 {
                    col = 0xE0E0F2FE;
                }

                pixels[idx] = col;
            }
        }

        let mask_bytes = vec![0u8; (SIZE * SIZE / 8) as usize];
        let hbm_mask = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bytes.as_ptr() as *const _));

        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii).map_err(|e| format!("CreateIconIndirect hatası: {e}"))?;
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        Ok(hicon)
    }
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide(RUN_KEY_PATH);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val_name = to_wide(RUN_VALUE_NAME);
        let exists = RegQueryValueExW(hkey, PCWSTR(val_name.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_startup_enabled(enable: bool) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide(RUN_KEY_PATH);
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("Registry açılamadı: {e}"))?;

        let val_name = to_wide(RUN_VALUE_NAME);
        let res = if enable {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Exe yolu alınamadı: {e}"))?;
            let quoted = format!("\"{}\"", exe.display());
            let wide_val = to_wide(&quoted);
            let bytes = std::slice::from_raw_parts(
                wide_val.as_ptr() as *const u8,
                wide_val.len() * 2,
            );
            RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Başlangıç anahtarı yazılamadı: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        res
    }
}
