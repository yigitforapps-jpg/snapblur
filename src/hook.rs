use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RSHIFT, VK_RWIN, VK_S, VK_SNAPSHOT,
    VK_T,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const WM_TRIGGER_CAPTURE: u32 = WM_APP + 101;
pub const WM_TRIGGER_TEXT_CAPTURE: u32 = WM_APP + 102;

static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static INTERCEPT_WIN_SHIFT_S: AtomicBool = AtomicBool::new(true);
static INTERCEPT_PRINTSCREEN: AtomicBool = AtomicBool::new(false);
static OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);
static SWALLOWED_S: AtomicBool = AtomicBool::new(false);
static SWALLOWED_T: AtomicBool = AtomicBool::new(false);
static SWALLOWED_PRTSC: AtomicBool = AtomicBool::new(false);

pub struct KeyboardHook {
    hhook: HHOOK,
}

impl KeyboardHook {
    pub fn install(target_hwnd: HWND) -> Result<Self, String> {
        TARGET_HWND.store(target_hwnd.0 as isize, Ordering::SeqCst);
        unsafe {
            let hhook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0)
                .map_err(|e| format!("Klavye kancası kurulamadı: {e}"))?;
            Ok(Self { hhook })
        }
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        if !self.hhook.is_invalid() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.hhook);
            }
        }
    }
}

pub fn set_intercept_win_shift_s(enabled: bool) {
    INTERCEPT_WIN_SHIFT_S.store(enabled, Ordering::Relaxed);
}

pub fn is_intercept_win_shift_s() -> bool {
    INTERCEPT_WIN_SHIFT_S.load(Ordering::Relaxed)
}

pub fn set_intercept_printscreen(enabled: bool) {
    INTERCEPT_PRINTSCREEN.store(enabled, Ordering::Relaxed);
}

pub fn is_intercept_printscreen() -> bool {
    INTERCEPT_PRINTSCREEN.load(Ordering::Relaxed)
}

pub fn set_overlay_active(active: bool) {
    OVERLAY_ACTIVE.store(active, Ordering::Relaxed);
}

#[inline]
unsafe fn is_key_down(vk: VIRTUAL_KEY) -> bool {
    (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0
}

/// Sends a harmless dummy key so releasing Win does not trigger the Start Menu.
unsafe fn suppress_start_menu() {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0xFC), // VK_NONAME
                    wScan: 0,
                    dwFlags: Default::default(),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0xFC),
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
}

unsafe extern "system" fn ll_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0 as u32;
        let vk = VIRTUAL_KEY(kb.vkCode as u16);

        // Swallow matching key-up for previously intercepted S / T
        if vk == VK_S && (msg == WM_KEYUP || msg == WM_SYSKEYUP) {
            if SWALLOWED_S.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
        }
        if vk == VK_T && (msg == WM_KEYUP || msg == WM_SYSKEYUP) {
            if SWALLOWED_T.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
        }

        // Swallow matching key-up for previously intercepted PrintScreen
        if vk == VK_SNAPSHOT && (msg == WM_KEYUP || msg == WM_SYSKEYUP) {
            if SWALLOWED_PRTSC.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
        }

        if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
            // Win + Shift + S interception
            if vk == VK_S && INTERCEPT_WIN_SHIFT_S.load(Ordering::Relaxed) {
                let win_down = is_key_down(VK_LWIN) || is_key_down(VK_RWIN);
                let shift_down = is_key_down(VK_LSHIFT) || is_key_down(VK_RSHIFT);
                let ctrl_down = is_key_down(VK_CONTROL);
                let alt_down = is_key_down(VK_MENU);

                if win_down && shift_down && !ctrl_down && !alt_down {
                    SWALLOWED_S.store(true, Ordering::SeqCst);
                    suppress_start_menu();

                    if !OVERLAY_ACTIVE.load(Ordering::Relaxed) {
                        let raw_hwnd = TARGET_HWND.load(Ordering::SeqCst);
                        if raw_hwnd != 0 {
                            let _ = PostMessageW(
                                HWND(raw_hwnd as *mut _),
                                WM_TRIGGER_CAPTURE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    return LRESULT(1);
                }
            }

            // Win + Shift + T -> Instant Text Copy (OCR) Mode
            if vk == VK_T && INTERCEPT_WIN_SHIFT_S.load(Ordering::Relaxed) {
                let win_down = is_key_down(VK_LWIN) || is_key_down(VK_RWIN);
                let shift_down = is_key_down(VK_LSHIFT) || is_key_down(VK_RSHIFT);
                let ctrl_down = is_key_down(VK_CONTROL);
                let alt_down = is_key_down(VK_MENU);

                if win_down && shift_down && !ctrl_down && !alt_down {
                    SWALLOWED_T.store(true, Ordering::SeqCst);
                    suppress_start_menu();

                    if !OVERLAY_ACTIVE.load(Ordering::Relaxed) {
                        let raw_hwnd = TARGET_HWND.load(Ordering::SeqCst);
                        if raw_hwnd != 0 {
                            let _ = PostMessageW(
                                HWND(raw_hwnd as *mut _),
                                WM_TRIGGER_TEXT_CAPTURE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    return LRESULT(1);
                }
            }

            // Optional PrintScreen interception
            if vk == VK_SNAPSHOT && INTERCEPT_PRINTSCREEN.load(Ordering::Relaxed) {
                let alt_down = is_key_down(VK_MENU);
                if !alt_down {
                    SWALLOWED_PRTSC.store(true, Ordering::SeqCst);
                    if !OVERLAY_ACTIVE.load(Ordering::Relaxed) {
                        let raw_hwnd = TARGET_HWND.load(Ordering::SeqCst);
                        if raw_hwnd != 0 {
                            let _ = PostMessageW(
                                HWND(raw_hwnd as *mut _),
                                WM_TRIGGER_CAPTURE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    return LRESULT(1);
                }
            }

            // Win + Shift + T -> Instant Text Copy (OCR) Mode
            if vk == VK_T && INTERCEPT_WIN_SHIFT_S.load(Ordering::Relaxed) {
                let win_down = is_key_down(VK_LWIN) || is_key_down(VK_RWIN);
                let shift_down = is_key_down(VK_LSHIFT) || is_key_down(VK_RSHIFT);
                let ctrl_down = is_key_down(VK_CONTROL);
                let alt_down = is_key_down(VK_MENU);

                if win_down && shift_down && !ctrl_down && !alt_down {
                    SWALLOWED_T.store(true, Ordering::SeqCst);
                    suppress_start_menu();

                    if !OVERLAY_ACTIVE.load(Ordering::Relaxed) {
                        let raw_hwnd = TARGET_HWND.load(Ordering::SeqCst);
                        if raw_hwnd != 0 {
                            let _ = PostMessageW(
                                HWND(raw_hwnd as *mut _),
                                WM_TRIGGER_TEXT_CAPTURE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    return LRESULT(1);
                }
            }
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}
