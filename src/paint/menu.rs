// Prism's right-click menus. A Windows menu still describes the items and their
// ids; it is drawn here as a Prism panel and takes the place of TrackPopupMenu.
use super::*;
use std::time::{Duration, Instant};

const WHITE: [u8; 3] = [255; 3];
const MUTED: [u8; 3] = [160, 163, 176];
const CLASS: &str = "PrismMenu";
// Sizes before display scaling.
const ROW: f32 = 30.;
const RULE: f32 = 11.;
const PAD: f32 = 6.;
const GUTTER: f32 = 36.;
// Corners nest: a row's radius is the panel's less the gap between them.
const CORNER: f32 = 18.;
const SHADE: f32 = 18.;
const TAIL: f32 = 32.;
const WIDTH: (f32, f32) = (210., 380.);
const TEXT: f32 = 17.;

#[derive(Debug, Clone, Default, PartialEq)]
struct Entry {
    id: usize,
    label: String,
    // A symbol from the icon font, kept in the Windows item's data.
    symbol: Option<char>,
    checked: bool,
    disabled: bool,
    separator: bool,
    children: Vec<Entry>,
}
impl Entry {
    fn selectable(&self) -> bool {
        !self.separator && !self.disabled
    }
}

// Menu captions escape a literal ampersand and mark a shortcut letter with one.
fn plain(label: &str) -> String {
    let mut out = String::new();
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
        } else if let Some(next) = chars.next() {
            out.push(next);
        }
    }
    out
}

unsafe fn read(m: HMENU) -> Vec<Entry> {
    (0..GetMenuItemCount(m).max(0) as u32)
        .filter_map(|i| {
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_DATA,
                ..zeroed()
            };
            if GetMenuItemInfoW(m, i, 1, &mut info) == 0 {
                return None;
            }
            let mut text = vec![0u16; info.cch as usize + 1];
            info.fMask = MIIM_STRING;
            info.dwTypeData = text.as_mut_ptr();
            info.cch = text.len() as u32;
            let state = info.fState;
            let (kind, id, sub) = (info.fType, info.wID, info.hSubMenu);
            let data = info.dwItemData as u32;
            let read_text = GetMenuItemInfoW(m, i, 1, &mut info) != 0;
            let length = if read_text { info.cch as usize } else { 0 };
            Some(Entry {
                id: id as usize,
                label: plain(&String::from_utf16_lossy(&text[..length.min(text.len())])),
                symbol: char::from_u32(data).filter(|&c| c != '\0'),
                checked: state & MFS_CHECKED != 0,
                disabled: state & MFS_DISABLED != 0,
                separator: kind & MFT_SEPARATOR != 0,
                children: if sub.is_null() { Vec::new() } else { read(sub) },
            })
        })
        .collect()
}

// The next row up or down that can be chosen, wrapping at either end.
fn step(items: &[Entry], from: Option<usize>, down: bool) -> Option<usize> {
    let n = items.len();
    let start = from.unwrap_or(if down { n.wrapping_sub(1) } else { 0 });
    (1..=n)
        .map(|i| {
            if down {
                (start + i) % n
            } else {
                (start + n - i % n) % n
            }
        })
        .find(|&i| items[i].selectable())
}

// Where a menu opened at `p` goes: below a top bar, above a bottom one, and
// always inside the screen.
pub(super) fn place(p: POINT, w: i32, h: i32, screen: RECT, above: bool) -> (i32, i32) {
    // Near an edge it slides along, so it stays under what opened it.
    const EDGE: i32 = 8;
    let x = p.x.min(screen.right - w - EDGE);
    let y = if above || p.y + h > screen.bottom {
        p.y - h
    } else {
        p.y
    };
    (x.max(screen.left), y.min(screen.bottom - h).max(screen.top))
}

// A submenu opens beside its row, on the left when the right has no room.
fn beside(parent: RECT, row: i32, w: i32, h: i32, screen: RECT) -> (i32, i32) {
    let x = if parent.right + w - 4 <= screen.right {
        parent.right - 4
    } else {
        parent.left - w + 4
    };
    (
        x.min(screen.right - w).max(screen.left),
        row.min(screen.bottom - h).max(screen.top),
    )
}

// Where labels start, given the tick and symbol columns a list needs.
fn gutter(items: &[Entry]) -> f32 {
    let ticks = items.iter().any(|e| e.checked);
    match (ticks, items.iter().any(|e| e.symbol.is_some())) {
        (true, true) => 60.,
        (false, true) => 44.,
        _ => GUTTER,
    }
}

