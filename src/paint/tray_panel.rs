// Prism's own panel of notification area icons, in the style of its menus.
use super::menu::{fit, place, shaded};
use super::*;
use crate::tray::relay::{self, Icon, Press};
use std::time::{Duration, Instant};

const CLASS: &str = "PrismTrayPanel";
// Sizes before display scaling.
const COLUMNS: usize = 5;
const CELL: f32 = 44.;
const ICON: f32 = 22.;
const PAD: f32 = 8.;
const TIP: f32 = 40.;
const RULE: f32 = 11.;
const ROW: f32 = 30.;
const SHADE: f32 = 18.;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Icon(usize),
    // Windows' own panel, for anything this one has not heard of.
    Windows,
}

#[derive(PartialEq, Debug)]
pub enum Outcome {
    Closed,
    Windows,
}

// Icons their program has hidden, or gave no picture, have nothing to show.
fn shown() -> Vec<Icon> {
    relay::icons()
        .into_iter()
        .filter(|i| !i.hidden && i.image.is_some())
        .collect()
}

fn rows(count: usize) -> usize {
    count.div_ceil(COLUMNS).max(1)
}

fn size(count: usize, k: f32) -> (i32, i32) {
    let px = |n: f32| (n * k).round() as i32;
    (
        px(CELL) * COLUMNS as i32 + 2 * px(PAD),
        px(CELL) * rows(count) as i32 + px(TIP) + px(RULE) + px(ROW) + 2 * px(PAD),
    )
}

fn cell(i: usize, k: f32) -> [i32; 4] {
    let px = |n: f32| (n * k).round() as i32;
    [
        px(PAD) + (i % COLUMNS) as i32 * px(CELL),
        px(PAD) + (i / COLUMNS) as i32 * px(CELL),
        px(CELL),
        px(CELL),
    ]
}

fn footer(count: usize, k: f32) -> [i32; 4] {
    let px = |n: f32| (n * k).round() as i32;
    let (w, h) = size(count, k);
    [px(PAD), h - px(PAD) - px(ROW), w - 2 * px(PAD), px(ROW)]
}

fn spot(count: usize, x: i32, y: i32, k: f32) -> Option<Spot> {
    let inside = |r: [i32; 4]| (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y);
    if inside(footer(count, k)) {
        return Some(Spot::Windows);
    }
    (0..count).find(|&i| inside(cell(i, k))).map(Spot::Icon)
}

fn draw(icons: &[Icon], hover: Option<Spot>, s: &Settings, f: &Fonts, k: f32) -> Image {
    let px = |n: f32| (n * k).round() as i32;
    let (w, h) = size(icons.len(), k);
    let glass = s.glass_enabled();
    let ink = [255; 3];
    let muted = [160, 163, 176];
    let mut im = Image::blank(w, h);
    let alpha = if glass { 0.88 } else { 1. };
    im.panel(0, 0, w, h, 18. * k, s.surface(), alpha, glass);
    let light = |im: &mut Image, r: [i32; 4]| {
        im.panel(r[0], r[1], r[2], r[3], 12. * k, ink, 0.08, false);
        im.panel(r[0], r[1], r[2], r[3], 12. * k, s.style.accent, 0.2, false);
    };
    for (i, icon) in icons.iter().enumerate() {
        let r = cell(i, k);
        if hover == Some(Spot::Icon(i)) {
            light(&mut im, r);
        }
        if let Some(picture) = &icon.image {
            let n = px(ICON);
            im.blit(picture, r[0] + (r[2] - n) / 2, r[1] + (r[3] - n) / 2, n, n);
        }
    }
    // The name of what the pointer is over, as the program words it.
    let top = px(PAD) + px(CELL) * rows(icons.len()) as i32;
    let tip = match hover {
        Some(Spot::Icon(i)) => icons.get(i).map(|i| i.tip.as_str()),
        _ => None,
    };
    let lines: Vec<String> = match tip {
        Some(tip) => tip
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(2)
            .map(String::from)
            .collect(),
        None if icons.is_empty() => vec!["No icons yet".into()],
        None => vec![format!("{} in the background", icons.len())],
    };
    let step = px(TIP) / 2;
    let first = top + px(TIP) / 2 - step * (lines.len() as i32 - 1) / 2;
    for (i, line) in lines.iter().enumerate() {
        let size = 14. * k;
        let text = fit(&f.0, size, line, (w - 2 * px(PAD)) as f32);
        let colour = if tip.is_some() { ink } else { muted };
        im.ink(
            &f.0,
            &text,
            w / 2,
            first + step * i as i32,
            size,
            1.,
            colour,
        );
    }
    im.panel(
        px(16.),
        top + px(TIP) + px(RULE) / 2,
        w - px(32.),
        1,
        0.,
        ink,
        0.09,
        false,
    );
    let r = footer(icons.len(), k);
    if hover == Some(Spot::Windows) {
        light(&mut im, r);
    }
    let text = "Windows' hidden icons";
    im.ink(&f.0, text, w / 2, r[1] + r[3] / 2, 15. * k, 1., muted);
    im
}

