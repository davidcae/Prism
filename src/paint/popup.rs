// The window behind a Prism panel: it opens beside its button, takes the mouse
// and keyboard, and closes when something else is used.
use super::menu::{place, shaded};
use super::*;
use std::time::Duration;

const CLASS: &str = "PrismPanel";
const SHADE: f32 = 18.;

// What a panel shows and does. Points are relative to its top left corner.
pub(super) trait View {
    fn title(&self) -> &'static str;
    fn size(&self, k: f32) -> (i32, i32);
    fn draw(&self, s: &Settings, f: &Fonts, k: f32) -> Image;
    // The pointer is over a point. Returns whether the picture changed.
    fn point(&mut self, x: i32, y: i32, k: f32) -> bool;
    // These return false to close the panel.
    fn click(&mut self, x: i32, y: i32, k: f32) -> bool;
    fn key(&mut self, key: u16) -> bool;
    fn wheel(&mut self, up: bool);
    // Called often while open. Returns whether the picture changed.
    fn tick(&mut self) -> bool;
}

struct Open<'a> {
    hwnd: HWND,
    at: POINT,
    screen: RECT,
    frame: RECT,
    k: f32,
    s: &'a Settings,
    f: &'a Fonts,
    still: Option<std::rc::Rc<liquid::Still>>,
}

impl Open<'_> {
    // The size can change with the content, so the place is worked out afresh.
    unsafe fn show(&mut self, view: &dyn View, alpha: u8, shift: i32) {
        let (w, h) = view.size(self.k);
        let from = POINT {
            x: self.at.x - w / 2,
            y: self.at.y,
        };
        let (x, y) = place(from, w, h, self.screen, !self.s.top);
        self.frame = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        let m = (SHADE * self.k).round() as i32;
        if unsafe { IsWindowVisible(self.hwnd) } == 0 && self.still.is_none() {
            self.still = unsafe { liquid::Still::take(self.frame, self.k, self.s) };
        }
        let picture = liquid::behind(self.still.as_ref(), (x, y), || {
            view.draw(self.s, self.f, self.k)
        });
        let image = shaded(&picture, m, self.k);
        let layout = Layout {
            x: x - m,
            y: y - m + shift,
            w: image.w,
            h: image.h,
            buttons: vec![],
        };
        display_alpha(self.hwnd, &layout, &image, alpha);
    }

    fn inside(&self, p: POINT) -> Option<(i32, i32)> {
        let r = self.frame;
        (p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom)
            .then_some((p.x - r.left, p.y - r.top))
    }
}

// Runs the panel until it is dismissed. Like a menu, it has its own message
// loop and hands Prism's own messages back afterwards.
pub(super) unsafe fn run(owner: HWND, at: POINT, s: &Settings, f: &Fonts, view: &mut dyn View) {
    let class = wide(CLASS);
    let instance = GetModuleHandleW(null());
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    });
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class.as_ptr(),
        wide(view.title()).as_ptr(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
    let mut open = Open {
        hwnd,
        at,
        screen: info.rcMonitor,
        frame: RECT::default(),
        k: screens::dpi() as f32 / 96.,
        s,
        f,
        still: None,
    };
    let away = if s.top { -1. } else { 1. } * 9. * open.k;
    let frames: &[(u8, f32)] = if s.animate {
        &[(90, 1.), (170, 0.55), (225, 0.25), (250, 0.08), (255, 0.)]
    } else {
        &[(255, 0.)]
    };
    for (i, &(alpha, left)) in frames.iter().enumerate() {
        open.show(view, alpha, (away * left).round() as i32);
        if i == 0 {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            SetCapture(hwnd);
        } else {
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    SetTimer(hwnd, 1, 30, None);

    let mut held: Vec<MSG> = Vec::new();
    let mut focused = false;
    let mut pointer = POINT::default();
    GetCursorPos(&mut pointer);
    loop {
        let mut msg: MSG = zeroed();
        if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
            PostQuitMessage(msg.wParam as i32);
            break;
        }
        let ours = msg.hwnd == hwnd;
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        match msg.message {
            WM_TIMER if ours => {
                let front = GetForegroundWindow();
                if front == hwnd {
                    focused = true;
                    if GetCapture() != hwnd {
                        SetCapture(hwnd);
                    }
                } else if focused && !front.is_null() {
                    break;
                }
                if view.tick() {
                    open.show(view, 255, 0);
                }
            }
            WM_MOUSEMOVE => {
                SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                // A still pointer must not take the highlight from the keyboard.
                if (cursor.x, cursor.y) != (pointer.x, pointer.y) {
                    pointer = cursor;
                    let (x, y) = open.inside(cursor).unwrap_or((-1, -1));
                    if view.point(x, y, open.k) {
                        open.show(view, 255, 0);
                    }
                }
            }
            WM_MOUSEWHEEL => {
                view.wheel((msg.wParam >> 16) as i16 > 0);
                open.show(view, 255, 0);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                if open.inside(cursor).is_none() {
                    break;
                }
            }
            WM_LBUTTONUP => {
                if let Some((x, y)) = open.inside(cursor) {
                    if !view.click(x, y, open.k) {
                        break;
                    }
                    open.show(view, 255, 0);
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if msg.wParam as u16 == VK_ESCAPE || !view.key(msg.wParam as u16) {
                    break;
                }
                open.show(view, 255, 0);
            }
            WM_KEYUP | WM_SYSKEYUP => {}
            // Requests to open something else, or to quit, come first.
            WM_HOTKEY
            | WM_CLOSE
            | OPEN_SETTINGS
            | OPEN_CONTROLS
            | OPEN_HOME
            | OPEN_PLAYER
            | OPEN_START
            | keyboard::FOCUS => {
                held.push(msg);
                break;
            }
            n if n >= WM_APP && !ours => held.push(msg),
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    KillTimer(hwnd, 1);
    ReleaseCapture();
    if GetForegroundWindow() == hwnd {
        SetForegroundWindow(owner);
    }
    DestroyWindow(hwnd);
    for msg in held {
        if msg.hwnd.is_null() {
            PostThreadMessageW(GetCurrentThreadId(), msg.message, msg.wParam, msg.lParam);
        } else {
            PostMessageW(msg.hwnd, msg.message, msg.wParam, msg.lParam);
        }
    }
}
