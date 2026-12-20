use crate::blur::{apply_blur_brush, apply_blur_rect, BlurMode};
use crate::capture::{CapturedImage, RectI};
use crate::clipboard::{copy_image_to_clipboard, copy_text_to_clipboard};
use crate::draw::{
    blit_with_dim, draw_arrow, draw_circle_outline, draw_dashed_rect, draw_rect_outline,
    draw_text_gdi, draw_thick_line, fill_rect_alpha, fill_rounded_rect, rgb_to_bgra,
};
use crate::history::{default_filename, save_image_as_png};
use crate::hook::set_overlay_active;
use crate::ocr::{preview_snippet, recognize_text_offline};
use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject,
    EndPaint, GetDC, InvalidateRect, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, FF_SWISS, FW_NORMAL, FW_SEMIBOLD, HBITMAP, HDC, HFONT, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetSaveFileNameW, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_ADD, VK_C, VK_CONTROL, VK_ESCAPE,
    VK_F, VK_L, VK_MENU, VK_O, VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN, VK_S, VK_SUBTRACT, VK_T,
    VK_Y, VK_Z,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, LoadCursorW, RegisterClassW, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA,
    HWND_TOPMOST, IDC_CROSS, MSG, SWP_SHOWWINDOW, SW_SHOW, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN,
    WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const OVERLAY_CLASS: &str = "SnapBlurOverlayWindow";
const TOAST_TIMER_ID: usize = 77;
const MAX_UNDO: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverlayMode {
    Normal,
    QuickTextCopy,
}

