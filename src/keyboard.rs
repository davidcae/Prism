use super::*;
pub const ID: usize = 227;
pub const FOCUS: u32 = WM_APP + 77;
pub struct Navigation {
    bar: HWND,
    index: Option<usize>,
    previous: HWND,
    registered: bool,
}
impl Navigation {
    pub unsafe fn new(bar: HWND, primary: bool) -> Self {
        let registered = primary
            && RegisterHotKey(
                bar,
                ID as i32,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                VK_T as u32,
            ) != 0;
        Self {
            bar,
            index: None,
            previous: null_mut(),
            registered,
        }
    }
    pub unsafe fn route(&mut self, bar: HWND, p: POINT) {
        let current = MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY);
        let mut h = null_mut();
        loop {
            h = FindWindowExW(
                null_mut(),
                h,
                wide("PrismSecondaryTaskbar").as_ptr(),
                null(),
            );
            if h.is_null() {
                break;
            }
            if MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) == current {
                PostMessageW(h, FOCUS, 0, 0);
                return;
            }
        }
        self.start(bar);
    }
    pub unsafe fn next_display(&mut self) {
        let first = FindWindowW(wide("PrismGlassTaskbar").as_ptr(), null());
        let next = FindWindowExW(
            null_mut(),
            if self.bar == first {
                null_mut()
            } else {
                self.bar
            },
            wide("PrismSecondaryTaskbar").as_ptr(),
            null(),
        );
        let h = if next.is_null() { first } else { next };
        if !h.is_null() && h != self.bar {
            self.end(false);
            PostMessageW(h, FOCUS, 0, 0);
        }
    }
    pub unsafe fn start(&mut self, h: HWND) {
        if self.index.is_none() {
            self.previous = GetForegroundWindow();
        }
        if IsWindowVisible(h) == 0 {
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        SetForegroundWindow(h);
        SetFocus(h);
        self.index = Some(0);
    }
    pub unsafe fn point(&mut self, bar: HWND, l: &Layout) -> Option<POINT> {
        let i = self.index?;
        if GetFocus() != bar || l.buttons.is_empty() {
            self.end(false);
            return None;
        }
        let (_, x, w) = l.buttons[i % l.buttons.len()];
        Some(POINT {
            x: l.x + x + w / 2,
            y: l.y + l.h / 2,
        })
    }
    pub unsafe fn end(&mut self, restore: bool) {
        if self.index.take().is_some() && restore && IsWindow(self.previous) != 0 {
            SetForegroundWindow(self.previous);
        }
    }
    pub unsafe fn navigate(&mut self, key: u16, l: &Layout, apps: &[App]) {
        let n = l.buttons.len();
        if n == 0 {
            return;
        }
        let i = self.index.unwrap_or(0) % n;
        self.index = Some(match key {
            VK_ESCAPE => {
                self.end(true);
                return;
            }
            VK_HOME => 0,
            VK_END => n - 1,
            VK_LEFT => (i + n - 1) % n,
            VK_TAB if GetKeyState(VK_SHIFT as i32) < 0 => (i + n - 1) % n,
            VK_TAB | VK_RIGHT => (i + 1) % n,
            VK_0..=VK_9 => l
                .buttons
                .iter()
                .position(|b| b.0 == Window(((key - VK_0 + 9) % 10) as usize))
                .unwrap_or(i),
            VK_A..=VK_Z => (1..=n)
                .map(|d| (i + d) % n)
                .find(|j| {
                    if let Window(a) = l.buttons[*j].0 {
                        let app = &apps[a];
                        let name = app.path.rsplit(char::from(92)).next().unwrap_or("");
                        return name.to_ascii_uppercase().starts_with(key as u8 as char);
                    }
                    false
                })
                .unwrap_or(i),
            _ => i,
        });
    }
}
impl Drop for Navigation {
    fn drop(&mut self) {
        unsafe {
            if self.registered {
                UnregisterHotKey(self.bar, ID as i32);
            }
        }
    }
}

#[test]
fn keyboard_wraps_and_selects_apps() {
    let mut keys = unsafe { Navigation::new(null_mut(), false) };
    let l = Layout {
        w: 100,
        h: 30,
        x: 0,
        y: 0,
        buttons: vec![(Start, 0, 20), (Window(0), 20, 20), (Options, 40, 20)],
    };
    let apps = [App {
        path: "Editor.exe".into(),
        title: String::new(),
        hwnd: null_mut(),
        others: vec![],
    }];
    for (key, index) in [
        (VK_LEFT, 2),
        (VK_RIGHT, 0),
        (VK_END, 2),
        (VK_HOME, 0),
        (VK_1, 1),
        (VK_RIGHT, 2),
        (VK_E, 1),
    ] {
        unsafe {
            keys.navigate(key, &l, &apps);
        }
        assert_eq!(keys.index, Some(index));
    }
}
