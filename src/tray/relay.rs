// Hears from the apps' tray icons. Apps send them to the first window of class
// Shell_TrayWnd, so this puts one in front of Explorer's, notes each icon and
// passes every message on unchanged, leaving Windows' own tray up to date.
use super::*;
use crate::paint::Image;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;

// Posted to the owner when the icons change.
pub const CHANGED: u32 = WM_APP + 42;
// The side of a kept icon picture, in pixels.
const PICTURE: i32 = 32;

static ICONS: Mutex<Vec<Icon>> = Mutex::new(Vec::new());
static RUNNING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static OWNER: AtomicIsize = AtomicIsize::new(0);
static THREAD: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
// Where apps are told their icon is, so their popups open beside it.
static ANCHOR: Mutex<[i32; 4]> = Mutex::new([0; 4]);

#[derive(Clone, Default)]
pub struct Icon {
    pub window: u32,
    pub id: u32,
    pub guid: [u8; 16],
    pub callback: u32,
    pub version: u32,
    pub tip: String,
    pub hidden: bool,
    pub image: Option<Image>,
}

// One Shell_NotifyIcon call, as it arrives.
#[derive(Default)]
struct Message {
    what: u32,
    window: u32,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: String,
    state: u32,
    mask: u32,
    version: u32,
    guid: [u8; 16],
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn text(data: &[u8], at: usize, units: usize) -> String {
    let wide: Vec<u16> = data
        .get(at..)
        .unwrap_or_default()
        .chunks_exact(2)
        .take(units)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&wide)
}

// A signature and the kind of call, then NOTIFYICONDATA with 32-bit handles.
fn parse(data: &[u8]) -> Option<Message> {
    let mut m = Message {
        what: number(data, 4)?,
        window: number(data, 12)?,
        id: number(data, 16)?,
        flags: number(data, 20)?,
        ..Default::default()
    };
    // Older programs send a shorter structure.
    m.callback = number(data, 24).unwrap_or(0);
    m.icon = number(data, 28).unwrap_or(0);
    m.tip = text(data, 32, 128);
    m.state = number(data, 288).unwrap_or(0);
    m.mask = number(data, 292).unwrap_or(0);
    m.version = number(data, 808).unwrap_or(0);
    if let Some(guid) = data.get(944..960) {
        m.guid.copy_from_slice(guid);
    }
    Some(m)
}

// Takes one call into the list. Returns whether anything shown changed.
fn apply(
    icons: &mut Vec<Icon>,
    m: &Message,
    accepted: bool,
    picture: impl FnOnce(u32) -> Option<Image>,
) -> bool {
    let by_guid = m.flags & NIF_GUID != 0 && m.guid != [0; 16];
    let at = icons.iter().position(|i| {
        if by_guid {
            i.guid == m.guid
        } else {
            i.window == m.window && i.id == m.id
        }
    });
    match m.what {
        NIM_DELETE => at.map(|a| icons.remove(a)).is_some(),
        NIM_SETVERSION => at.map(|a| icons[a].version = m.version).is_some(),
        NIM_ADD | NIM_MODIFY => {
            // A change to an icon Explorer doesn't know must not bring back one
            // that was deleted.
            if at.is_none() && !accepted {
                return false;
            }
            let a = at.unwrap_or_else(|| {
                icons.push(Icon::default());
                icons.len() - 1
            });
            let icon = &mut icons[a];
            // Calls naming an icon by GUID may leave the window out.
            if m.window != 0 {
                (icon.window, icon.id) = (m.window, m.id);
            }
            if by_guid {
                icon.guid = m.guid;
            }
            if m.flags & NIF_MESSAGE != 0 {
                icon.callback = m.callback;
            }
            if m.flags & NIF_ICON != 0 {
                icon.image = picture(m.icon);
            }
            if m.flags & NIF_TIP != 0 {
                icon.tip.clone_from(&m.tip);
            }
            if m.flags & NIF_STATE != 0 && m.mask & NIS_HIDDEN != 0 {
                icon.hidden = m.state & NIS_HIDDEN != 0;
            }
            true
        }
        _ => false,
    }
}

// Handles cross processes as 32 bits and widen with their sign.
fn handle(value: u32) -> HWND {
    value as i32 as isize as HWND
}

pub fn icons() -> Vec<Icon> {
    ICONS.lock().map(|i| i.clone()).unwrap_or_default()
}

pub fn running() -> bool {
    WINDOW.load(Ordering::Acquire) != 0
}

pub fn anchor(r: [i32; 4]) {
    if let Ok(mut a) = ANCHOR.lock() {
        *a = r;
    }
}

unsafe fn changed() {
    let owner = OWNER.load(Ordering::Acquire) as HWND;
    if !owner.is_null() {
        PostMessageW(owner, CHANGED, 0, 0);
    }
}

