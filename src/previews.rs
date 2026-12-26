use super::*;
use std::time::{Duration, Instant};
thread_local! {static TITLES:std::cell::RefCell<Vec<String>>=const{std::cell::RefCell::new(Vec::new())};}
unsafe extern "system" fn popup(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_PAINT => {
            let mut ps = zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let brush = CreateSolidBrush(0x302318);
            FillRect(dc, &r, brush);
            DeleteObject(brush);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0xffffff);
            let font = CreateFontW(
                -((GetDpiForWindow(h) * 14 / 96) as i32),
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Segoe UI").as_ptr(),
            );
            let old = SelectObject(dc, font);
            TITLES.with_borrow(|titles| {
                let cell = r.right / titles.len().max(1) as i32;
                for (i, t) in titles.iter().enumerate() {
                    let mut line = RECT {
                        left: i as i32 * cell + 9,
                        top: 2,
                        right: (i as i32 + 1) * cell - cell / 7,
                        bottom: cell / 7,
                    };
                    let mut close = RECT {
                        left: line.right,
                        top: 0,
                        right: (i as i32 + 1) * cell,
                        bottom: cell / 7,
                    };
                    let mut cursor = POINT::default();
                    GetCursorPos(&mut cursor);
                    ScreenToClient(h, &mut cursor);
                    if PtInRect(&close, cursor) != 0 {
                        let brush = CreateSolidBrush(0x4432c6);
                        FillRect(dc, &close, brush);
                        DeleteObject(brush);
                    }
                    DrawTextW(
                        dc,
                        wide("×").as_ptr(),
                        -1,
                        &mut close,
                        DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                    );
                    DrawTextW(
                        dc,
                        wide(t).as_ptr(),
                        -1,
                        &mut line,
                        DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | DT_VCENTER | DT_CENTER,
                    );
                }
            });
            SelectObject(dc, old);
            DeleteObject(font);
            EndPaint(h, &ps);
            0
        }
        WM_CLOSE => {
            ShowWindow(h, SW_HIDE);
            0
        }
        _ => DefWindowProcW(h, msg, w, l),
    }
}
#[derive(Default)]
pub struct Previews {
    pub hwnd: HWND,
    thumbnails: Vec<isize>,
    sources: Vec<HWND>,
    pending: Option<(HWND, Instant)>,
    bounds: RECT,
    left: Option<Instant>,
    hot: Option<usize>,
    pressed: Option<(usize, bool)>,
    manual: bool,
}
impl Previews {
    pub fn visible(&self) -> bool {
        !self.sources.is_empty()
    }
    fn target(&self, p: POINT) -> Option<(usize, bool)> {
        let r = self.bounds;
        if !self.visible() || !(r.left..r.right).contains(&p.x) || !(r.top..r.bottom).contains(&p.y)
        {
            return None;
        }
        let cell = (r.right - r.left) / self.sources.len() as i32;
        let x = p.x - r.left;
        Some((
            (x / cell) as usize,
            x % cell >= cell - cell / 7 && p.y - r.top < cell / 7,
        ))
    }
    pub fn down(&mut self, p: POINT) {
        self.pressed = self.target(p);
    }
    pub unsafe fn hide(&mut self) {
        if !self.sources.is_empty() {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        for t in self.thumbnails.drain(..) {
            DwmUnregisterThumbnail(t);
        }
        self.sources.clear();
        self.pressed = None;
        self.hot = None;
        self.manual = false;
        self.pending = None;
        self.left = None;
    }
    pub unsafe fn show(&mut self, l: &Layout, s: &Settings, group: &App, anchor: i32) -> bool {
        self.hide();
        let r = screens::bounds();
        let screen = r.right - r.left;
        let count = group.others.len() as i32 + 1;
        let width = (screens::dpi() as i32 * 226 / 96).min((screen - 24) / count);
        if width < 128 || group.hwnd.is_null() {
            return false;
        }
        let height = width * 3 / 4;
        let x = (anchor - width * count / 2).clamp(r.left + 8, r.right - width * count - 8);
        let y = if s.top {
            l.y + l.h + 9
        } else {
            l.y - height - 9
        };
        if self.hwnd.is_null() {
            let name = wide("PrismWindowPreview");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(popup),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_HAND),
                lpszClassName: name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            self.hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                name.as_ptr(),
                null(),
                WS_POPUP,
                x,
                y,
                width * count,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
        }
        if self.hwnd.is_null() {
            return false;
        }
        self.bounds = RECT {
            left: x,
            top: y,
            right: x + width * count,
            bottom: y + height,
        };
        TITLES.with_borrow_mut(|ts| *ts = group.members().map(|a| a.title.clone()).collect());
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            x,
            y,
            width * count,
            height,
            SWP_NOACTIVATE,
        );
        let mask = CreateRoundRectRgn(0, 0, width * count + 1, height + 1, 24, 24);
        if SetWindowRgn(self.hwnd, mask, 0) == 0 {
            DeleteObject(mask);
        }
        for (i, a) in group.members().enumerate() {
            let mut t = 0;
            if DwmRegisterThumbnail(self.hwnd, a.hwnd, &mut t) != 0 {
                self.hide();
                return false;
            }
            self.thumbnails.push(t);
            self.sources.push(a.hwnd);
            let mut size = SIZE::default();
            DwmQueryThumbnailSourceSize(t, &mut size);
            let max_h = height - width / 7 - 10;
            let fit = ((width - 18) as f32 / size.cx.max(1) as f32)
                .min(max_h as f32 / size.cy.max(1) as f32);
            let w = (fit * size.cx as f32) as i32;
            let h = (fit * size.cy as f32) as i32;
            let left = width * i as i32 + (width - w) / 2;
            let top = width / 7 + (max_h - h) / 2;
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
                rcDestination: RECT {
                    left,
                    top,
                    right: left + w,
                    bottom: top + h,
                },
                fVisible: 1,
                ..zeroed()
            };
            DwmUpdateThumbnailProperties(t, &props);
        }
        InvalidateRect(self.hwnd, null(), 1);
        self.manual = true;
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        true
    }
    pub unsafe fn update(
        &mut self,
        l: &Layout,
        s: &Settings,
        hover: Option<Item>,
        apps: &[App],
        p: POINT,
    ) {
        let now = Instant::now();
        if !s.thumbnails && !self.manual {
            self.hide();
            return;
        }
        let hot = self.target(p).filter(|t| t.1).map(|t| t.0);
        if self.hot != hot {
            self.hot = hot;
            InvalidateRect(self.hwnd, null(), 0);
        }
        if !self.sources.is_empty() && PtInRect(&self.bounds, p) != 0 {
            self.left = None;
            return;
        }
        if let Some(Window(i)) = hover
            && !apps[i].hwnd.is_null()
        {
            let a = &apps[i];
            self.left = None;
            if self.sources.first() == Some(&a.hwnd) && self.sources.len() == a.others.len() + 1 {
                return;
            }
            if !s.thumbnails {
                self.hide();
                return;
            }
            if let Some((id, since)) = self.pending
                && id == a.hwnd
            {
                if since.elapsed() > Duration::from_millis(380) {
                    self.show(l, s, a, p.x);
                    self.manual = false;
                    self.pending = Some((id, now));
                }
            } else {
                self.hide();
                self.pending = Some((a.hwnd, now));
            }
        } else {
            self.pending = None;
            if !self.sources.is_empty()
                && self.left.get_or_insert(now).elapsed() > Duration::from_millis(260)
            {
                self.hide();
            }
        }
    }
    pub unsafe fn click(&mut self, p: POINT, close: bool) {
        let Some((idx, cross)) = self.target(p) else {
            return;
        };
        if !close && self.pressed.take() != Some((idx, cross)) {
            return;
        }
        let close = close || cross;
        let target = self.sources.get(idx).copied();
        self.hide();
        if let Some(h) = target
            && IsWindow(h) != 0
        {
            if close {
                PostMessageW(h, WM_CLOSE, 0, 0);
            } else {
                if IsIconic(h) != 0 {
                    ShowWindowAsync(h, SW_RESTORE);
                }
                SetForegroundWindow(h);
            }
        }
    }
}

#[test]
fn close_hit_only_in_the_correct_thumbnail_corner() {
    let previews = Previews {
        bounds: RECT {
            left: 100,
            right: 500,
            top: 50,
            bottom: 200,
        },
        sources: vec![null_mut(); 2],
        ..Default::default()
    };
    assert_eq!(previews.target(POINT { x: 290, y: 55 }), Some((0, true)));
    assert_eq!(previews.target(POINT { x: 305, y: 55 }), Some((1, false)));
    assert_eq!(previews.target(POINT { x: 490, y: 55 }), Some((1, true)));
    assert_eq!(previews.target(POINT { x: 490, y: 110 }), Some((1, false)));
    assert_eq!(previews.target(POINT { x: 500, y: 55 }), None);
}