// A soft shadow under the panel, in the clear margin around it.
pub(super) fn shaded(panel: &Image, m: i32, k: f32) -> Image {
    let mut out = Image::blank(panel.w + 2 * m, panel.h + 2 * m);
    let (hw, hh) = (panel.w as f32 / 2., panel.h as f32 / 2.);
    let drop = 5. * k;
    for j in 0..out.h {
        for i in 0..out.w {
            let x = (i - m) as f32 + 0.5 - hw;
            let y = (j - m) as f32 + 0.5 - hh - drop;
            let outside = -liquid::edge(x, y, hw, hh, CORNER * k).0;
            let fade = (1. - outside.max(0.) / (m as f32 - drop)).max(0.);
            out.pixel(i, j, [0; 3], 0.42 * fade * fade);
        }
    }
    for j in 0..panel.h {
        for i in 0..panel.w {
            let from = &panel.data[((j * panel.w + i) * 4) as usize..][..4];
            let to = (((j + m) * out.w + i + m) * 4) as usize;
            let under = 255 - from[3] as u32;
            for c in 0..4 {
                out.data[to + c] =
                    (from[c] as u32 + out.data[to + c] as u32 * under / 255).min(255) as u8;
            }
        }
    }
    out
}

fn advance(font: &FontArc, size: f32, c: char) -> f32 {
    let f = font.as_scaled(size);
    f.h_advance(f.glyph_id(c))
}
fn width(font: &FontArc, size: f32, text: &str) -> f32 {
    text.chars().map(|c| advance(font, size, c)).sum()
}
pub(super) fn fit(font: &FontArc, size: f32, text: &str, room: f32) -> String {
    if width(font, size, text) <= room {
        return text.into();
    }
    let mut used = advance(font, size, '…');
    let mut out: String = text
        .chars()
        .take_while(|&c| {
            used += advance(font, size, c);
            used <= room
        })
        .collect();
    out.push('…');
    out
}

