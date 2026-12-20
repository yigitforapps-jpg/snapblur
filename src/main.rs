#![windows_subsystem = "windows"]

mod blur;
mod capture;
mod clipboard;
mod draw;
mod history;
mod hook;
mod ocr;
mod overlay;
mod tray;

use crate::capture::capture_virtual_screen;
use crate::clipboard::copy_image_to_clipboard;
use crate::history::CaptureHistory;
use crate::hook::{
    is_intercept_printscreen, is_intercept_win_shift_s, set_intercept_printscreen,
    set_intercept_win_shift_s, KeyboardHook, WM_TRIGGER_CAPTURE, WM_TRIGGER_TEXT_CAPTURE,
};
use crate::ocr::preview_snippet;
use crate::overlay::{run_overlay, wrap_image_on_screen_canvas, OverlayMode, OverlayOutcome};
use crate::tray::{
    is_startup_enabled, set_startup_enabled, TrayIcon, CMD_CAPTURE, CMD_CAPTURE_TEXT,
    CMD_CLEAR_HISTORY, CMD_COPY_LAST, CMD_EXIT, CMD_HISTORY_BASE, CMD_TOGGLE_PRINTSCREEN,
    CMD_TOGGLE_STARTUP, CMD_TOGGLE_WIN_SHIFT_S, WM_TRAY_ICON,
};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, PostQuitMessage, RegisterClassW, SetWindowLongPtrW,
    TranslateMessage, GWLP_USERDATA, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_RBUTTONUP, WNDCLASSW,
};

const HOST_CLASS: &str = "SnapBlurHostWindow";
const MUTEX_NAME: &str = "Local\\SnapBlurSingleInstanceMutex";

struct AppState {
    tray: Option<TrayIcon>,
    history: CaptureHistory,
    capturing: bool,
}

impl AppState {
    fn trigger_live_capture(&mut self, mode: OverlayMode) {
        if self.capturing {
            return;
        }
        self.capturing = true;

        match capture_virtual_screen() {
            Ok(img) => {
                match run_overlay(img, None, mode) {
                    Ok(OverlayOutcome::Completed(final_img)) => {
                        let _ = self.history.push(&final_img);
                        if let Some(ref tray) = self.tray {
                            tray.show_balloon(
                                "SnapBlur",
                                &format!(
                                    "Görüntü ({}×{}) panoya kopyalandı ve geçmişe eklendi.",
                                    final_img.width, final_img.height
                                ),
                            );
                        }
                    }
                    Ok(OverlayOutcome::CompletedWithText(final_img, text)) => {
                        let _ = self.history.push(&final_img);
                        let snippet = preview_snippet(&text, 75);
                        if let Some(ref tray) = self.tray {
                            tray.show_balloon(
                                "SnapBlur — SS + Yazı Kopyalandı",
                                &format!(
                                    "1) Ekran görüntüsü ({}×{}) geçmişe ve Win+V panosuna alındı\n2) Yazı panoda hazır: \"{}\"",
                                    final_img.width, final_img.height, snippet
                                ),
                            );
                        }
                    }
                    Ok(OverlayOutcome::TextCopied(text)) => {
                        let snippet = preview_snippet(&text, 90);
                        let count = text.chars().count();
                        if let Some(ref tray) = self.tray {
                            tray.show_balloon(
                                "SnapBlur — Yazı Kopyalandı",
                                &format!("{count} karakter panoya alındı:\n\"{snippet}\""),
                            );
                        }
                    }
                    Ok(OverlayOutcome::Cancelled) | Err(_) => {}
                }
            }
            Err(e) => {
                if let Some(ref tray) = self.tray {
                    tray.show_balloon("SnapBlur Hatası", &e);
                }
            }
        }

        self.capturing = false;
    }