// Where an icon is in a newer list.
fn same(icons: &[Icon], old: &Icon) -> Option<usize> {
    icons
        .iter()
        .position(|i| (i.window, i.id, i.guid) == (old.window, old.id, old.guid))
}

struct Panel<'a> {
    hwnd: HWND,
    icons: Vec<Icon>,
    hover: Option<Spot>,
    // Where the panel opened, and whether it opens upward from there.
    at: POINT,
    above: bool,
    screen: RECT,
    frame: RECT,
    still: std::cell::OnceCell<Option<std::rc::Rc<liquid::Still>>>,
    k: f32,
    // A first click, waiting to see whether a second makes it a double one.
    clicked: Option<(usize, Instant)>,
    s: &'a Settings,
    f: &'a Fonts,
}

impl Panel<'_> {
    fn arrange(&mut self) {
        let (w, h) = size(self.icons.len(), self.k);
        let from = POINT {
            x: self.at.x - w / 2,
            y: self.at.y,
        };
        let (x, y) = place(from, w, h, self.screen, self.above);
        self.frame = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
    }

    // Programs update their icons all the time. What is pointed at, and a first
    // click, stay with their icon.
    fn refresh(&mut self, icons: Vec<Icon>) {
        let hover = match self.hover {
            Some(Spot::Icon(i)) => self
                .icons
                .get(i)
                .and_then(|old| same(&icons, old))
                .map(Spot::Icon),
            other => other,
        };
        self.clicked = self.clicked.and_then(|(i, when)| {
            let old = self.icons.get(i)?;
            Some((same(&icons, old)?, when))
        });
        self.hover = hover;
        self.icons = icons;
        self.arrange();
    }

    unsafe fn show(&self, alpha: u8, shift: i32) {
        let m = (SHADE * self.k).round() as i32;
        let still = self
            .still
            .get_or_init(|| liquid::Still::take(self.frame, self.k, self.s));
        let picture = liquid::behind(still.as_ref(), (self.frame.left, self.frame.top), || {
            draw(&self.icons, self.hover, self.s, self.f, self.k)
        });
        let image = shaded(&picture, m, self.k);
        let at = Layout {
            x: self.frame.left - m,
            y: self.frame.top - m + shift,
            w: image.w,
            h: image.h,
            buttons: vec![],
        };
        display_alpha(self.hwnd, &at, &image, alpha);
    }

    fn under(&self, p: POINT) -> Option<Spot> {
        spot(
            self.icons.len(),
            p.x - self.frame.left,
            p.y - self.frame.top,
            self.k,
        )
    }

    fn outside(&self, p: POINT) -> bool {
        let r = self.frame;
        p.x < r.left || p.x >= r.right || p.y < r.top || p.y >= r.bottom
    }

    // Programs open their own things beside the icon that was used.
    fn point_at(&self, i: usize) -> POINT {
        let r = cell(i, self.k);
        let (x, y) = (self.frame.left + r[0], self.frame.top + r[1]);
        relay::anchor([x, y, r[2], r[3]]);
        POINT {
            x: x + r[2] / 2,
            y: y + r[3] / 2,
        }
    }

    unsafe fn hover_on(&mut self, spot: Option<Spot>) {
        if self.hover == spot {
            return;
        }
        self.hover = spot;
        // Some programs only bring their text up to date when pointed at.
        if let Some(Spot::Icon(i)) = spot
            && let Some(icon) = self.icons.get(i)
        {
            relay::press(icon, Press::Hover, self.point_at(i));
        }
        self.show(255, 0);
    }

    // A button came up over something. Returns how the panel ends, if it does.
    unsafe fn choose(&mut self, spot: Spot, press: Press) -> Option<Outcome> {
        let Spot::Icon(i) = spot else {
            return (press == Press::Left).then_some(Outcome::Windows);
        };
        let icon = self.icons.get(i)?.clone();
        let at = self.point_at(i);
        if press == Press::Left {
            let double = Duration::from_millis(u64::from(GetDoubleClickTime()));
            if self
                .clicked
                .is_some_and(|(was, when)| was == i && when.elapsed() < double)
            {
                relay::press(&icon, Press::Double, at);
                return Some(Outcome::Closed);
            }
            self.clicked = Some((i, Instant::now()));
            relay::press(&icon, Press::Left, at);
            return None;
        }
        // Its menu needs the mouse, which the panel is holding.
        ReleaseCapture();
        ShowWindow(self.hwnd, SW_HIDE);
        relay::press(&icon, press, at);
        Some(Outcome::Closed)
    }

    unsafe fn key(&mut self, key: u16) -> Option<Outcome> {
        let count = self.icons.len();
        // The row after the icons is Windows' panel.
        let at = match self.hover {
            Some(Spot::Icon(i)) => Some(i),
            Some(Spot::Windows) => Some(count),
            None => None,
        };
        let spot = |i: usize| {
            if i >= count {
                Spot::Windows
            } else {
                Spot::Icon(i)
            }
        };
        let next = match key {
            VK_ESCAPE => return Some(Outcome::Closed),
            VK_RIGHT | VK_TAB => at.map_or(0, |i| (i + 1) % (count + 1)),
            VK_LEFT => at.map_or(count, |i| (i + count) % (count + 1)),
            VK_DOWN => at.map_or(0, |i| (i + COLUMNS).min(count)),
            VK_UP => at.map_or(count, |i| i.saturating_sub(COLUMNS)),
            VK_RETURN | VK_SPACE => return self.choose(self.hover?, Press::Left),
            VK_APPS => return self.choose(self.hover?, Press::Right),
            VK_F10 if GetKeyState(VK_SHIFT as i32) < 0 => {
                return self.choose(self.hover?, Press::Right);
            }
            _ => return None,
        };
        self.hover_on(Some(spot(next)));
        None
    }
}

