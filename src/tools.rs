use super::*;
#[derive(Default)]
pub struct Usage {
    last: (u64, u64),
    pub values: (u32, u32),
}
impl Usage {
    pub unsafe fn read(&mut self) -> bool {
        let (mut idle, mut kernel, mut user) = (zeroed(), zeroed(), zeroed());
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..zeroed()
        };
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0
            || GlobalMemoryStatusEx(&mut memory) == 0
        {
            return false;
        }
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) + t.dwLowDateTime as u64;
        let total = ticks(kernel) + ticks(user);
        let free = ticks(idle);
        let dt = total.saturating_sub(self.last.0).max(1);
        let cpu = 100 - (free.saturating_sub(self.last.1).min(dt) * 100 / dt) as u32;
        self.last = (total, free);
        let new = (cpu, memory.dwMemoryLoad);
        let changed = new != self.values;
        self.values = new;
        changed
    }
}
pub unsafe fn topbar() -> HWND {
    FindWindowW(wide("topbar").as_ptr(), null())
}
pub unsafe fn chord(keys: &[u16]) {
    for &k in keys {
        keybd_event(k as u8, 0, 0, 0)
    }
    for &k in keys.iter().rev() {
        keybd_event(k as u8, 0, KEYEVENTF_KEYUP, 0)
    }
}
pub const ACTIONS: [(&str, &str); 24] = [
    ("Wi-Fi", "\u{e701}"),
    ("Bluetooth", "\u{e702}"),
    ("VPN", "\u{e705}"),
    ("Display", "\u{e7f4}"),
    ("Volume down", "\u{e993}"),
    ("Mute", "\u{e74f}"),
    ("Volume up", "\u{e995}"),
    ("Mixer", "\u{e9e9}"),
    ("Previous", "\u{e892}"),
    ("Play / pause", "\u{e768}"),
    ("Next", "\u{e893}"),
    ("Audio output", "\u{e767}"),
    ("Task View", "\u{e7c4}"),
    ("Clipboard", "\u{e77f}"),
    ("Screenshot", "\u{e722}"),
    ("Recording", "\u{e714}"),
    ("Notifications", "\u{ea8f}"),
    ("Language", "\u{e774}"),
    ("Emoji", "\u{e76e}"),
    ("Recycle Bin", "\u{e74d}"),
    ("Task Manager", "\u{e9d9}"),
    ("Keyboard", "\u{e765}"),
    ("Windows", "\u{e713}"),
    ("Power menu", "\u{e7e8}"),
];
// Prism's own panels open from the bar, wherever they were asked for.
unsafe fn ask_bar(message: u32) {
    let name: Vec<u16> = "PrismGlassTaskbar\0".encode_utf16().collect();
    let bar = FindWindowW(name.as_ptr(), std::ptr::null());
    if !bar.is_null() {
        PostMessageW(bar, message, 0, 0);
    }
}
pub unsafe fn action(id: usize) {
    match id {
        0 => launch("ms-settings:network-wifi"),
        1 => launch("ms-settings:bluetooth"),
        2 => launch("ms-settings:network-vpn"),
        3 => launch("ms-settings:display"),
        4 => chord(&[VK_VOLUME_DOWN]),
        5 => chord(&[VK_VOLUME_MUTE]),
        6 => chord(&[VK_VOLUME_UP]),
        7 => launch("ms-settings:apps-volume"),
        8 => chord(&[VK_MEDIA_PREV_TRACK]),
        9 => chord(&[VK_MEDIA_PLAY_PAUSE]),
        10 => chord(&[VK_MEDIA_NEXT_TRACK]),
        11 => launch("ms-settings:sound"),
        12 => chord(&[VK_LWIN, VK_TAB]),
        13 => ask_bar(crate::OPEN_CLIPBOARD),
        14 => chord(&[VK_LWIN, VK_SHIFT, VK_S]),
        15 => chord(&[VK_LWIN, VK_SHIFT, VK_R]),
        16 => ask_bar(crate::OPEN_NOTICES),
        17 => chord(&[VK_LWIN, VK_SPACE]),
        18 => chord(&[VK_LWIN, VK_OEM_PERIOD]),
        19 => launch("shell:RecycleBinFolder"),
        20 => chord(&[VK_CONTROL, VK_SHIFT, VK_ESCAPE]),
        21 => launch("osk.exe"),
        22 => shortcut(b'I'),
        23 => shortcut(b'X'),
        _ => {}
    }
}
pub unsafe fn window_command(id: usize, app: &App) {
    match id {
        31 if !app.path.is_empty() => open_pin(&app.path),
        32 => {
            ShowWindowAsync(app.hwnd, SW_MINIMIZE);
        }
        33 => {
            ShowWindowAsync(app.hwnd, SW_RESTORE);
            SetForegroundWindow(app.hwnd);
        }
        34 => {
            ShowWindowAsync(app.hwnd, SW_MAXIMIZE);
            SetForegroundWindow(app.hwnd);
        }
        35 => {
            PostMessageW(app.hwnd, WM_CLOSE, 0, 0);
        }
        _ => {}
    }
}

// Only pin dropped program shortcuts. Dropping a file never executes it.
pub unsafe fn drop_files(drop: HDROP, s: &mut Settings) {
    let mut changed = false;
    for i in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
        let n = DragQueryFileW(drop, i, null_mut(), 0);
        let mut path = vec![0; n as usize + 1];
        DragQueryFileW(drop, i, path.as_mut_ptr(), n + 1);
        let path = String::from_utf16_lossy(&path[..n as usize]);
        let lower = path.to_ascii_lowercase();
        if (lower.ends_with(".exe") || lower.ends_with(".lnk"))
            && !s.pins.iter().any(|p| p.eq_ignore_ascii_case(&path))
        {
            s.pins.push(path);
            changed = true;
        }
    }
    DragFinish(drop);
    if changed {
        let _ = s.save();
    }
}