struct Level {
    hwnd: HWND,
    items: Vec<Entry>,
    // Each row's top and height within the list.
    rows: Vec<(i32, i32)>,
    frame: RECT,
    // The list's full height, which may exceed the window's.
    full: i32,
    scroll: i32,
    hover: Option<usize>,
    still: Option<std::rc::Rc<liquid::Still>>,
}
impl Level {
    fn measure(items: Vec<Entry>, f: &Fonts, k: f32) -> Self {
        let px = |n: f32| (n * k).round() as i32;
        let mut y = 0;
        let mut widest = WIDTH.0 * k;
        let left = gutter(&items);
        let rows = items
            .iter()
            .map(|e| {
                let h = px(if e.separator { RULE } else { ROW });
                let top = y;
                y += h;
                let gutter = if e.disabled { 16. } else { left };
                widest = widest.max(width(&f.0, TEXT * k, &e.label) + (gutter + TAIL) * k);
                (top, h)
            })
            .collect();
        let w = widest.min(WIDTH.1 * k).ceil() as i32;
        Self {
            still: None,
            hwnd: null_mut(),
            items,
            rows,
            frame: RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: y + 2 * px(PAD),
            },
            full: y,
            scroll: 0,
            hover: None,
        }
    }
    fn size(&self) -> (i32, i32) {
        (
            self.frame.right - self.frame.left,
            self.frame.bottom - self.frame.top,
        )
    }
    fn move_to(&mut self, x: i32, y: i32, h: i32) {
        let w = self.size().0;
        self.frame = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
    }
    fn limit(&self, k: f32) -> i32 {
        (self.full + 2 * (PAD * k).round() as i32 - self.size().1).max(0)
    }
    fn row_at(&self, p: POINT, k: f32) -> Option<usize> {
        let y = p.y - self.frame.top - (PAD * k).round() as i32 + self.scroll;
        self.rows
            .iter()
            .position(|&(top, h)| y >= top && y < top + h)
    }
    // Scroll a row chosen from the keyboard into view.
    fn reveal(&mut self, row: usize, k: f32) {
        let (top, h) = self.rows[row];
        let room = self.size().1 - 2 * (PAD * k).round() as i32;
        self.scroll = self
            .scroll
            .min(top)
            .max(top + h - room)
            .clamp(0, self.limit(k));
    }
    fn draw(&self, s: &Settings, f: &Fonts, k: f32) -> Image {
        let px = |n: f32| (n * k).round() as i32;
        let (w, h) = self.size();
        let glass = s.glass_enabled();
        let mut im = Image::blank(w, h);
        let alpha = if glass { 0.88 } else { 1. };
        // What text and lines are drawn in, and what they are drawn on.
        let (back, ink, muted) = if s.light {
            ([250, 250, 252], [28, 29, 34], [104, 106, 118])
        } else {
            (s.surface(), WHITE, MUTED)
        };
        im.panel(0, 0, w, h, CORNER * k, back, alpha, glass);
        let ticked = self.items.iter().any(|e| e.checked);
        let left = gutter(&self.items);
        for (i, (e, &(top, rh))) in self.items.iter().zip(&self.rows).enumerate() {
            let y = px(PAD) + top - self.scroll;
            if y < 0 || y + rh > h {
                continue;
            }
            let cy = y + rh / 2;
            if e.separator {
                im.panel(px(16.), cy, w - px(32.), 1, 0., ink, 0.09, false);
                continue;
            }
            if self.hover == Some(i) && e.selectable() {
                let (x, r) = (px(PAD), (CORNER - PAD) * k);
                im.panel(x, y, w - 2 * x, rh, r, ink, 0.08, false);
                im.panel(x, y, w - 2 * x, rh, r, s.style.accent, 0.2, false);
            }
            // Headings sit at the edge; choices leave room for a tick.
            let gutter = if e.disabled { 16. } else { left } * k;
            let size = if e.disabled { 15. } else { TEXT } * k;
            let color = if e.disabled { muted } else { ink };
            let label = fit(&f.0, size, &e.label, w as f32 - gutter - TAIL * k);
            let centre = gutter + width(&f.0, size, &label) / 2.;
            im.ink(&f.0, &label, centre.round() as i32, cy, size, 1., color);
            if e.checked {
                // A light menu is given an accent already deep enough.
                let tick = if s.light {
                    s.style.accent
                } else {
                    readable(s.style.accent)
                };
                im.ink(&f.1, "\u{e73e}", px(20.), cy, 13. * k, 1., tick);
            }
            if let Some(symbol) = e.symbol {
                let at = if ticked { 41. } else { 23. };
                let color = if e.disabled { muted } else { ink };
                im.ink(&f.1, &symbol.to_string(), px(at), cy, 15. * k, 1., color);
            }
            if !e.children.is_empty() {
                im.ink(&f.1, "\u{e76c}", w - px(18.), cy, 11. * k, 1., muted);
            }
        }
        if self.scroll > 0 {
            im.ink(&f.1, "\u{e70e}", w - px(18.), px(PAD), 9. * k, 1., muted);
        }
        if self.scroll < self.limit(k) {
            im.ink(
                &f.1,
                "\u{e70d}",
                w - px(18.),
                h - px(PAD),
                9. * k,
                1.,
                muted,
            );
        }
        im
    }
    // `shift` moves the picture while it opens; `frame` stays where it rests.
    unsafe fn show(&self, s: &Settings, f: &Fonts, k: f32, alpha: u8, shift: i32) {
        let m = (SHADE * k).round() as i32;
        let picture = liquid::behind(
            self.still.as_ref(),
            (self.frame.left, self.frame.top),
            || self.draw(s, f, k),
        );
        let image = shaded(&picture, m, k);
        let at = Layout {
            x: self.frame.left - m,
            y: self.frame.top - m + shift,
            w: image.w,
            h: image.h,
            buttons: vec![],
        };
        display_alpha(self.hwnd, &at, &image, alpha);
    }
}

enum Action {
    Stay,
    Close,
    Choose(usize),
}