// Shows the panel until it is dismissed. Like a menu, it runs its own message
// loop and hands Prism's own messages back afterwards.
pub unsafe fn track(owner: HWND, at: POINT, s: &Settings, f: &Fonts) -> Outcome {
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
        wide("Prism hidden icons").as_ptr(),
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
        return Outcome::Closed;
    }
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
    let mut panel = Panel {
        hwnd,
        icons: shown(),
        hover: None,
        still: Default::default(),
        at,
        above: !s.top,
        screen: info.rcMonitor,
        frame: RECT::default(),
        k: screens::dpi() as f32 / 96.,
        clicked: None,
        s,
        f,
    };
    panel.arrange();
    let away = if s.top { -1. } else { 1. } * 9. * panel.k;
    let frames: &[(u8, f32)] = if s.animate {
        &[(90, 1.), (170, 0.55), (225, 0.25), (250, 0.08), (255, 0.)]
    } else {
        &[(255, 0.)]
    };
    for (i, &(alpha, left)) in frames.iter().enumerate() {
        panel.show(alpha, (away * left).round() as i32);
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
    let outcome = loop {
        let mut msg: MSG = zeroed();
        if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
            PostQuitMessage(msg.wParam as i32);
            break Outcome::Closed;
        }
        let ours = msg.hwnd == hwnd;
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        let ended = match msg.message {
            WM_TIMER if ours => {
                let front = GetForegroundWindow();
                let double = Duration::from_millis(u64::from(GetDoubleClickTime()));
                if front == hwnd {
                    focused = true;
                    if GetCapture() != hwnd {
                        SetCapture(hwnd);
                    }
                }
                let taken = focused && front != hwnd && !front.is_null();
                let waited = panel.clicked.is_some_and(|c| c.1.elapsed() >= double);
                (taken || waited).then_some(Outcome::Closed)
            }
            relay::CHANGED => {
                panel.refresh(shown());
                panel.show(255, 0);
                None
            }
            WM_MOUSEMOVE => {
                SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                // A still pointer must not take the highlight from the keyboard.
                if (cursor.x, cursor.y) != (pointer.x, pointer.y) {
                    pointer = cursor;
                    panel.hover_on(panel.under(cursor));
                }
                None
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                panel.outside(cursor).then_some(Outcome::Closed)
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let press = match msg.message {
                    WM_LBUTTONUP => Press::Left,
                    WM_RBUTTONUP => Press::Right,
                    _ => Press::Middle,
                };
                panel
                    .under(cursor)
                    .and_then(|spot| panel.choose(spot, press))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => panel.key(msg.wParam as u16),
            WM_KEYUP | WM_SYSKEYUP => None,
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
                Some(Outcome::Closed)
            }
            n if n >= WM_APP && !ours => {
                held.push(msg);
                None
            }
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                None
            }
        };
        if let Some(outcome) = ended {
            break outcome;
        }
    };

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
    outcome
}