unsafe fn forward(msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let explorer = explorer_tray();
    if explorer.is_null() {
        return 0;
    }
    let mut result = 0;
    SendMessageTimeoutW(explorer, msg, w, l, SMTO_ABORTIFHUNG, 4000, &mut result);
    result as LRESULT
}

unsafe fn notify_icon(w: WPARAM, l: LPARAM, data: &[u8]) -> LRESULT {
    let message = parse(data);
    let mut result = forward(WM_COPYDATA, w, l);
    let Some(m) = message else { return result };
    // Explorer still holds icons added before this started and refuses to add
    // them twice, which the program would take for a failure.
    if result == 0 && m.what == NIM_ADD {
        let mut again = data.to_vec();
        again[4..8].copy_from_slice(&NIM_MODIFY.to_le_bytes());
        let copy = COPYDATASTRUCT {
            dwData: 1,
            cbData: again.len() as u32,
            lpData: again.as_mut_ptr().cast(),
        };
        result = forward(WM_COPYDATA, w, (&raw const copy) as LPARAM);
    }
    let shows = ICONS.lock().is_ok_and(|mut icons| {
        apply(&mut icons, &m, result != 0, |icon| {
            crate::paint::icon_image(handle(icon) as HICON, PICTURE)
        })
    });
    if shows {
        changed();
    }
    result
}

// An appbar asking about a rectangle leaves it in memory shared with the process
// that owns the taskbar window, which is this one. Explorer cannot open that, so
// it gets a copy of its own and the answer is brought back.
unsafe fn appbar(w: WPARAM, l: LPARAM, data: &[u8]) -> LRESULT {
    // APPBARDATA with 32-bit handles, the message, then the shared memory.
    let size = number(data, 0).unwrap_or(0);
    let shared = data
        .get(48..56)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u64::from_le_bytes);
    if data.len() < 64 || shared == 0 || !(32..=64).contains(&size) {
        return forward(WM_COPYDATA, w, l);
    }
    let mine = SHLockShared(shared as usize as _, GetCurrentProcessId());
    if mine.is_null() {
        return forward(WM_COPYDATA, w, l);
    }
    let mut process = 0;
    GetWindowThreadProcessId(explorer_tray(), &mut process);
    let theirs = SHAllocShared(mine, size, process);
    if theirs.is_null() {
        SHUnlockShared(mine);
        return forward(WM_COPYDATA, w, l);
    }
    let mut again = data.to_vec();
    again[48..56].copy_from_slice(&(theirs as usize as u64).to_le_bytes());
    let copy = COPYDATASTRUCT {
        dwData: 0,
        cbData: again.len() as u32,
        lpData: again.as_mut_ptr().cast(),
    };
    let result = forward(WM_COPYDATA, w, (&raw const copy) as LPARAM);
    let answer = SHLockShared(theirs, process);
    if !answer.is_null() {
        std::ptr::copy_nonoverlapping(answer.cast::<u8>(), mine.cast::<u8>(), size as usize);
        SHUnlockShared(answer);
    }
    SHFreeShared(theirs, process);
    SHUnlockShared(mine);
    result
}

// Shell_NotifyIconGetRect asks for one corner, then the other.
unsafe fn icon_place(data: &[u8]) -> Option<LRESULT> {
    let which = number(data, 4)?;
    let (window, id) = (number(data, 16)?, number(data, 20)?);
    let known = ICONS
        .lock()
        .is_ok_and(|i| i.iter().any(|i| i.window == window && i.id == id));
    let r = *ANCHOR.lock().ok()?;
    if !known || r == [0; 4] {
        return None;
    }
    let pair = |x: i32, y: i32| ((x as u16 as u32) | ((y as u16 as u32) << 16)) as i32 as LRESULT;
    match which {
        1 => Some(pair(r[0], r[1])),
        // Windows adds this answer to the first one.
        2 => Some(pair(r[2], r[3])),
        _ => None,
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // Marked before anything can find it, so Prism never takes it for
        // Explorer's taskbar.
        WM_NCCREATE => {
            SetPropW(hwnd, wide(RELAY_MARK).as_ptr(), 1 as _);
            DefWindowProcW(hwnd, msg, w, l)
        }
        WM_COPYDATA if l != 0 => {
            let copy = &*(l as *const COPYDATASTRUCT);
            let data = if copy.lpData.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(copy.lpData.cast::<u8>(), copy.cbData as usize)
            };
            match copy.dwData {
                0 => appbar(w, l, data),
                1 => notify_icon(w, l, data),
                3 => icon_place(data).unwrap_or_else(|| forward(msg, w, l)),
                _ => forward(msg, w, l),
            }
        }
        WM_COMMAND | WM_ACTIVATEAPP => forward(msg, w, l),
        // Explorer asks for this one to be posted.
        m if m == WM_USER + 372 => {
            PostMessageW(explorer_tray(), msg, w, l);
            0
        }
        m if m >= WM_USER && m != created() => forward(msg, w, l),
        WM_DESTROY => {
            RemovePropW(hwnd, wide(RELAY_MARK).as_ptr());
            RemovePropW(hwnd, wide("TaskbandHWND").as_ptr());
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn created() -> u32 {
    RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())
}

// Stays in front of Explorer's taskbar and carries what others look up on it.
unsafe fn keep_up(hwnd: HWND, explorer: HWND) {
    let task = wide("TaskbandHWND");
    let value = GetPropW(explorer, task.as_ptr());
    if !value.is_null() && GetPropW(hwnd, task.as_ptr()) != value {
        SetPropW(hwnd, task.as_ptr(), value);
    }
    let mut r = RECT::default();
    let mut own = RECT::default();
    GetWindowRect(explorer, &mut r);
    GetWindowRect(hwnd, &mut own);
    let moved = (r.left, r.top, r.right, r.bottom) != (own.left, own.top, own.right, own.bottom);
    if moved || FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) != hwnd {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        );
    }
    let gone = ICONS.lock().is_ok_and(|mut icons| {
        let before = icons.len();
        icons.retain(|i| IsWindow(handle(i.window)) != 0);
        icons.len() != before
    });
    if gone {
        changed();
    }
}

