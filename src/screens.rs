use super::*;
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

thread_local! {static SCREEN:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
// The primary bar's window on a secondary display's thread, zero on the primary.
thread_local! {static OWNER:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
// A display thread only owns its own bar, and the primary restarts a bar that
// stops by itself. Ask the primary to exit so it stops every bar.
pub unsafe fn quit() {
    match OWNER.get() {
        0 => PostQuitMessage(0),
        owner => {
            PostMessageW(owner as HWND, WM_CLOSE, 0, 0);
        }
    }
}
pub unsafe fn info() -> Option<MONITORINFO> {
    let id = SCREEN.get();
    let monitor = if id == 0 {
        MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
    } else {
        id as HMONITOR
    };
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    (GetMonitorInfoW(monitor, &mut m) != 0 && (id == 0 || m.dwFlags & 1 == 0)).then_some(m)
}
pub unsafe fn bounds() -> RECT {
    info().unwrap_or_default().rcMonitor
}
pub unsafe fn dpi() -> u32 {
    let mut x = 96;
    let mut y = 96;
    if GetDpiForMonitor(
        MonitorFromRect(&bounds(), MONITOR_DEFAULTTOPRIMARY),
        MDT_EFFECTIVE_DPI,
        &mut x,
        &mut y,
    ) == 0
    {
        x
    } else {
        GetDpiForSystem()
    }
}
unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    if GetMonitorInfoW(h, &mut m) != 0 && m.dwFlags & 1 == 0 {
        (*(data as *mut Vec<usize>)).push(h as usize);
    }
    1
}
#[derive(Default)]
pub struct Displays(HashMap<usize, (Arc<AtomicBool>, std::thread::JoinHandle<()>)>);
impl Displays {
    pub unsafe fn sync(&mut self, enabled: bool, owner: HWND) {
        let mut ids: Vec<usize> = vec![];
        if enabled {
            EnumDisplayMonitors(null_mut(), null(), Some(collect), (&raw mut ids) as isize);
        }
        self.0.retain(|id, (stop, t)| {
            if !ids.contains(id) {
                stop.store(true, Ordering::Release);
            }
            !t.is_finished()
        });
        let owner = owner as usize;
        for id in ids {
            self.0.entry(id).or_insert_with(|| {
                let stop = Arc::new(AtomicBool::new(false));
                let quit = stop.clone();
                let t = std::thread::spawn(move || {
                    SCREEN.set(id);
                    OWNER.set(owner);
                    run_bar(
                        Settings::read(),
                        paint::Fonts::load(),
                        None,
                        owner as HWND,
                        Some(&quit),
                    );
                });
                (stop, t)
            });
        }
    }
    pub fn stop(&mut self) {
        for (quit, _) in self.0.values() {
            quit.store(true, Ordering::Release);
        }
        // Avoid blocking the primary STA during shell broadcasts.
        let start = std::time::Instant::now();
        while self.0.values().any(|(_, t)| !t.is_finished()) && start.elapsed().as_millis() < 900 {
            unsafe {
                let mut msg = zeroed();
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
}

#[derive(Default)]
pub struct Reservation {
    data: Option<APPBARDATA>,
    previous: Option<(i32, i32, i32, i32, i32, usize)>,
}
impl Reservation {
    pub unsafe fn sync(&mut self, r: RECT, extent: i32) {
        let shell = tray::explorer_tray();
        let key = (r.left, r.top, r.right, r.bottom, extent, shell as usize);
        if self.previous == Some(key) {
            return;
        }
        if let Some(mut old) = self.data.take() {
            SHAppBarMessage(ABM_REMOVE, &mut old);
            DestroyWindow(old.hWnd);
        }
        self.previous = None;
        if extent == 0 || shell.is_null() {
            return;
        }
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            r.left,
            r.top,
            1,
            1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if h.is_null() {
            return;
        }
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: h,
            uCallbackMessage: WM_APP + 66,
            ..zeroed()
        };
        if SHAppBarMessage(ABM_NEW, &mut data) == 0 {
            DestroyWindow(h);
            return;
        }
        data.uEdge = if extent > 0 { ABE_TOP } else { ABE_BOTTOM };
        data.rc = shell::reserve(r, extent);
        SHAppBarMessage(ABM_QUERYPOS, &mut data);
        let free = data.rc;
        data.rc = shell::reserve(
            free,
            if extent > 0 {
                (r.top + extent - free.top).max(1)
            } else {
                (r.bottom + extent - free.bottom).min(-1)
            },
        );
        SHAppBarMessage(ABM_SETPOS, &mut data);
        let b = data.rc;
        SetWindowPos(
            h,
            null_mut(),
            b.left,
            b.top,
            b.right - b.left,
            b.bottom - b.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        self.data = Some(data);
        self.previous = Some(key);
    }
}

#[test]
fn quitting_from_a_secondary_display_closes_the_primary() {
    unsafe {
        let primary = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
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
        assert!(!primary.is_null());
        let mut msg: MSG = zeroed();
        OWNER.set(primary as usize);
        quit();
        assert_ne!(
            PeekMessageW(&mut msg, primary, WM_CLOSE, WM_CLOSE, PM_REMOVE),
            0
        );
        OWNER.set(0);
        quit();
        assert_ne!(
            PeekMessageW(&mut msg, null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE),
            0
        );
        DestroyWindow(primary);
    }
}

#[test]
fn monitor_offsets_preserve_edge_alignment() {
    for area in [
        RECT {
            left: -900,
            top: -360,
            right: 0,
            bottom: 1080,
        },
        RECT {
            left: 1920,
            top: 0,
            right: 2820,
            bottom: 1440,
        },
    ] {
        for top in [true, false] {
            let s = Settings {
                rose: true,
                height: 30,
                gap: 8,
                top,
                ..Default::default()
            };
            let l = Layout::new(&s, area, 96, 12);
            assert_eq!(l.x, area.left);
            assert_eq!(l.w, 900);
            let extent = if top {
                l.y + l.h - area.top
            } else {
                l.y - area.bottom
            };
            assert_eq!(extent.abs(), 38);
            let work = shell::reserve(area, extent);
            assert_eq!(work.bottom - work.top, 38);
            for &(id, x, w) in &l.buttons {
                assert_eq!(
                    l.hit(POINT {
                        x: l.x + x + w / 2,
                        y: l.y + 4
                    }),
                    Some(id)
                );
            }
        }
    }
}