struct Open<'a> {
    levels: Vec<Level>,
    // The row under the pointer and when it got there, to open or close
    // submenus after a short rest.
    resting: Option<(usize, usize, Instant)>,
    pointer: (i32, i32),
    screen: RECT,
    k: f32,
    s: &'a Settings,
    f: &'a Fonts,
}
impl Open<'_> {
    unsafe fn window(&self, root: bool) -> HWND {
        let class = wide(CLASS);
        let instance = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        });
        let quiet = if root { 0 } else { WS_EX_NOACTIVATE };
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | quiet,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    }
    unsafe fn redraw(&self, level: usize) {
        self.levels[level].show(self.s, self.f, self.k, 255, 0);
    }
    unsafe fn close_after(&mut self, level: usize) {
        while self.levels.len() > level + 1 {
            if let Some(gone) = self.levels.pop() {
                DestroyWindow(gone.hwnd);
            }
        }
    }
    unsafe fn open(&mut self, level: usize, row: usize, keyboard: bool) {
        self.close_after(level);
        let parent = &self.levels[level];
        let children = parent.items[row].children.clone();
        if children.is_empty() || !parent.items[row].selectable() {
            return;
        }
        let top = parent.frame.top + parent.rows[row].0 - parent.scroll;
        let mut next = Level::measure(children, self.f, self.k);
        let (w, h) = next.size();
        let h = h.min(self.screen.bottom - self.screen.top);
        let (x, y) = beside(parent.frame, top, w, h, self.screen);
        next.move_to(x, y, h);
        if keyboard {
            next.hover = step(&next.items, None, true);
        }
        next.hwnd = self.window(false);
        if next.hwnd.is_null() {
            return;
        }
        next.still = liquid::Still::take(next.frame, self.k, self.s);
        next.show(self.s, self.f, self.k, 255, 0);
        ShowWindow(next.hwnd, SW_SHOWNOACTIVATE);
        self.levels.push(next);
    }
    fn level_at(&self, p: POINT) -> Option<usize> {
        self.levels.iter().rposition(|l| {
            p.x >= l.frame.left && p.x < l.frame.right && p.y >= l.frame.top && p.y < l.frame.bottom
        })
    }
    unsafe fn point(&mut self, p: POINT) {
        // A still pointer must not take the highlight back from the keyboard.
        if self.pointer == (p.x, p.y) {
            return;
        }
        self.pointer = (p.x, p.y);
        let Some(level) = self.level_at(p) else {
            return;
        };
        let row = self.levels[level].row_at(p, self.k);
        let Some(row) = row.filter(|&i| self.levels[level].items[i].selectable()) else {
            return;
        };
        // Keep the rows that lead here highlighted.
        for above in 0..level {
            let child = &self.levels[above + 1].items;
            let opener = self.levels[above]
                .items
                .iter()
                .position(|e| &e.children == child);
            if opener.is_some() && self.levels[above].hover != opener {
                self.levels[above].hover = opener;
                self.redraw(above);
            }
        }
        if self.levels[level].hover != Some(row) {
            self.levels[level].hover = Some(row);
            self.resting = Some((level, row, Instant::now()));
            self.redraw(level);
        }
    }
    unsafe fn rest(&mut self) {
        if let Some((level, row, since)) = self.resting
            && since.elapsed() >= Duration::from_millis(180)
        {
            self.resting = None;
            if level < self.levels.len() && self.levels[level].hover == Some(row) {
                self.open(level, row, false);
            }
        }
    }
    unsafe fn click(&mut self, p: POINT) -> Action {
        let Some(level) = self.level_at(p) else {
            return Action::Stay;
        };
        let Some(row) = self.levels[level].row_at(p, self.k) else {
            return Action::Stay;
        };
        let entry = &self.levels[level].items[row];
        if !entry.selectable() {
            Action::Stay
        } else if entry.children.is_empty() {
            Action::Choose(entry.id)
        } else {
            self.resting = None;
            self.open(level, row, false);
            Action::Stay
        }
    }
    unsafe fn wheel(&mut self, p: POINT, up: bool) {
        let Some(level) = self.level_at(p) else {
            return;
        };
        self.close_after(level);
        let k = self.k;
        let list = &mut self.levels[level];
        let by = (ROW * k * 3.).round() as i32;
        list.scroll = (list.scroll + if up { -by } else { by }).clamp(0, list.limit(k));
        self.redraw(level);
    }
    unsafe fn key(&mut self, key: u16) -> Action {
        let level = self.levels.len() - 1;
        let list = &self.levels[level];
        let hover = list.hover;
        match key {
            VK_ESCAPE if level == 0 => Action::Close,
            VK_ESCAPE | VK_LEFT if level > 0 => {
                self.close_after(level - 1);
                Action::Stay
            }
            VK_MENU | VK_F10 => Action::Close,
            VK_UP | VK_DOWN | VK_HOME | VK_END => {
                let from = if matches!(key, VK_HOME | VK_END) {
                    None
                } else {
                    hover
                };
                let down = matches!(key, VK_DOWN | VK_HOME);
                if let Some(row) = step(&list.items, from, down) {
                    let k = self.k;
                    let list = &mut self.levels[level];
                    list.hover = Some(row);
                    list.reveal(row, k);
                    self.resting = None;
                    self.redraw(level);
                }
                Action::Stay
            }
            VK_RIGHT | VK_RETURN | VK_SPACE => match hover {
                Some(row) if !list.items[row].children.is_empty() => {
                    self.open(level, row, true);
                    Action::Stay
                }
                Some(row) if key != VK_RIGHT => Action::Choose(list.items[row].id),
                _ => Action::Stay,
            },
            _ => Action::Stay,
        }
    }
}

