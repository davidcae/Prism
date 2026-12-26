use super::*;
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

pub(super) fn reserve(screen: RECT, extent: i32) -> RECT {
    if extent > 0 {
        RECT {
            bottom: screen.top + extent,
            ..screen
        }
    } else {
        RECT {
            top: screen.bottom + extent,
            ..screen
        }
    }
}
// Cooperate with an installed WinRust shell through its normal user-writable preference.
// Do not overwrite another edit made while Prism is running.
struct WinRust {
    path: PathBuf,
    original: Vec<u8>,
    written: Vec<u8>,
    reveal: Option<std::time::Instant>,
}
impl WinRust {
    unsafe fn open() -> Option<Self> {
        if tools::topbar().is_null() {
            return None;
        }
        let path = PathBuf::from(std::env::var_os("ProgramData")?).join("WinRust/autohide.txt");
        let original = fs::read(&path).ok()?;
        if !matches!(original.as_slice(), b"0" | b"1" | b"2") {
            return None;
        }
        Some(Self {
            path,
            written: original.clone(),
            original,
            reveal: None,
        })
    }
    fn change(&mut self, desired: &[u8]) {
        if self.written == desired || fs::read(&self.path).ok().as_ref() != Some(&self.written) {
            return;
        }
        if fs::OpenOptions::new()
            .write(true)
            .open(&self.path)
            .and_then(|mut file| file.write_all(desired))
            .is_ok()
        {
            self.written = desired.to_vec();
            #[cfg(not(test))]
            unsafe {
                let target = tools::topbar();
                let msg = RegisterWindowMessageW(wide("WinRustStyleChanged").as_ptr());
                if !target.is_null() && msg != 0 {
                    PostMessageW(target, msg, 0, 0);
                }
            }
        }
    }
    fn update(&mut self) {
        if self
            .reveal
            .is_some_and(|start| start.elapsed() < Duration::from_secs(10))
        {
            self.change(b"0");
        } else {
            self.change(b"1");
        }
    }
}
impl Drop for WinRust {
    fn drop(&mut self) {
        let original = self.original.clone();
        self.change(&original);
    }
}
// A separate, non-visible appbar reserves only the strip occupied by the dock.
// Its lifetime is bound to the pipe from the main process, even after a crash.
pub unsafe fn guard() {
    use std::sync::mpsc::RecvTimeoutError::*;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = [0; 4];
        let mut input = std::io::stdin().lock();
        while input.read_exact(&mut bytes).is_ok() {
            if tx.send(i32::from_le_bytes(bytes)).is_err() {
                break;
            }
        }
    });
    let Ok(mut extent) = rx.recv() else { return };
    let mut owned: HWND = null_mut();
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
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
    if hwnd.is_null() {
        return;
    }
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_APP + 2,
        ..zeroed()
    };
    let mut winrust = WinRust::open();
    let original = SHAppBarMessage(ABM_GETSTATE, &mut data);
    // Auto-hide releases the stock work area. This setting is shared across displays and restored on exit.
    let temporary = tools::topbar().is_null() && original & ABS_AUTOHIDE as usize == 0;
    if temporary {
        data.lParam = (original | ABS_AUTOHIDE as usize) as isize;
        SHAppBarMessage(ABM_SETSTATE, &mut data);
    }
    let mut showing_tray: Option<std::time::Instant> = None;
    let mut installed = None;
    let mut previous = null_mut();
    let mut secondary = Vec::new();
    let mut msg: MSG = zeroed();
    loop {
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_APP + 2 && msg.wParam == ABN_POSCHANGED as usize {
                let mut work: RECT = zeroed();
                SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
                if (extent > 0 && work.top < extent)
                    || (extent < 0 && work.bottom > GetSystemMetrics(SM_CYSCREEN) + extent)
                {
                    installed = None;
                }
            }
            DispatchMessageW(&msg);
        }
        if winrust.is_none() && !tools::topbar().is_null() {
            winrust = WinRust::open();
        }
        if let Some(other) = &mut winrust {
            other.update();
        }
        let multi = !FindWindowW(wide("PrismSecondaryTaskbar").as_ptr(), null()).is_null();
        let mut other = null_mut();
        loop {
            other = FindWindowExW(
                null_mut(),
                other,
                wide("Shell_SecondaryTrayWnd").as_ptr(),
                null(),
            );
            if other.is_null() {
                break;
            }
            if multi
                && IsWindowVisible(other) != 0
                && ShowWindowAsync(other, SW_HIDE) != 0
                && !secondary.contains(&other)
            {
                secondary.push(other);
            }
            if !multi && secondary.contains(&other) {
                ShowWindowAsync(other, SW_SHOWNOACTIVATE);
            }
        }
        if !multi {
            secondary.clear();
        }
        let tray = tray::explorer_tray();
        if !tray.is_null() {
            if tray != previous {
                previous = tray;
                SHAppBarMessage(ABM_NEW, &mut data);
                installed = None;
            }
            if showing_tray.is_some_and(|start| start.elapsed() < Duration::from_secs(10)) {
                if IsWindowVisible(tray) == 0 {
                    ShowWindowAsync(tray, SW_SHOWNOACTIVATE);
                }
            } else if IsWindowVisible(tray) != 0 && ShowWindowAsync(tray, SW_HIDE) != 0 {
                owned = tray;
            }
            let w = GetSystemMetrics(SM_CXSCREEN);
            let h = GetSystemMetrics(SM_CYSCREEN);
            if installed != Some((extent, w, h))
                && extent != 0
                && extent.unsigned_abs() <= h as u32 / 2
            {
                data.uEdge = if extent > 0 { ABE_TOP } else { ABE_BOTTOM };
                data.rc = reserve(
                    RECT {
                        left: 0,
                        top: 0,
                        right: w,
                        bottom: h,
                    },
                    extent,
                );
                SHAppBarMessage(ABM_QUERYPOS, &mut data);
                let free = data.rc;
                data.rc = if extent < 0 {
                    reserve(free, (h + extent - free.bottom).min(-1))
                } else {
                    reserve(free, (extent - free.top).max(1))
                };
                SHAppBarMessage(ABM_SETPOS, &mut data);
                let r = data.rc;
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                installed = Some((extent, w, h));
            }
        }
        match rx.recv_timeout(Duration::from_millis(150)) {
            Err(Disconnected) => break,
            Ok(0) => {
                if let Some(other) = &mut winrust {
                    other.reveal = Some(std::time::Instant::now());
                } else {
                    showing_tray = Some(std::time::Instant::now());
                    if !tray.is_null() {
                        ShowWindowAsync(tray, SW_SHOWNOACTIVATE);
                    }
                }
            }
            Ok(value) => extent = value,
            Err(Timeout) => {}
        }
    }
    SHAppBarMessage(ABM_REMOVE, &mut data);
    if temporary {
        data.lParam = original as isize;
        SHAppBarMessage(ABM_SETSTATE, &mut data);
    }
    if !owned.is_null() && owned == tray::explorer_tray() {
        ShowWindowAsync(owned, SW_SHOWNOACTIVATE);
    }
    for h in secondary {
        let mut class = [0u16; 64];
        let n = GetClassNameW(h, class.as_mut_ptr(), 64);
        if String::from_utf16_lossy(&class[..n as usize]) == "Shell_SecondaryTrayWnd" {
            ShowWindowAsync(h, SW_SHOWNOACTIVATE);
        }
    }
    drop(winrust);
    DestroyWindow(hwnd);
}
#[derive(Default)]
pub struct Replacement {
    child: Option<Child>,
    failed: bool,
    sent: i32,
}
impl Replacement {
    pub fn reveal(&mut self) {
        if let Some(input) = self.child.as_mut().and_then(|c| c.stdin.as_mut()) {
            let _ = input.write_all(&0i32.to_le_bytes());
        }
    }
    pub fn sync(&mut self, extent: i32) {
        if extent == 0 {
            self.sent = 0;
            self.failed = false;
            if let Some(mut child) = self.child.take() {
                drop(child.stdin.take());
                // Service synchronous WM_SETTINGCHANGE broadcasts during handoff.
                let start = std::time::Instant::now();
                while matches!(child.try_wait(), Ok(None))
                    && start.elapsed() < Duration::from_secs(2)
                {
                    unsafe {
                        let mut msg = zeroed();
                        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
            return;
        }
        if self.failed {
            return;
        }
        if let Some(child) = &mut self.child {
            if matches!(child.try_wait(), Ok(None)) {
                if self.sent != extent
                    && let Some(input) = child.stdin.as_mut()
                {
                    if input.write_all(&extent.to_le_bytes()).is_ok() {
                        self.sent = extent;
                    }
                }
                return;
            }
            self.failed = true;
        } else {
            let result = std::env::current_exe().and_then(|path| {
                Command::new(path)
                    .arg("--taskbar-guard")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            });
            if let Ok(child) = result {
                self.child = Some(child);
                self.sync(extent);
                return;
            }
            self.failed = true;
        }
        unsafe {
            MessageBoxW(null_mut(),wide("Prism could not start taskbar recovery. The Windows taskbar will stay available.").as_ptr(),wide("Prism").as_ptr(),MB_OK);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn restores_original_setting_unless_someone_else_changed_it() {
        let path = std::env::temp_dir().join(format!("prism-test-{}.txt", std::process::id()));
        let _file = std::fs::File::create_new(&path).unwrap();
        for changed in [false, true] {
            std::fs::write(&path, b"0").unwrap();
            let mut other = super::WinRust {
                path: path.clone(),
                original: b"0".to_vec(),
                written: b"0".to_vec(),
                reveal: None,
            };
            other.update();
            assert_eq!(std::fs::read(&path).unwrap(), b"1");
            other.reveal = Some(std::time::Instant::now());
            other.update();
            assert_eq!(std::fs::read(&path).unwrap(), b"0");
            other.reveal = None;
            other.update();
            if changed {
                std::fs::write(&path, b"2").unwrap();
            }
            drop(other);
            assert_eq!(
                std::fs::read(&path).unwrap(),
                if changed { b"2" } else { b"0" }
            );
        }
        drop(_file);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn reserve_only_the_dock_edge() {
        let screen = super::RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let top = super::reserve(screen, 50);
        let bottom = super::reserve(screen, -75);
        assert_eq!((top.top, top.bottom), (0, 50));
        assert_eq!((bottom.top, bottom.bottom), (1005, 1080));
    }
}