pub enum OverlayOutcome {
    Cancelled,
    Completed(CapturedImage),
    CompletedWithText(CapturedImage, String),
    TextCopied(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    BlurRect,
    BlurBrush,
    Arrow,
    Rect,
    Pen,
    Eyedropper,
    OcrRect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragMode {
    None,
    Selecting { start_x: i32, start_y: i32 },
    MovingSel { offset_x: i32, offset_y: i32 },
    ResizingSel { handle: ResizeHandle },
    BlurRectDrag { start_x: i32, start_y: i32 },
    BlurBrushDrag,
    ArrowDrag { start_x: i32, start_y: i32 },
    RectDrag { start_x: i32, start_y: i32 },
    PenDrag,
    OcrRectDrag { start_x: i32, start_y: i32 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizeHandle {
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonAction {
    Tool(Tool),
    BlurMode(BlurMode),
    IntensityDown,
    IntensityUp,
    Undo,
    Redo,
    Ocr,
    Save,
    Copy,
    Cancel,
}

struct ToolbarButton {
    rect: RectI,
    label: String,
    action: ButtonAction,
    active: bool,
    primary: bool,
    accent: bool,
    danger: bool,
}

struct OverlayState {
    hwnd: HWND,
    mode: OverlayMode,
    working: CapturedImage,
    undo_stack: Vec<Vec<u32>>,
    redo_stack: Vec<Vec<u32>>,

    selection: Option<RectI>,
    drag: DragMode,
    tool: Tool,
    blur_mode: BlurMode,
    intensity: i32,
    brush_radius: i32,
    draw_color: u32,
    show_loupe: bool,

    mouse_x: i32,
    mouse_y: i32,
    stroke_points: Vec<(i32, i32)>,
    pre_stroke_snapshot: Option<Vec<u32>>,

    buttons: Vec<ToolbarButton>,
    toolbar_bounds: RectI,
    hover_button: Option<usize>,

    toast: Option<String>,
    last_copied_text: Option<String>,
    outcome: OverlayOutcome,
    closed: bool,

    // Persistent double-buffer DIB
    mem_dc: HDC,
    dib_bm: HBITMAP,
    dib_pixels: *mut u32,
    font_ui: HFONT,
    font_bold: HFONT,
}

impl OverlayState {
    fn new(
        image: CapturedImage,
        initial_selection: Option<RectI>,
        mode: OverlayMode,
    ) -> Result<Box<Self>, String> {
        let w = image.width;
        let h = image.height;

        unsafe {
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                bmiColors: [Default::default(); 1],
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let dib_bm = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("Overlay DIB oluşturulamadı: {e}"))?;
            ReleaseDC(None, screen_dc);
            SelectObject(mem_dc, dib_bm);

            let face = to_wide("Segoe UI");
            let font_ui = CreateFontW(
                -13,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                PCWSTR(face.as_ptr()),
            );
            let font_bold = CreateFontW(
                -13,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET.0 as u32,
                OUT_DEFAULT_PRECIS.0 as u32,
                CLIP_DEFAULT_PRECIS.0 as u32,
                CLEARTYPE_QUALITY.0 as u32,
                (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                PCWSTR(face.as_ptr()),
            );

            let mut state = Box::new(Self {
                hwnd: HWND::default(),
                mode,
                working: image,
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
                selection: initial_selection,
                drag: DragMode::None,
                tool: Tool::BlurRect,
                blur_mode: BlurMode::Gaussian,
                intensity: 45,
                brush_radius: 22,
                draw_color: rgb_to_bgra(239, 68, 68), // Crisp crimson red
                show_loupe: true,
                mouse_x: w / 2,
                mouse_y: h / 2,
                stroke_points: Vec::new(),
                pre_stroke_snapshot: None,
                buttons: Vec::new(),
                toolbar_bounds: RectI::default(),
                hover_button: None,
                toast: None,
                last_copied_text: None,
                outcome: OverlayOutcome::Cancelled,
                closed: false,
                mem_dc,
                dib_bm,
                dib_pixels: bits as *mut u32,
                font_ui,
                font_bold,
            });
            state.rebuild_toolbar();
            Ok(state)
        }
    }

    fn push_undo(&mut self, snapshot: Vec<u32>) {
        self.undo_stack.push(snapshot);
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            let cur = std::mem::replace(&mut self.working.pixels, prev);
            self.redo_stack.push(cur);
            self.show_toast("Geri alındı");
            self.redraw();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            let cur = std::mem::replace(&mut self.working.pixels, next);
            self.undo_stack.push(cur);
            self.show_toast("İleri alındı");
            self.redraw();
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(msg.into());
        unsafe {
            let _ = SetTimer(self.hwnd, TOAST_TIMER_ID, 2000, None);
        }
        self.redraw();
    }

    fn redraw(&self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn close_with(&mut self, outcome: OverlayOutcome) {
        self.outcome = outcome;
        self.closed = true;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    fn finish_on_escape(&mut self) {
        let Some(sel) = self.selection else {
            self.close_with(OverlayOutcome::Cancelled);
            return;
        };
        if sel.w < 2 || sel.h < 2 {
            self.close_with(OverlayOutcome::Cancelled);
            return;
        }
        let cropped = self.working.crop(sel);
        if let Some(text) = self.last_copied_text.clone() {
            // 1) Copy screenshot FIRST so Windows Clipboard History (Win+V) and SnapBlur history get it
            let _ = copy_image_to_clipboard(&cropped);
            std::thread::sleep(std::time::Duration::from_millis(110));
            // 2) Copy recognized text SECOND so Ctrl+V immediately pastes the copied text!
            let _ = copy_text_to_clipboard(&text);
            self.close_with(OverlayOutcome::CompletedWithText(cropped, text));
        } else {
            match copy_image_to_clipboard(&cropped) {
                Ok(()) => self.close_with(OverlayOutcome::Completed(cropped)),
                Err(e) => self.show_toast(format!("Kopyalama hatası: {e}")),
            }
        }
    }

    fn copy_selection_and_finish(&mut self) {
        let Some(sel) = self.selection else {
            self.show_toast("Önce bir alan seçin");
            return;
        };
        if sel.w < 2 || sel.h < 2 {
            self.show_toast("Seçilen alan çok küçük");
            return;
        }
        let cropped = self.working.crop(sel);
        match copy_image_to_clipboard(&cropped) {
            Ok(()) => self.close_with(OverlayOutcome::Completed(cropped)),
            Err(e) => self.show_toast(format!("Kopyalama hatası: {e}")),
        }
    }

    fn save_selection_as_png(&mut self) {
        let Some(sel) = self.selection else {
            self.show_toast("Önce bir alan seçin");
            return;
        };
        if sel.w < 2 || sel.h < 2 {
            self.show_toast("Seçilen alan çok küçük");
            return;
        }
        let cropped = self.working.crop(sel);
        if let Some(path) = show_save_png_dialog(self.hwnd, &default_filename()) {
            match save_image_as_png(&cropped, &path) {
                Ok(()) => {
                    let _ = copy_image_to_clipboard(&cropped);
                    self.close_with(OverlayOutcome::Completed(cropped));
                }
                Err(e) => self.show_toast(format!("Kaydetme hatası: {e}")),
            }
        }
    }

    fn run_ocr_on_rect(&mut self, region: RectI, close_on_success: bool) {
        if region.w < 6 || region.h < 6 {
            self.show_toast("Yazı okumak için daha geniş bir alan sürükleyin");
            return;
        }
        let cropped = self.working.crop(region);
        match recognize_text_offline(&cropped) {
            Ok(text) if text.trim().is_empty() => {
                if close_on_success {
                    self.selection = None;
                }
                self.show_toast("Seçilen bölgede yazı bulunamadı — tekrar sürükleyin");
            }
            Ok(text) => {
                let snippet = preview_snippet(&text, 40);
                match copy_text_to_clipboard(&text) {
                    Ok(()) => {
                        if close_on_success {
                            self.close_with(OverlayOutcome::TextCopied(text));
                        } else {
                            self.last_copied_text = Some(text);
                            self.show_toast(format!("Yazı kopyalandı: \"{snippet}\"  •  [Esc] SS → Yazı"));
                        }
                    }
                    Err(e) => self.show_toast(format!("Pano hatası: {e}")),
                }
            }
            Err(e) => self.show_toast(format!("Yazı okuma hatası: {e}")),
        }
    }

    fn copy_pixel_hex(&mut self) {
        let px = self.working.pixel_at(self.mouse_x, self.mouse_y);
        let r = (px >> 16) & 0xFF;
        let g = (px >> 8) & 0xFF;
        let b = px & 0xFF;
        let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
        match copy_text_to_clipboard(&hex) {
            Ok(()) => self.show_toast(format!("Renk kopyalandı: {hex}  RGB({r},{g},{b})")),
            Err(e) => self.show_toast(format!("Pano hatası: {e}")),
        }
    }

    fn rebuild_toolbar(&mut self) {
        self.buttons.clear();
        self.toolbar_bounds = RectI::default();

        if self.mode == OverlayMode::QuickTextCopy {
            return;
        }
        let Some(sel) = self.selection else {
            return;
        };
        if matches!(self.drag, DragMode::Selecting { .. }) {
            return;
        }

        let is_blur_tool = matches!(self.tool, Tool::BlurRect | Tool::BlurBrush);

        // Row 1: Tools + Actions (label, action, active, primary, accent, danger, width)
        let row1_specs: Vec<(String, ButtonAction, bool, bool, bool, bool, i32)> = vec![
            ("Blur Kutu".into(), ButtonAction::Tool(Tool::BlurRect), self.tool == Tool::BlurRect, false, false, false, 68),
            ("Blur Fırça".into(), ButtonAction::Tool(Tool::BlurBrush), self.tool == Tool::BlurBrush, false, false, false, 70),
            ("Ok".into(), ButtonAction::Tool(Tool::Arrow), self.tool == Tool::Arrow, false, false, false, 34),
            ("Kutu".into(), ButtonAction::Tool(Tool::Rect), self.tool == Tool::Rect, false, false, false, 42),
            ("Kalem".into(), ButtonAction::Tool(Tool::Pen), self.tool == Tool::Pen, false, false, false, 48),
            ("Renk".into(), ButtonAction::Tool(Tool::Eyedropper), self.tool == Tool::Eyedropper, false, false, false, 44),
            ("↶".into(), ButtonAction::Undo, false, false, false, false, 28),
            ("↷".into(), ButtonAction::Redo, false, false, false, false, 28),
            ("Yazı Kopyala".into(), ButtonAction::Ocr, self.tool == Tool::OcrRect, false, true, false, 84),
            ("Kaydet".into(), ButtonAction::Save, false, false, false, false, 54),
            ("Kopyala".into(), ButtonAction::Copy, false, true, false, false, 62),
            ("✕".into(), ButtonAction::Cancel, false, false, false, true, 28),
        ];

        // Row 2: Blur modes + intensity (always visible when blur tool selected)
        let row2_specs: Vec<(String, ButtonAction, bool, i32)> = if is_blur_tool {
            vec![
                ("1 Gaussian".into(), ButtonAction::BlurMode(BlurMode::Gaussian), self.blur_mode == BlurMode::Gaussian, 78),
                ("2 Mozaik".into(), ButtonAction::BlurMode(BlurMode::Mosaic), self.blur_mode == BlurMode::Mosaic, 68),
                ("3 Buzlu".into(), ButtonAction::BlurMode(BlurMode::FrostedGlass), self.blur_mode == BlurMode::FrostedGlass, 62),
                ("4 Hareket".into(), ButtonAction::BlurMode(BlurMode::Motion), self.blur_mode == BlurMode::Motion, 74),
                ("5 Sansür".into(), ButtonAction::BlurMode(BlurMode::SolidRedact), self.blur_mode == BlurMode::SolidRedact, 68),
                ("−".into(), ButtonAction::IntensityDown, false, 28),
                (format!("Güç %{}", self.intensity), ButtonAction::IntensityUp, false, 68),
                ("+".into(), ButtonAction::IntensityUp, false, 28),
            ]
        } else {
            Vec::new()
        };

        let pad = 6;
        let gap = 4;
        let btn_h = 28;
        let row1_w: i32 = row1_specs.iter().map(|s| s.6).sum::<i32>()
            + gap * (row1_specs.len() as i32 - 1)
            + pad * 2;
        let row2_w: i32 = if row2_specs.is_empty() {
            0
        } else {
            row2_specs.iter().map(|s| s.3).sum::<i32>()
                + gap * (row2_specs.len() as i32 - 1)
                + pad * 2
        };

        let bar_w = row1_w.max(row2_w);
        let bar_h = if row2_specs.is_empty() {
            pad * 2 + btn_h
        } else {
            pad * 2 + btn_h * 2 + gap
        };

        let screen_w = self.working.width;
        let screen_h = self.working.height;
        let mut bx = sel.x.clamp(8, (screen_w - bar_w - 8).max(8));
        let mut by = sel.bottom() + 10;
        if by + bar_h + 8 > screen_h {
            by = sel.y - bar_h - 10;
        }
        if by < 8 {
            by = (screen_h - bar_h - 12).max(8);
            bx = ((screen_w - bar_w) / 2).max(8);
        }

        self.toolbar_bounds = RectI {
            x: bx,
            y: by,
            w: bar_w,
            h: bar_h,
        };

        let mut cx = bx + pad;
        let cy1 = by + pad;
        for (label, action, active, primary, accent, danger, bw) in row1_specs {
            self.buttons.push(ToolbarButton {
                rect: RectI { x: cx, y: cy1, w: bw, h: btn_h },
                label,
                action,
                active,
                primary,
                accent,
                danger,
            });
            cx += bw + gap;
        }

        if !row2_specs.is_empty() {
            let mut cx2 = bx + pad;
            let cy2 = by + pad + btn_h + gap;
            for (label, action, active, bw) in row2_specs {
                self.buttons.push(ToolbarButton {
                    rect: RectI { x: cx2, y: cy2, w: bw, h: btn_h },
                    label,
                    action,
                    active,
                    primary: false,
                    accent: false,
                    danger: false,
                });
                cx2 += bw + gap;
            }
        }
    }

    fn hit_test_button(&self, x: i32, y: i32) -> Option<usize> {
        self.buttons.iter().position(|b| b.rect.contains(x, y))
    }

    fn hit_test_handle(&self, x: i32, y: i32) -> Option<ResizeHandle> {
        let sel = self.selection?;
        let r = 8;
        let handles = [
            (sel.x, sel.y, ResizeHandle::NW),
            (sel.x + sel.w / 2, sel.y, ResizeHandle::N),
            (sel.right(), sel.y, ResizeHandle::NE),
            (sel.right(), sel.y + sel.h / 2, ResizeHandle::E),
            (sel.right(), sel.bottom(), ResizeHandle::SE),
            (sel.x + sel.w / 2, sel.bottom(), ResizeHandle::S),
            (sel.x, sel.bottom(), ResizeHandle::SW),
            (sel.x, sel.y + sel.h / 2, ResizeHandle::W),
        ];
        for (hx, hy, h) in handles {
            if (x - hx).abs() <= r && (y - hy).abs() <= r {
                return Some(h);
            }
        }
        None
    }

    fn handle_button_click(&mut self, action: ButtonAction) {
        match action {
            ButtonAction::Tool(t) => {
                self.tool = t;
                if t == Tool::Eyedropper {
                    self.show_loupe = true;
                }
                self.rebuild_toolbar();
                self.redraw();
            }
            ButtonAction::BlurMode(m) => {
                self.blur_mode = m;
                self.rebuild_toolbar();
                self.redraw();
            }
            ButtonAction::IntensityDown => {
                self.intensity = (self.intensity - 10).clamp(10, 100);
                self.rebuild_toolbar();
                self.redraw();
            }
            ButtonAction::IntensityUp => {
                self.intensity = (self.intensity + 10).clamp(10, 100);
                self.rebuild_toolbar();
                self.redraw();
            }
            ButtonAction::Undo => self.undo(),
            ButtonAction::Redo => self.redo(),
            ButtonAction::Ocr => {
                self.tool = Tool::OcrRect;
                self.rebuild_toolbar();
                self.show_toast("Yazı Kopyala aktif — kopyalanacak yazının üstünü sürükleyip seçin");
            }
            ButtonAction::Save => self.save_selection_as_png(),
            ButtonAction::Copy => self.copy_selection_and_finish(),
            ButtonAction::Cancel => self.close_with(OverlayOutcome::Cancelled),
        }
    }

    fn on_lbutton_down(&mut self, x: i32, y: i32) {
        self.mouse_x = x;
        self.mouse_y = y;

        // 1) Toolbar button hit?
        if let Some(idx) = self.hit_test_button(x, y) {
            let action = self.buttons[idx].action;
            self.handle_button_click(action);
            return;
        }
        if !self.toolbar_bounds.is_empty() && self.toolbar_bounds.contains(x, y) {
            return;
        }

        // 2) No selection yet -> start dragging selection rectangle
        let Some(sel) = self.selection else {
            self.drag = DragMode::Selecting { start_x: x, start_y: y };
            self.selection = Some(RectI { x, y, w: 1, h: 1 });
            unsafe {
                SetCapture(self.hwnd);
            }
            self.redraw();
            return;
        };

        // 3) Eyedropper tool: click anywhere copies pixel HEX
        if self.tool == Tool::Eyedropper {
            self.copy_pixel_hex();
            return;
        }

        // 3b) OCR region tool: drag anywhere on screen (inside or outside selection) to copy exact text!
        if self.tool == Tool::OcrRect {
            self.drag = DragMode::OcrRectDrag { start_x: x, start_y: y };
            unsafe {
                SetCapture(self.hwnd);
            }
            self.redraw();
            return;
        }

        // 4) Resize handle hit?
        if let Some(handle) = self.hit_test_handle(x, y) {
            self.drag = DragMode::ResizingSel { handle };
            unsafe {
                SetCapture(self.hwnd);
            }
            return;
        }

        // 5) Inside selection -> Alt+Drag moves selection, otherwise applies active tool
        if sel.contains(x, y) {
            unsafe {
                SetCapture(self.hwnd);
            }
            let alt_down = unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
            if alt_down {
                self.drag = DragMode::MovingSel {
                    offset_x: x - sel.x,
                    offset_y: y - sel.y,
                };
                return;
            }
            match self.tool {
                Tool::BlurRect => {
                    self.drag = DragMode::BlurRectDrag { start_x: x, start_y: y };
                }
                Tool::BlurBrush => {
                    self.pre_stroke_snapshot = Some(self.working.pixels.clone());
                    self.stroke_points.clear();
                    self.stroke_points.push((x, y));
                    self.drag = DragMode::BlurBrushDrag;
                    self.apply_live_brush_preview();
                }
                Tool::Arrow => {
                    self.drag = DragMode::ArrowDrag { start_x: x, start_y: y };
                }
                Tool::Rect => {
                    self.drag = DragMode::RectDrag { start_x: x, start_y: y };
                }
                Tool::Pen => {
                    self.pre_stroke_snapshot = Some(self.working.pixels.clone());
                    self.stroke_points.clear();
                    self.stroke_points.push((x, y));
                    self.drag = DragMode::PenDrag;
                }
                Tool::Eyedropper | Tool::OcrRect => {}
            }
            self.redraw();
            return;
        }

        // 6) Outside selection -> start a fresh selection
        self.drag = DragMode::Selecting { start_x: x, start_y: y };
        self.selection = Some(RectI { x, y, w: 1, h: 1 });
        self.rebuild_toolbar();
        unsafe {
            SetCapture(self.hwnd);
        }
        self.redraw();
    }

    fn apply_live_brush_preview(&mut self) {
        if let (Some(snap), Some(sel)) = (&self.pre_stroke_snapshot, self.selection) {
            self.working.pixels.copy_from_slice(snap);
            apply_blur_brush(
                &mut self.working,
                &self.stroke_points,
                self.brush_radius,
                sel,
                self.blur_mode,
                self.intensity,
            );
        }
    }

    fn on_mouse_move(&mut self, x: i32, y: i32) {
        let cx = x.clamp(0, self.working.width - 1);
        let cy = y.clamp(0, self.working.height - 1);
        self.mouse_x = cx;
        self.mouse_y = cy;

        match self.drag {
            DragMode::None => {
                let new_hover = self.hit_test_button(cx, cy);
                if new_hover != self.hover_button
                    || self.selection.is_none()
                    || self.tool == Tool::Eyedropper
                    || self.tool == Tool::BlurBrush
                {
                    self.hover_button = new_hover;
                    self.redraw();
                }
            }
            DragMode::Selecting { start_x, start_y } => {
                self.selection = Some(RectI::from_points(start_x, start_y, cx, cy));
                self.redraw();
            }
            DragMode::MovingSel { offset_x, offset_y } => {
                if let Some(mut sel) = self.selection {
                    sel.x = (cx - offset_x).clamp(0, (self.working.width - sel.w).max(0));
                    sel.y = (cy - offset_y).clamp(0, (self.working.height - sel.h).max(0));
                    self.selection = Some(sel);
                    self.rebuild_toolbar();
                    self.redraw();
                }
            }
            DragMode::ResizingSel { handle } => {
                if let Some(sel) = self.selection {
                    let mut x0 = sel.x;
                    let mut y0 = sel.y;
                    let mut x1 = sel.right();
                    let mut y1 = sel.bottom();
                    match handle {
                        ResizeHandle::NW => { x0 = cx; y0 = cy; }
                        ResizeHandle::N => { y0 = cy; }
                        ResizeHandle::NE => { x1 = cx; y0 = cy; }
                        ResizeHandle::E => { x1 = cx; }
                        ResizeHandle::SE => { x1 = cx; y1 = cy; }
                        ResizeHandle::S => { y1 = cy; }
                        ResizeHandle::SW => { x0 = cx; y1 = cy; }
                        ResizeHandle::W => { x0 = cx; }
                    }
                    let next = RectI::from_points(x0, y0, x1, y1);
                    if next.w >= 8 && next.h >= 8 {
                        self.selection = Some(next);
                        self.rebuild_toolbar();
                        self.redraw();
                    }
                }
            }
            DragMode::BlurRectDrag { .. }
            | DragMode::ArrowDrag { .. }
            | DragMode::RectDrag { .. }
            | DragMode::OcrRectDrag { .. } => {
                self.redraw();
            }
            DragMode::BlurBrushDrag => {
                if let Some(&(lx, ly)) = self.stroke_points.last() {
                    if (cx - lx).abs() + (cy - ly).abs() >= 4 {
                        self.stroke_points.push((cx, cy));
                        self.apply_live_brush_preview();
                        self.redraw();
                    }
                }
            }
            DragMode::PenDrag => {
                if let (Some(&(lx, ly)), Some(sel)) = (self.stroke_points.last(), self.selection) {
                    if (cx - lx).abs() + (cy - ly).abs() >= 2 {
                        let w = self.working.width;
                        let h = self.working.height;
                        draw_thick_line(
                            &mut self.working.pixels,
                            w,
                            h,
                            lx,
                            ly,
                            cx,
                            cy,
                            3,
                            self.draw_color,
                            sel,
                        );
                        self.stroke_points.push((cx, cy));
                        self.redraw();
                    }
                }
            }
        }
    }

    fn on_lbutton_up(&mut self, x: i32, y: i32) {
        let cx = x.clamp(0, self.working.width - 1);
        let cy = y.clamp(0, self.working.height - 1);
        self.mouse_x = cx;
        self.mouse_y = cy;

        let mode = self.drag;
        self.drag = DragMode::None;
        unsafe {
            let _ = ReleaseCapture();
        }

        match mode {
            DragMode::Selecting { start_x, start_y } => {
                let r = RectI::from_points(start_x, start_y, cx, cy);
                if r.w < 8 || r.h < 8 {
                    self.selection = None;
                } else {
                    self.selection = Some(r);
                    if self.mode == OverlayMode::QuickTextCopy {
                        self.run_ocr_on_rect(r, true);
                        return;
                    }
                }
                self.rebuild_toolbar();
                self.redraw();
            }
            DragMode::OcrRectDrag { start_x, start_y } => {
                let r = RectI::from_points(start_x, start_y, cx, cy);
                self.run_ocr_on_rect(r, false);
                self.redraw();
            }
            DragMode::BlurRectDrag { start_x, start_y } => {
                if let Some(sel) = self.selection {
                    let raw = RectI::from_points(start_x, start_y, cx, cy);
                    let clipped = intersect_rects(raw, sel);
                    if clipped.w >= 4 && clipped.h >= 4 {
                        let snap = self.working.pixels.clone();
                        self.push_undo(snap);
                        apply_blur_rect(&mut self.working, clipped, self.blur_mode, self.intensity);
                    }
                }
                self.redraw();
            }
            DragMode::BlurBrushDrag => {
                if let Some(snap) = self.pre_stroke_snapshot.take() {
                    if !self.stroke_points.is_empty() {
                        self.push_undo(snap);
                    }
                }
                self.stroke_points.clear();
                self.redraw();
            }
            DragMode::ArrowDrag { start_x, start_y } => {
                if let Some(sel) = self.selection {
                    if (cx - start_x).abs() + (cy - start_y).abs() >= 6 {
                        let snap = self.working.pixels.clone();
                        self.push_undo(snap);
                        let w = self.working.width;
                        let h = self.working.height;
                        draw_arrow(
                            &mut self.working.pixels,
                            w,
                            h,
                            start_x,
                            start_y,
                            cx,
                            cy,
                            4,
                            self.draw_color,
                            sel,
                        );
                    }
                }
                self.redraw();
            }
            DragMode::RectDrag { start_x, start_y } => {
                if let Some(sel) = self.selection {
                    let raw = RectI::from_points(start_x, start_y, cx, cy);
                    let clipped = intersect_rects(raw, sel);
                    if clipped.w >= 4 && clipped.h >= 4 {
                        let snap = self.working.pixels.clone();
                        self.push_undo(snap);
                        let w = self.working.width;
                        let h = self.working.height;
                        draw_rect_outline(&mut self.working.pixels, w, h, clipped, 3, self.draw_color);
                    }
                }
                self.redraw();
            }
            DragMode::PenDrag => {
                if let Some(snap) = self.pre_stroke_snapshot.take() {
                    if self.stroke_points.len() > 1 {
                        self.push_undo(snap);
                    }
                }
                self.stroke_points.clear();
                self.redraw();
            }
            _ => {
                self.rebuild_toolbar();
                self.redraw();
            }
        }
    }

    fn on_rbutton_down(&mut self) {
        if self.selection.is_some() {
            // Reset selection to re-select a different area (keeping edits)
            self.selection = None;
            self.drag = DragMode::None;
            self.rebuild_toolbar();
            self.redraw();
        } else {
            self.close_with(OverlayOutcome::Cancelled);
        }
    }

    fn on_mouse_wheel(&mut self, delta: i16) {
        let step = if delta > 0 { 1 } else { -1 };
        if self.tool == Tool::BlurBrush {
            self.brush_radius = (self.brush_radius + step * 4).clamp(8, 72);
            self.show_toast(format!("Fırça boyutu: {}px", self.brush_radius * 2));
        } else {
            self.intensity = (self.intensity + step * 5).clamp(10, 100);
            self.rebuild_toolbar();
            self.show_toast(format!("Blur gücü: %{}", self.intensity));
        }
    }

    fn on_key_down(&mut self, vk: VIRTUAL_KEY) {
        let ctrl = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };

        if vk == VK_ESCAPE {
            // If user already captured/selected a region:
            // - If text was copied via OCR, copy Screenshot FIRST then Text SECOND (Win+V gets both, Ctrl+V pastes text!)
            // - Otherwise copy the selected screenshot directly and close.
            if self.mode == OverlayMode::Normal && self.selection.is_some() {
                self.finish_on_escape();
            } else {
                self.close_with(OverlayOutcome::Cancelled);
            }
            return;
        }
        if vk == VK_RETURN {
            self.copy_selection_and_finish();
            return;
        }
        if ctrl && vk == VK_C {
            self.copy_selection_and_finish();
            return;
        }
        if ctrl && vk == VK_S {
            self.save_selection_as_png();
            return;
        }
        if ctrl && vk == VK_Z {
            self.undo();
            return;
        }
        if ctrl && vk == VK_Y {
            self.redo();
            return;
        }

        // Single-key shortcuts (without Ctrl)
        if !ctrl {
            match vk.0 {
                x if x == VK_C.0 => self.copy_pixel_hex(),
                x if x == VK_O.0 || x == VK_T.0 => {
                    self.tool = Tool::OcrRect;
                    self.rebuild_toolbar();
                    self.show_toast("Yazı Kopyala aktif — kopyalanacak yazının üstünü sürükleyip seçin");
                }
                x if x == VK_L.0 => {
                    self.show_loupe = !self.show_loupe;
                    self.redraw();
                }
                x if x == VK_F.0 => {
                    // Full screen select
                    self.selection = Some(RectI {
                        x: 0,
                        y: 0,
                        w: self.working.width,
                        h: self.working.height,
                    });
                    self.rebuild_toolbar();
                    self.redraw();
                }
                0x31 => { self.blur_mode = BlurMode::Gaussian; self.rebuild_toolbar(); self.redraw(); }
                0x32 => { self.blur_mode = BlurMode::Mosaic; self.rebuild_toolbar(); self.redraw(); }
                0x33 => { self.blur_mode = BlurMode::FrostedGlass; self.rebuild_toolbar(); self.redraw(); }
                0x34 => { self.blur_mode = BlurMode::Motion; self.rebuild_toolbar(); self.redraw(); }
                0x35 => { self.blur_mode = BlurMode::SolidRedact; self.rebuild_toolbar(); self.redraw(); }
                x if x == VK_OEM_PLUS.0 || x == VK_ADD.0 => {
                    self.intensity = (self.intensity + 10).clamp(10, 100);
                    self.rebuild_toolbar();
                    self.redraw();
                }
                x if x == VK_OEM_MINUS.0 || x == VK_SUBTRACT.0 => {
                    self.intensity = (self.intensity - 10).clamp(10, 100);
                    self.rebuild_toolbar();
                    self.redraw();
                }
                _ => {}
            }
        }
    }

    fn render(&mut self, paint_hdc: HDC) {
        let w = self.working.width;
        let h = self.working.height;
        let pixel_count = (w as usize) * (h as usize);
        let buf = unsafe { std::slice::from_raw_parts_mut(self.dib_pixels, pixel_count) };

        // 1) Base image with dimmed outside area
        blit_with_dim(buf, &self.working, self.selection, 130);

        // 2) Active drag preview (BlurRect, Arrow, Rect)
        match self.drag {
            DragMode::BlurRectDrag { start_x, start_y } => {
                if let Some(sel) = self.selection {
                    let preview = intersect_rects(
                        RectI::from_points(start_x, start_y, self.mouse_x, self.mouse_y),
                        sel,
                    );
                    draw_dashed_rect(buf, w, h, preview, rgb_to_bgra(56, 189, 248));
                }
            }
            DragMode::ArrowDrag { start_x, start_y } => {
                if let Some(sel) = self.selection {
                    draw_arrow(
                        buf,
                        w,
                        h,
                        start_x,
                        start_y,
                        self.mouse_x,
                        self.mouse_y,
                        4,
                        self.draw_color,
                        sel,
                    );
                }
            }
            DragMode::RectDrag { start_x, start_y } => {
                if let Some(sel) = self.selection {
                    let preview = intersect_rects(
                        RectI::from_points(start_x, start_y, self.mouse_x, self.mouse_y),
                        sel,
                    );
                    draw_rect_outline(buf, w, h, preview, 3, self.draw_color);
                }
            }
            DragMode::OcrRectDrag { start_x, start_y } => {
                let preview = RectI::from_points(start_x, start_y, self.mouse_x, self.mouse_y);
                fill_rect_alpha(buf, w, h, preview, rgb_to_bgra(16, 185, 129), 42);
                draw_dashed_rect(buf, w, h, preview, rgb_to_bgra(52, 211, 153));
            }
            _ => {}
        }

        // 3) Selection border & handles
        if let Some(sel) = self.selection {
            let accent = if self.mode == OverlayMode::QuickTextCopy {
                rgb_to_bgra(16, 185, 129) // Emerald #10B981 for Quick Text Copy
            } else {
                rgb_to_bgra(56, 189, 248) // Sky blue #38BDF8
            };
            draw_rect_outline(buf, w, h, sel, 2, accent);

            if !matches!(self.drag, DragMode::Selecting { .. }) {
                let handle_pts = [
                    (sel.x, sel.y),
                    (sel.x + sel.w / 2, sel.y),
                    (sel.right(), sel.y),
                    (sel.right(), sel.y + sel.h / 2),
                    (sel.right(), sel.bottom()),
                    (sel.x + sel.w / 2, sel.bottom()),
                    (sel.x, sel.bottom()),
                    (sel.x, sel.y + sel.h / 2),
                ];
                for (hx, hy) in handle_pts {
                    let hr = RectI { x: hx - 4, y: hy - 4, w: 9, h: 9 };
                    fill_rect_alpha(buf, w, h, hr, 0xFFFFFFFF, 255);
                    draw_rect_outline(buf, w, h, hr, 1, accent);
                }

                // Brush cursor ring inside selection
                if self.tool == Tool::BlurBrush && sel.contains(self.mouse_x, self.mouse_y) {
                    draw_circle_outline(
                        buf,
                        w,
                        h,
                        self.mouse_x,
                        self.mouse_y,
                        self.brush_radius,
                        rgb_to_bgra(56, 189, 248),
                    );
                }
            }
        }

        // 4) Toolbar background + buttons (pixels)
        if !self.toolbar_bounds.is_empty() {
            fill_rounded_rect(
                buf,
                w,
                h,
                self.toolbar_bounds,
                9,
                rgb_to_bgra(20, 24, 34),
                242,
                Some(rgb_to_bgra(55, 65, 81)),
            );

            for (i, btn) in self.buttons.iter().enumerate() {
                let hovered = self.hover_button == Some(i);
                let fill = if btn.primary {
                    if hovered { rgb_to_bgra(37, 99, 235) } else { rgb_to_bgra(29, 78, 216) }
                } else if btn.accent {
                    if hovered { rgb_to_bgra(16, 185, 129) } else { rgb_to_bgra(5, 150, 105) }
                } else if btn.danger {
                    if hovered { rgb_to_bgra(220, 38, 38) } else { rgb_to_bgra(69, 26, 33) }
                } else if btn.active {
                    rgb_to_bgra(14, 165, 233)
                } else if hovered {
                    rgb_to_bgra(51, 65, 85)
                } else {
                    rgb_to_bgra(31, 41, 55)
                };
                fill_rounded_rect(buf, w, h, btn.rect, 6, fill, 255, None);
            }
        }

        // 5) Magnifier Loupe + Color Picker (shown before selection, while selecting, or in Eyedropper mode)
        let draw_loupe = self.show_loupe
            && (self.selection.is_none()
                || matches!(self.drag, DragMode::Selecting { .. })
                || self.tool == Tool::Eyedropper);
        let mut loupe_text_rect = None;
        let mut loupe_hex_info = None;
        if draw_loupe {
            let (tr, info) = self.draw_loupe_pixels(buf, w, h);
            loupe_text_rect = Some(tr);
            loupe_hex_info = Some(info);
        }

        // 6) Dimension pill above selection OR top hint banner before selection
        let dim_pill: Option<(RectI, String)> = if let Some(sel) = self.selection {
            let text = format!("{} × {} px  |  Mod: {}", sel.w, sel.h, self.blur_mode.label());
            let pill_w = 215;
            let pill_h = 26;
            let px = sel.x.clamp(8, (w - pill_w - 8).max(8));
            let py = if sel.y >= pill_h + 8 { sel.y - pill_h - 6 } else { sel.y + 8 };
            let r = RectI { x: px, y: py, w: pill_w, h: pill_h };
            fill_rounded_rect(
                buf,
                w,
                h,
                r,
                6,
                rgb_to_bgra(15, 23, 42),
                232,
                Some(rgb_to_bgra(56, 189, 248)),
            );
            Some((r, text))
        } else {
            let (banner_w, border_col, text) = if self.mode == OverlayMode::QuickTextCopy {
                (
                    500,
                    rgb_to_bgra(16, 185, 129),
                    "Yazı Kopyala Modu  •  Metin alanını sürükleyip bırakın  •  [Esc] İptal",
                )
            } else {
                (
                    560,
                    rgb_to_bgra(56, 189, 248),
                    "Alan seçmek için sürükleyin  •  [F] Tam Ekran  •  [O] Yazı Kopyala  •  [C] Renk  •  [Esc] İptal",
                )
            };
            let banner_h = 34;
            let r = RectI {
                x: ((w - banner_w) / 2).max(8),
                y: 22,
                w: banner_w,
                h: banner_h,
            };
            fill_rounded_rect(
                buf,
                w,
                h,
                r,
                10,
                rgb_to_bgra(15, 23, 42),
                235,
                Some(border_col),
            );
            Some((r, text.to_string()))
        };

        // 7) Toast pill at top-center
        let mut toast_pill: Option<(RectI, String)> = None;
        if let Some(ref msg) = self.toast {
            let tw = ((msg.chars().count() as i32) * 8 + 36).clamp(160, 520);
            let th = 32;
            let r = RectI {
                x: ((w - tw) / 2).max(8),
                y: 66,
                w: tw,
                h: th,
            };
            fill_rounded_rect(
                buf,
                w,
                h,
                r,
                8,
                rgb_to_bgra(16, 185, 129),
                245,
                Some(rgb_to_bgra(209, 250, 229)),
            );
            toast_pill = Some((r, msg.clone()));
        }

        // 8) Render crisp GDI text directly onto mem_dc, then BitBlt once!
        unsafe {
            let old_font = SelectObject(self.mem_dc, self.font_ui);

            // Toolbar labels
            for btn in &self.buttons {
                if btn.primary || btn.active || btn.accent {
                    SelectObject(self.mem_dc, self.font_bold);
                } else {
                    SelectObject(self.mem_dc, self.font_ui);
                }
                let text_col = if btn.active || btn.primary || btn.accent {
                    0x00FFFFFF
                } else if btn.danger {
                    0x00FCA5A5
                } else {
                    0x00E2E8F0
                };
                draw_text_gdi(self.mem_dc, &btn.label, btn.rect, text_col, true);
            }

            // Dimension pill or top hint
            SelectObject(self.mem_dc, self.font_bold);
            if let Some((r, text)) = dim_pill {
                draw_text_gdi(self.mem_dc, &text, r, 0x00F8FAFC, true);
            }

            // Loupe HEX/RGB text
            if let (Some(tr), Some((line1, line2))) = (loupe_text_rect, loupe_hex_info) {
                SelectObject(self.mem_dc, self.font_bold);
                draw_text_gdi(
                    self.mem_dc,
                    &line1,
                    RectI { x: tr.x + 26, y: tr.y + 4, w: tr.w - 30, h: 18 },
                    0x00F8FAFC,
                    false,
                );
                SelectObject(self.mem_dc, self.font_ui);
                draw_text_gdi(
                    self.mem_dc,
                    &line2,
                    RectI { x: tr.x + 6, y: tr.y + 22, w: tr.w - 12, h: 18 },
                    0x0094A3B8,
                    false,
                );
            }

            // Toast text
            if let Some((r, msg)) = toast_pill {
                SelectObject(self.mem_dc, self.font_bold);
                draw_text_gdi(self.mem_dc, &msg, r, 0x00062B22, true);
            }

            SelectObject(self.mem_dc, old_font);

            let _ = BitBlt(paint_hdc, 0, 0, w, h, self.mem_dc, 0, 0, SRCCOPY);
        }
    }

    /// Draws a 15x15 zoomed pixel magnifier (9x zoom = 135x135) + color swatch footer near cursor.
    fn draw_loupe_pixels(&self, buf: &mut [u32], bw: i32, bh: i32) -> (RectI, (String, String)) {
        const GRID: i32 = 15; // odd so center pixel is exact
        const ZOOM: i32 = 9;
        const VIEW_SZ: i32 = GRID * ZOOM; // 135
        const FOOTER_H: i32 = 44;
        const PAD: i32 = 6;
        let box_w = VIEW_SZ + PAD * 2;
        let box_h = VIEW_SZ + FOOTER_H + PAD * 2;

        let mut lx = self.mouse_x + 24;
        let mut ly = self.mouse_y + 24;
        if lx + box_w + 8 > bw {
            lx = self.mouse_x - box_w - 24;
        }
        if ly + box_h + 8 > bh {
            ly = self.mouse_y - box_h - 24;
        }
        lx = lx.clamp(8, (bw - box_w - 8).max(8));
        ly = ly.clamp(8, (bh - box_h - 8).max(8));

        let outer = RectI { x: lx, y: ly, w: box_w, h: box_h };
        fill_rounded_rect(
            buf,
            bw,
            bh,
            outer,
            9,
            rgb_to_bgra(15, 23, 42),
            245,
            Some(rgb_to_bgra(56, 189, 248)),
        );

        let vx0 = lx + PAD;
        let vy0 = ly + PAD;
        let half = GRID / 2;

        for gy in 0..GRID {
            for gx in 0..GRID {
                let sx = self.mouse_x + (gx - half);
                let sy = self.mouse_y + (gy - half);
                let px = self.working.pixel_at(sx, sy);
                let cell = RectI {
                    x: vx0 + gx * ZOOM,
                    y: vy0 + gy * ZOOM,
                    w: ZOOM,
                    h: ZOOM,
                };
                fill_rect_alpha(buf, bw, bh, cell, px, 255);
            }
        }

        // Crosshair box around exact center pixel
        let center_cell = RectI {
            x: vx0 + half * ZOOM - 1,
            y: vy0 + half * ZOOM - 1,
            w: ZOOM + 2,
            h: ZOOM + 2,
        };
        draw_rect_outline(buf, bw, bh, center_cell, 2, rgb_to_bgra(56, 189, 248));
        draw_rect_outline(
            buf,
            bw,
            bh,
            RectI { x: vx0, y: vy0, w: VIEW_SZ, h: VIEW_SZ },
            1,
            rgb_to_bgra(51, 65, 85),
        );

        let center_px = self.working.pixel_at(self.mouse_x, self.mouse_y);
        let r = (center_px >> 16) & 0xFF;
        let g = (center_px >> 8) & 0xFF;
        let b = center_px & 0xFF;

        let footer = RectI {
            x: lx + PAD,
            y: vy0 + VIEW_SZ + 2,
            w: VIEW_SZ,
            h: FOOTER_H,
        };

        // Swatch box
        let swatch = RectI {
            x: footer.x + 4,
            y: footer.y + 5,
            w: 16,
            h: 16,
        };
        fill_rect_alpha(buf, bw, bh, swatch, center_px, 255);
        draw_rect_outline(buf, bw, bh, swatch, 1, 0xFFFFFFFF);

        let hex = format!("#{:02X}{:02X}{:02X}  [C]", r, g, b);
        let rgb = format!("RGB({r}, {g}, {b})  {},{}", self.mouse_x, self.mouse_y);
        (footer, (hex, rgb))
    }
}

impl Drop for OverlayState {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.font_ui);
            let _ = DeleteObject(self.font_bold);
            let _ = DeleteObject(self.dib_bm);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

/// Launches the fullscreen capture/editing overlay and runs its modal message loop.
/// `initial_selection` can pre-select a region (e.g. when reopening a history item).
pub fn run_overlay(
    image: CapturedImage,
    initial_selection: Option<RectI>,
    mode: OverlayMode,
) -> Result<OverlayOutcome, String> {
    set_overlay_active(true);
    let result = run_overlay_inner(image, initial_selection, mode);
    set_overlay_active(false);
    result
}

fn run_overlay_inner(
    image: CapturedImage,
    initial_selection: Option<RectI>,
    mode: OverlayMode,
) -> Result<OverlayOutcome, String> {
    let origin_x = image.origin_x;
    let origin_y = image.origin_y;
    let width = image.width;
    let height = image.height;

    let mut state = OverlayState::new(image, initial_selection, mode)?;

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)
            .map_err(|e| format!("GetModuleHandleW hatası: {e}"))?
            .into();
        let class_name = to_wide(OVERLAY_CLASS);

        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinst,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let state_ptr = &mut *state as *mut OverlayState;
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            origin_x,
            origin_y,
            width,
            height,
            None,
            None,
            hinst,
            None,
        )
        .map_err(|e| format!("Overlay penceresi oluşturulamadı: {e}"))?;

        state.hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            origin_x,
            origin_y,
            width,
            height,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(hwnd, None, false);

        let mut msg = MSG::default();
        while !state.closed {
            let ret = GetMessageW(&mut msg, None, 0, 0).0;
            if ret <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Clear user data pointer before state drops
        if !hwnd.is_invalid() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
    }

    Ok(std::mem::replace(&mut state.outcome, OverlayOutcome::Cancelled))
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            state.render(hdc);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            state.on_lbutton_down(x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            state.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            state.on_lbutton_up(x, y);
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            state.on_rbutton_down();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            state.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            state.on_key_down(VIRTUAL_KEY(wparam.0 as u16));
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TOAST_TIMER_ID {
                state.toast = None;
                state.redraw();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            state.closed = true;
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn intersect_rects(a: RectI, b: RectI) -> RectI {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    RectI {
        x: x0,
        y: y0,
        w: (x1 - x0).max(0),
        h: (y1 - y0).max(0),
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn show_save_png_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    let mut file_buf = vec![0u16; 1024];
    for (i, ch) in default_name.encode_utf16().take(file_buf.len() - 1).enumerate() {
        file_buf[i] = ch;
    }

    let filter: Vec<u16> = "PNG Resmi (*.png)\0*.png\0Tüm Dosyalar (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let def_ext = to_wide("png");

    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = PCWSTR(filter.as_ptr());
    ofn.lpstrFile = windows::core::PWSTR(file_buf.as_mut_ptr());
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrDefExt = PCWSTR(def_ext.as_ptr());
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;

    unsafe {
        if GetSaveFileNameW(&mut ofn).as_bool() {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let os = std::ffi::OsString::from_wide(&file_buf[..end]);
            Some(PathBuf::from(os))
        } else {
            None
        }
    }
}

/// Helper for wrapping a smaller history image onto a centered virtual-screen canvas
/// so users can re-edit, blur, OCR, or re-crop past captures seamlessly.
pub fn wrap_image_on_screen_canvas(
    img: &CapturedImage,
    screen_origin_x: i32,
    screen_origin_y: i32,
    screen_w: i32,
    screen_h: i32,
) -> (CapturedImage, RectI) {
    let cw = screen_w.max(img.width);
    let ch = screen_h.max(img.height);
    let mut pixels = vec![rgb_to_bgra(15, 23, 42); (cw as usize) * (ch as usize)];

    let ox = ((cw - img.width) / 2).max(0);
    let oy = ((ch - img.height) / 2).max(0);

    let dst_w = cw as usize;
    let src_w = img.width as usize;
    for y in 0..(img.height as usize) {
        let dst_row = ((oy as usize) + y) * dst_w + (ox as usize);
        let src_row = y * src_w;
        pixels[dst_row..dst_row + src_w].copy_from_slice(&img.pixels[src_row..src_row + src_w]);
    }

    let canvas = CapturedImage {
        width: cw,
        height: ch,
        origin_x: screen_origin_x,
        origin_y: screen_origin_y,
        pixels,
    };
    let sel = RectI {
        x: ox,
        y: oy,
        w: img.width,
        h: img.height,
    };
    (canvas, sel)
}