unsafe fn run() {
    let class = wide("Shell_TrayWnd");
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let mut hwnd: HWND = null_mut();
    let mut checked = Instant::now();
    while RUNNING.load(Ordering::Acquire) {
        let explorer = explorer_tray();
        if explorer.is_null() {
            // Explorer will not build its taskbar while another one exists.
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
                hwnd = null_mut();
                WINDOW.store(0, Ordering::Release);
            }
        } else if hwnd.is_null() {
            hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if !hwnd.is_null() {
                keep_up(hwnd, explorer);
                WINDOW.store(hwnd as isize, Ordering::Release);
                // Programs add their icons again when they hear this.
                SendNotifyMessageW(HWND_BROADCAST, created(), 0, 0);
            }
        } else if checked.elapsed() >= Duration::from_millis(100) {
            checked = Instant::now();
            keep_up(hwnd, explorer);
        }
        MsgWaitForMultipleObjects(0, null(), 0, 100, QS_ALLINPUT);
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
    }
    if !hwnd.is_null() {
        DestroyWindow(hwnd);
        WINDOW.store(0, Ordering::Release);
    }
}

pub fn start(owner: HWND) {
    OWNER.store(owner as isize, Ordering::Release);
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Ok(mut thread) = THREAD.lock() {
        *thread = Some(std::thread::spawn(|| unsafe { run() }));
    }
}

// Waits for the window to go, so the taskbar is Explorer's alone afterwards.
pub fn stop() {
    if !RUNNING.swap(false, Ordering::AcqRel) {
        return;
    }
    let thread = THREAD.lock().ok().and_then(|mut t| t.take());
    if let Some(thread) = thread {
        // Messages sent to this thread are still answered while it waits.
        while !thread.is_finished() {
            unsafe {
                let mut msg: MSG = zeroed();
                PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = thread.join();
    }
    // Icons can go unheard while this is off; they are added again on starting.
    if let Ok(mut icons) = ICONS.lock() {
        icons.clear();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    Hover,
    Left,
    Double,
    Right,
    Middle,
}

// What an icon's owner is told for a press, oldest convention first.
fn events(press: Press, version: u32) -> Vec<u32> {
    let modern = version >= 3;
    let mut out = match press {
        Press::Hover => vec![WM_MOUSEMOVE],
        Press::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        Press::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Press::Right => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
        Press::Middle => vec![WM_MBUTTONDOWN, WM_MBUTTONUP],
    };
    match press {
        Press::Left if modern => out.push(NIN_SELECT),
        Press::Right if modern => out.push(WM_CONTEXTMENU),
        _ => {}
    }
    out
}

fn pack(version: u32, id: u32, event: u32, at: POINT) -> (WPARAM, LPARAM) {
    let pair = |low: u32, high: u32| (low & 0xffff) | (high << 16);
    if version >= 4 {
        (
            pair(at.x as u32, at.y as u32) as WPARAM,
            pair(event, id) as i32 as LPARAM,
        )
    } else {
        (id as WPARAM, event as LPARAM)
    }
}

pub unsafe fn press(icon: &Icon, press: Press, at: POINT) {
    let window = handle(icon.window);
    if icon.callback == 0 || IsWindow(window) == 0 {
        return;
    }
    if press != Press::Hover {
        let mut process = 0;
        GetWindowThreadProcessId(window, &mut process);
        AllowSetForegroundWindow(process);
    }
    for event in events(press, icon.version) {
        let (w, l) = pack(icon.version, icon.id, event, at);
        SendNotifyMessageW(window, icon.callback, w, l);
    }
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