    fn reopen_history_item(&mut self, index: usize) {
        if self.capturing {
            return;
        }
        let Some(Ok(img)) = self.history.get_image(index) else {
            return;
        };
        self.capturing = true;

        let (ox, oy, sw, sh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        let (canvas, sel_hint) = wrap_image_on_screen_canvas(&img, ox, oy, sw, sh);
        match run_overlay(canvas, Some(sel_hint), OverlayMode::Normal) {
            Ok(OverlayOutcome::Completed(final_img)) => {
                let _ = self.history.push(&final_img);
                if let Some(ref tray) = self.tray {
                    tray.show_balloon("SnapBlur", "Düzenlenen görüntü panoya kopyalandı.");
                }
            }
            Ok(OverlayOutcome::CompletedWithText(final_img, text)) => {
                let _ = self.history.push(&final_img);
                let snippet = preview_snippet(&text, 75);
                if let Some(ref tray) = self.tray {
                    tray.show_balloon(
                        "SnapBlur — SS + Yazı Kopyalandı",
                        &format!("Önce ekran görüntüsü, ardından yazı panoya alındı: \"{snippet}\""),
                    );
                }
            }
            _ => {}
        }

        self.capturing = false;
    }

    fn copy_last_history(&self) {
        if let Some(Ok(img)) = self.history.get_image(0) {
            if copy_image_to_clipboard(&img).is_ok() {
                if let Some(ref tray) = self.tray {
                    tray.show_balloon("SnapBlur", "Son yakalama panoya kopyalandı.");
                }
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn main() {
    unsafe {
        // Per-monitor DPI awareness for pixel-accurate 4K / multi-monitor capture
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Single-instance guard
        let mutex_name = to_wide(MUTEX_NAME);
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let Ok(hmod) = GetModuleHandleW(None) else {
            return;
        };
        let hinst: HINSTANCE = hmod.into();
        let class_name = to_wide(HOST_CLASS);

        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinst,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };

        let mut app = Box::new(AppState {
            tray: None,
            history: CaptureHistory::new(),
            capturing: false,
        });

        let Ok(tray) = TrayIcon::create(hwnd) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        tray.show_balloon(
            "SnapBlur Hazır",
            "Win+Shift+S: Ekran Görüntüsü & Blur\nWin+Shift+T: Ekrandan Anında Yazı Kopyala (OCR)",
        );
        app.tray = Some(tray);

        let _hook = match KeyboardHook::install(hwnd) {
            Ok(h) => h,
            Err(_) => {
                let _ = DestroyWindow(hwnd);
                return;
            }
        };

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *app as *mut AppState) as isize);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = &mut *ptr;

    match msg {
        WM_TRIGGER_CAPTURE => {
            app.trigger_live_capture(OverlayMode::Normal);
            LRESULT(0)
        }
        WM_TRIGGER_TEXT_CAPTURE => {
            app.trigger_live_capture(OverlayMode::QuickTextCopy);
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP {
                if let Some(ref tray) = app.tray {
                    tray.show_context_menu(&app.history);
                }
            } else if event == WM_LBUTTONDBLCLK {
                app.trigger_live_capture(OverlayMode::Normal);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                CMD_CAPTURE => app.trigger_live_capture(OverlayMode::Normal),
                CMD_CAPTURE_TEXT => app.trigger_live_capture(OverlayMode::QuickTextCopy),
                CMD_COPY_LAST => app.copy_last_history(),
                CMD_CLEAR_HISTORY => {
                    app.history.clear();
                    if let Some(ref tray) = app.tray {
                        tray.show_balloon("SnapBlur", "Yakalama geçmişi temizlendi.");
                    }
                }
                CMD_TOGGLE_WIN_SHIFT_S => {
                    set_intercept_win_shift_s(!is_intercept_win_shift_s());
                }
                CMD_TOGGLE_PRINTSCREEN => {
                    set_intercept_printscreen(!is_intercept_printscreen());
                }
                CMD_TOGGLE_STARTUP => {
                    let next = !is_startup_enabled();
                    let _ = set_startup_enabled(next);
                }
                CMD_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                c if c >= CMD_HISTORY_BASE && c < CMD_HISTORY_BASE + history::MAX_HISTORY => {
                    app.reopen_history_item(c - CMD_HISTORY_BASE);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