// Offscreen check with made-up icons.
pub unsafe fn preview(s: &Settings, f: &Fonts, path: &str) {
    let icons: Vec<Icon> = [IDI_APPLICATION, IDI_SHIELD, IDI_INFORMATION, IDI_WARNING]
        .into_iter()
        .cycle()
        .take(12)
        .enumerate()
        .map(|(i, name)| Icon {
            tip: format!("Sample program {}\nRunning quietly", i + 1),
            image: icon_image(LoadIconW(null_mut(), name), 32),
            ..Default::default()
        })
        .collect();
    draw(&icons, Some(Spot::Icon(6)), s, f, 1.).save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_found_again_after_others_change() {
        let icon = |id| Icon {
            id,
            window: 5,
            ..Default::default()
        };
        let newer = [icon(2), icon(3)];
        assert_eq!(same(&newer, &icon(3)), Some(1));
        assert_eq!(same(&newer, &icon(1)), None);
    }

    #[test]
    fn every_icon_and_the_footer_can_be_reached() {
        for count in [0, 1, 5, 6, 23] {
            let (w, h) = size(count, 1.5);
            for i in 0..count {
                let r = cell(i, 1.5);
                assert!(r[0] >= 0 && r[0] + r[2] <= w && r[1] + r[3] <= footer(count, 1.5)[1]);
                assert_eq!(spot(count, r[0] + 1, r[1] + 1, 1.5), Some(Spot::Icon(i)));
            }
            let f = footer(count, 1.5);
            assert!(f[1] + f[3] <= h);
            assert_eq!(spot(count, f[0] + 1, f[1] + 1, 1.5), Some(Spot::Windows));
            assert_eq!(spot(count, -1, 1, 1.5), None);
        }
    }
}
