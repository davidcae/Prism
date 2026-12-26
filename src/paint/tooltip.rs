use super::*;
use std::time::Instant;

#[derive(Default)]
pub struct Tooltip {
    hwnd: HWND,
    pending: Option<(Item, Instant)>,
    shown: Option<(String, i32, i32)>,
}
fn label(item: Item, apps: &[App], t: SYSTEMTIME) -> String {
    match item {
        Window(i) => {
            return apps[i]
                .title
                .trim_end_matches(".exe")
                .trim_end_matches(".lnk")
                .to_string();
        }
        Clock => {
            return format!(
                "{:04}-{:02}-{:02}   ·   Calendar and notifications",
                t.wYear, t.wMonth, t.wDay
            );
        }
        Battery => "Power and battery",
        Start => "Start",
        Search => "Search apps",
        Explorer => "File Explorer",
        More => "More apps",
        Tasks => "Task view",
        Controls => "Control Center",
        Tray => "Show hidden icons",
        Alerts => "Notifications",
        Stats => "CPU and memory",
        Music => "Media player",
        Clipboard => "Clipboard history",
        Network => "Network",
        Sound => "Volume · Scroll to adjust · Middle-click to mute",
        Desktop => "Show desktop",
        Options => "Prism settings",
    }
    .into()
}
impl Tooltip {
    pub unsafe fn hide(&mut self) {
        if self.shown.take().is_some() {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.pending = None;
    }
    pub unsafe fn update(
        &mut self,
        l: &Layout,
        s: &Settings,
        item: Option<Item>,
        apps: &[App],
        fonts: &Fonts,
        t: SYSTEMTIME,
    ) {
        let Some(id) = item else {
            self.hide();
            return;
        };
        if self.pending.map(|p| p.0) != Some(id) {
            self.hide();
            self.pending = Some((id, Instant::now()));
            return;
        }
        if self.pending.unwrap().1.elapsed().as_millis() < 520 {
            return;
        }
        let Some(&(_, x, w)) = l.buttons.iter().find(|b| b.0 == id) else {
            return;
        };
        let cx = l.x + x + w / 2;
        let text = label(id, apps, t);
        if self
            .shown
            .as_ref()
            .is_some_and(|(v, a, b)| v == &text && *a == cx && *b == l.y)
        {
            return;
        }
        if self.hwnd.is_null() {
            self.hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST,
                wide("Static").as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if self.hwnd.is_null() {
                return;
            }
        }
        let k = screens::dpi() as f32 / 96.;
        let size = 16. * k;
        let font = fonts.0.as_scaled(size);
        let mut width = 0.;
        let mut line = String::new();
        for c in text.chars() {
            let advance = font.h_advance(font.glyph_id(c));
            if width + advance > 330. * k {
                line.push('…');
                width += size;
                break;
            }
            line.push(c);
            width += advance;
        }
        let w = (width + 26. * k).ceil() as i32;
        let h = (34. * k).round() as i32;
        let mut image = Image::blank(w, h);
        image.panel(0, 0, w, h, 12. * k, [29, 29, 36], 1., s.glass_enabled());
        image.text(&fonts.0, &line, w / 2, h / 2, size, 1.);
        let r = screens::bounds();
        let x = (cx - w / 2).clamp(r.left, (r.right - w).max(r.left));
        let y = if s.top { l.y + l.h + 9 } else { l.y - h - 9 };
        display(
            self.hwnd,
            &Layout {
                x,
                y,
                w,
                h,
                buttons: vec![],
            },
            &image,
        );
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        self.shown = Some((text, cx, l.y));
    }
}