// Shows the menu and returns the chosen item's id, or 0. Like TrackPopupMenu it
// runs its own message loop until the menu closes.
pub unsafe fn track(m: HMENU, owner: HWND, p: POINT, s: &Settings, f: &Fonts) -> usize {
    let items = read(m);
    if items.is_empty() {
        return 0;
    }
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
    let k = screens::dpi() as f32 / 96.;
    let mut menu = Open {
        levels: Vec::new(),
        resting: None,
        pointer: (i32::MIN, i32::MIN),
        screen: info.rcMonitor,
        k,
        s,
        f,
    };
    let mut first = Level::measure(items, f, k);
    let (w, h) = first.size();
    let h = h.min(menu.screen.bottom - menu.screen.top);
    let (x, y) = place(p, w, h, menu.screen, !s.top);
    first.move_to(x, y, h);
    first.hwnd = menu.window(true);
    let root = first.hwnd;
    if root.is_null() {
        return 0;
    }
    // It grows out from the bar: a short slide away from it as it appears.
    let away = if s.top { -1. } else { 1. } * 9. * k;
    let frames: &[(u8, f32)] = if s.animate {
        &[(90, 1.), (170, 0.55), (225, 0.25), (250, 0.08), (255, 0.)]
    } else {
        &[(255, 0.)]
    };
    first.still = liquid::Still::take(first.frame, k, s);
    for (i, &(alpha, left)) in frames.iter().enumerate() {
        first.show(s, f, k, alpha, (away * left).round() as i32);
        if i == 0 {
            ShowWindow(root, SW_SHOW);
            SetForegroundWindow(root);
            SetFocus(root);
            SetCapture(root);
        } else {
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    menu.levels.push(first);
    SetTimer(root, 1, 30, None);
    let (chosen, held, quit) = run(&mut menu, root);
    KillTimer(root, 1);
    ReleaseCapture();
    // Hand focus back before the windows go, as the actions expect.
    let front = GetForegroundWindow();
    if menu.levels.iter().any(|l| l.hwnd == front) {
        SetForegroundWindow(owner);
    }
    menu.close_after(0);
    DestroyWindow(root);
    for msg in held {
        if msg.hwnd.is_null() {
            PostThreadMessageW(GetCurrentThreadId(), msg.message, msg.wParam, msg.lParam);
        } else {
            PostMessageW(msg.hwnd, msg.message, msg.wParam, msg.lParam);
        }
    }
    if let Some(code) = quit {
        PostQuitMessage(code as i32);
    }
    chosen
}

// The chosen id, messages meant for Prism's own loop, and any quit code.
unsafe fn run(menu: &mut Open, root: HWND) -> (usize, Vec<MSG>, Option<WPARAM>) {
    let mut held = Vec::new();
    let mut focused = false;
    loop {
        let mut msg: MSG = zeroed();
        match GetMessageW(&mut msg, null_mut(), 0, 0) {
            0 => return (0, held, Some(msg.wParam)),
            -1 => return (0, held, None),
            _ => {}
        }
        let ours = menu.levels.iter().any(|l| l.hwnd == msg.hwnd);
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        let action = match msg.message {
            WM_TIMER if ours => {
                // Another app taking over closes the menu. Windows reports no
                // window at all for a moment while activation changes hands.
                let front = GetForegroundWindow();
                if front == root {
                    focused = true;
                    if GetCapture() != root {
                        SetCapture(root);
                    }
                } else if focused && !front.is_null() {
                    return (0, held, None);
                }
                menu.rest();
                Action::Stay
            }
            WM_MOUSEMOVE => {
                SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
                menu.point(cursor);
                Action::Stay
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                if menu.level_at(cursor).is_none() {
                    Action::Close
                } else {
                    Action::Stay
                }
            }
            WM_LBUTTONUP | WM_RBUTTONUP => menu.click(cursor),
            WM_MOUSEWHEEL => {
                menu.wheel(cursor, (msg.wParam >> 16) as i16 > 0);
                Action::Stay
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => menu.key(msg.wParam as u16),
            WM_KEYUP | WM_SYSKEYUP => Action::Stay,
            // Requests to open something else, or to quit, come first.
            WM_HOTKEY | WM_CLOSE => {
                held.push(msg);
                Action::Close
            }
            OPEN_SETTINGS
            | OPEN_CONTROLS
            | OPEN_HOME
            | OPEN_PLAYER
            | OPEN_START
            | keyboard::FOCUS => {
                held.push(msg);
                Action::Close
            }
            // Background notices wait until the menu closes.
            n if n >= WM_APP && !ours => {
                held.push(msg);
                Action::Stay
            }
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                Action::Stay
            }
        };
        match action {
            Action::Stay => {}
            Action::Close => return (0, held, None),
            Action::Choose(id) => return (id, held, None),
        }
    }
}

// Offscreen check: the menu with one submenu open, with glass and without,
// over a synthetic desktop.
pub unsafe fn preview(menus: &[(HMENU, Option<usize>)], s: &Settings, f: &Fonts, path: &str) {
    let gap = 24;
    let mut panels = Vec::new();
    let (mut x, mut tall) = (gap, 0);
    for glass in [true, false] {
        let mut s = s.clone();
        s.liquid_glass = Some(glass);
        for &(m, open) in menus {
            let mut list = Level::measure(read(m), f, 1.);
            list.hover = open.or_else(|| step(&list.items, None, true));
            let (w, h) = list.size();
            let sub = open.map(|row| {
                let mut sub = Level::measure(list.items[row].children.clone(), f, 1.);
                sub.hover = step(&sub.items, None, true);
                (sub, list.rows[row].0)
            });
            panels.push((shaded(&list.draw(&s, f, 1.), 18, 1.), x - 18, gap - 18));
            tall = tall.max(h);
            x += w;
            if let Some((sub, top)) = sub {
                let (sw, sh) = sub.size();
                panels.push((shaded(&sub.draw(&s, f, 1.), 18, 1.), x - 22, gap + top - 18));
                tall = tall.max(top + sh);
                x += sw - 4;
            }
            x += gap;
        }
    }
    let height = tall + gap * 2;
    let mut sheet = Image::blank(x, height);
    for j in 0..height {
        for i in 0..x {
            let wave = |period: f32| ((i + j * 2) as f32 / period).sin() * 0.5 + 0.5;
            let c = [
                (30. + 160. * wave(97.)) as u8,
                (60. + 120. * wave(61.)) as u8,
                (110. + 130. * wave(143.)) as u8,
            ];
            sheet.pixel(i, j, c, 1.);
        }
    }
    for (panel, left, top) in panels {
        // Premultiplied panel over the desktop.
        for j in 0..panel.h {
            for i in 0..panel.w {
                let from = &panel.data[((j * panel.w + i) * 4) as usize..][..4];
                if !(0..sheet.h).contains(&(top + j)) || !(0..sheet.w).contains(&(left + i)) {
                    continue;
                }
                let to = ((top + j) * sheet.w + left + i) as usize * 4;
                let under = 255 - from[3] as u32;
                for k in 0..3 {
                    sheet.data[to + k] =
                        (from[k] as u32 + sheet.data[to + k] as u32 * under / 255).min(255) as u8;
                }
            }
        }
    }
    sheet.save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(kinds: &str) -> Vec<Entry> {
        kinds
            .chars()
            .map(|c| Entry {
                separator: c == '-',
                disabled: c == 'd',
                ..Entry::default()
            })
            .collect()
    }

    #[test]
    fn arrows_skip_rules_and_headings_and_wrap() {
        let items = entries("dx-x");
        assert_eq!(step(&items, None, true), Some(1));
        assert_eq!(step(&items, Some(1), true), Some(3));
        assert_eq!(step(&items, Some(3), true), Some(1));
        assert_eq!(step(&items, Some(1), false), Some(3));
        assert_eq!(step(&items, None, false), Some(3));
        assert_eq!(step(&entries("d-"), None, true), None);
        assert_eq!(step(&[], None, true), None);
    }

    #[test]
    fn labels_make_room_for_ticks_and_symbols() {
        let mut items = entries("xx");
        assert_eq!(gutter(&items), GUTTER);
        items[0].symbol = Some('\u{e713}');
        assert_eq!(gutter(&items), 44.);
        items[1].checked = true;
        assert_eq!(gutter(&items), 60.);
    }

    #[test]
    fn menus_stay_on_their_screen() {
        let screen = RECT {
            left: 1920,
            top: 0,
            right: 2820,
            bottom: 1440,
        };
        let at = |x, y| POINT { x, y };
        assert_eq!(place(at(2000, 10), 200, 400, screen, false), (2000, 10));
        // The gear sits at the right edge, so its menu slides back on screen.
        assert_eq!(place(at(2800, 10), 200, 400, screen, false), (2612, 10));
        assert_eq!(place(at(2000, 1430), 200, 400, screen, true), (2000, 1030));
        assert_eq!(place(at(1925, 700), 200, 1440, screen, false), (1925, 0));
        let parent = RECT {
            left: 2600,
            top: 10,
            right: 2800,
            bottom: 400,
        };
        assert_eq!(beside(parent, 100, 200, 300, screen), (2404, 100));
        let parent = RECT {
            left: 1920,
            right: 2120,
            ..parent
        };
        assert_eq!(beside(parent, 1300, 200, 300, screen), (2116, 1140));
    }

    #[test]
    fn reads_the_windows_menu_it_replaces() {
        unsafe {
            let m = CreatePopupMenu();
            let sub = CreatePopupMenu();
            AppendMenuW(sub, MF_CHECKED, 2, wide("Pill").as_ptr());
            AppendMenuW(m, MF_DISABLED, 0, wide("Tom && Jerry").as_ptr());
            AppendMenuW(m, MF_SEPARATOR, 0, null());
            AppendMenuW(m, MF_GRAYED, 7, wide("Unavailable").as_ptr());
            AppendMenuW(m, MF_POPUP, sub as usize, wide("Shape").as_ptr());
            crate::symbol_last(m, '\u{e739}');
            let items = read(m);
            DestroyMenu(m);
            assert_eq!(items[0].label, "Tom & Jerry");
            assert!(items[0].disabled && items[2].disabled);
            assert!(items[1].separator && !items[1].selectable());
            assert!(items[3].selectable() && !items[3].checked);
            assert_eq!((items[2].symbol, items[3].symbol), (None, Some('\u{e739}')));
            let pill = &items[3].children[0];
            assert_eq!(
                (pill.id, pill.label.as_str(), pill.checked),
                (2, "Pill", true)
            );
        }
    }

    // Drives a real menu with posted keys, never the user's keyboard or mouse.
    // Needs a visible desktop: cargo test --release -- --ignored keys_choose
    #[test]
    #[ignore]
    fn keys_choose_an_item_from_a_submenu() {
        unsafe {
            let m = CreatePopupMenu();
            let sub = CreatePopupMenu();
            AppendMenuW(sub, 0, 41, wide("First").as_ptr());
            AppendMenuW(sub, 0, 42, wide("Second").as_ptr());
            AppendMenuW(m, 0, 9, wide("Plain").as_ptr());
            AppendMenuW(m, MF_POPUP, sub as usize, wide("More").as_ptr());
            let presses = std::thread::spawn(|| {
                let class = wide(CLASS);
                let mine = std::process::id();
                for _ in 0..200 {
                    std::thread::sleep(Duration::from_millis(10));
                    let mut h = null_mut();
                    loop {
                        h = FindWindowExW(null_mut(), h, class.as_ptr(), null());
                        let mut pid = 0;
                        if h.is_null() {
                            break;
                        }
                        GetWindowThreadProcessId(h, &mut pid);
                        if pid == mine && IsWindowVisible(h) != 0 {
                            std::thread::sleep(Duration::from_millis(200));
                            for key in [VK_DOWN, VK_DOWN, VK_RIGHT, VK_DOWN, VK_RETURN] {
                                PostMessageW(h, WM_KEYDOWN, key as usize, 0);
                            }
                            return;
                        }
                    }
                }
            });
            let fonts = Fonts::load();
            let s = Settings::default();
            let at = POINT { x: 400, y: 200 };
            let chosen = track(m, null_mut(), at, &s, &fonts);
            presses.join().unwrap();
            DestroyMenu(m);
            assert_eq!(chosen, 42);
        }
    }
}
