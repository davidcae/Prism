// Also the volume keys, which are handed to Prism's own pop-up.
// A tap of the Windows key opens Prism Start in place of the Windows Start menu.
// Combinations such as Win+E are left to Windows. The hook only notes whether
// another key was pressed while Windows was held; it records nothing.
use super::*;
use paint::volume_popup;
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);
static VOLUME: AtomicBool = AtomicBool::new(false);
// An unassigned key. Windows opens Start only when nothing else was pressed
// between the Windows key going down and coming up, so tapping this stops it.
const MASK: u16 = 0xE8;
// Marks the input sent here so the hook ignores it.
const OURS: usize = 0x5052_534d;

#[derive(Debug, PartialEq)]
enum Step {
    Pass,
    Mask,
    Open,
}
#[derive(Default)]
struct Tap(Option<u16>);
impl Tap {
    // `repeat` is true when the key was already down, and `modified` when
    // Ctrl, Shift, Alt or the other Windows key is held.
    fn key(&mut self, key: u16, down: bool, repeat: bool, modified: bool) -> Step {
        if key != VK_LWIN && key != VK_RWIN {
            if down {
                self.0 = None;
            }
            Step::Pass
        } else if !down {
            if self.0.take() == Some(key) {
                Step::Open
            } else {
                Step::Pass
            }
        } else if repeat {
            Step::Pass
        } else {
            self.0 = (!modified).then_some(key);
            if modified { Step::Pass } else { Step::Mask }
        }
    }
}

thread_local! {static TAP:std::cell::RefCell<Tap>=std::cell::RefCell::new(Tap::default());}

pub fn enable(on: bool) {
    ENABLED.store(on, Ordering::Release);
}
pub fn enable_volume(on: bool) {
    VOLUME.store(on, Ordering::Release);
}
fn volume_key(key: u16) -> Option<volume_popup::Key> {
    match key {
        VK_VOLUME_DOWN => Some(volume_popup::Key::Down),
        VK_VOLUME_UP => Some(volume_popup::Key::Up),
        VK_VOLUME_MUTE => Some(volume_popup::Key::Mute),
        _ => None,
    }
}
// Volume keys that were taken on the way down, so their release is taken too.
// A held mute key counts once.
thread_local! {static TAKEN:std::cell::Cell<u8>=const{std::cell::Cell::new(0)};}
fn take_volume(key: volume_popup::Key, down: bool) -> bool {
    let bit = 1 << key as u8;
    let held = TAKEN.get() & bit != 0;
    if !down {
        TAKEN.set(TAKEN.get() & !bit);
        return held;
    }
    if !VOLUME.load(Ordering::Acquire) {
        return false;
    }
    let taken = (held && key == volume_popup::Key::Mute) || volume_popup::press(key);
    if taken {
        TAKEN.set(TAKEN.get() | bit);
    }
    taken
}
// The hook gets its own thread so a busy bar never delays typing.
pub fn start() {
    std::thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), GetModuleHandleW(null()), 0);
        if hook.is_null() {
            return;
        }
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {}
        UnhookWindowsHookEx(hook);
    });
}
unsafe fn held(key: u16) -> bool {
    GetAsyncKeyState(key as i32) < 0
}
unsafe extern "system" fn proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = *(l as *const KBDLLHOOKSTRUCT);
        if let Some(key) = volume_key(event.vkCode as u16) {
            let down = w as u32 == WM_KEYDOWN || w as u32 == WM_SYSKEYDOWN;
            if take_volume(key, down) {
                return 1;
            }
        }
    }
    if code == HC_ACTION as i32 && ENABLED.load(Ordering::Acquire) {
        let event = *(l as *const KBDLLHOOKSTRUCT);
        if event.dwExtraInfo != OURS {
            let key = event.vkCode as u16;
            let down = w as u32 == WM_KEYDOWN || w as u32 == WM_SYSKEYDOWN;
            // The async key state still shows how things were before this event.
            let other = if key == VK_LWIN { VK_RWIN } else { VK_LWIN };
            let modified = [VK_CONTROL, VK_SHIFT, VK_MENU, other]
                .into_iter()
                .any(|k| held(k));
            let step = TAP.with_borrow_mut(|tap| tap.key(key, down, held(key), modified));
            match step {
                Step::Mask => mask(),
                Step::Open => {
                    // Sending input also lets Prism take the foreground.
                    mask();
                    open();
                }
                Step::Pass => {}
            }
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}
unsafe fn mask() {
    let input = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: MASK,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OURS,
            },
        },
    };
    let inputs = [input(0), input(KEYEVENTF_KEYUP)];
    SendInput(2, inputs.as_ptr(), size_of::<INPUT>() as i32);
}
// Open Start on the bar of the display the pointer is on.
unsafe fn open() {
    let mut p = zeroed();
    GetCursorPos(&mut p);
    let current = MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY);
    let mut bar = null_mut();
    loop {
        bar = FindWindowExW(
            null_mut(),
            bar,
            wide("PrismSecondaryTaskbar").as_ptr(),
            null(),
        );
        if bar.is_null() || MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST) == current {
            break;
        }
    }
    if bar.is_null() {
        bar = FindWindowW(wide("PrismGlassTaskbar").as_ptr(), null());
    }
    if !bar.is_null() {
        PostMessageW(bar, OPEN_START, 0, 0);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn run(keys: &[(u16, bool)]) -> usize {
        let mut tap = Tap::default();
        let mut down: Vec<u16> = vec![];
        let mut opened = 0;
        for &(key, pressed) in keys {
            let modified = down.iter().any(|&k| {
                k != key && [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].contains(&k)
            });
            if tap.key(key, pressed, down.contains(&key), modified) == Step::Open {
                opened += 1;
            }
            down.retain(|&k| k != key);
            if pressed {
                down.push(key);
            }
        }
        opened
    }
    #[test]
    fn a_tap_opens_start_once() {
        assert_eq!(run(&[(VK_LWIN, true), (VK_LWIN, false)]), 1);
        assert_eq!(
            run(&[(VK_RWIN, true), (VK_RWIN, true), (VK_RWIN, false)]),
            1
        );
    }
    #[test]
    fn combinations_are_left_to_windows() {
        let e = b'E' as u16;
        for keys in [
            [(VK_LWIN, true), (e, true), (e, false), (VK_LWIN, false)],
            [(VK_LWIN, true), (e, true), (VK_LWIN, false), (e, false)],
            [
                (VK_CONTROL, true),
                (VK_LWIN, true),
                (VK_LWIN, false),
                (VK_CONTROL, false),
            ],
            [
                (VK_LWIN, true),
                (VK_SHIFT, true),
                (VK_SHIFT, false),
                (VK_LWIN, false),
            ],
            [
                (VK_LWIN, true),
                (VK_RWIN, true),
                (VK_RWIN, false),
                (VK_LWIN, false),
            ],
        ] {
            assert_eq!(run(&keys), 0, "{keys:?}");
        }
    }
    #[test]
    fn a_missed_release_does_not_break_the_next_tap() {
        // Win+L locks the screen, so the release is never seen.
        let mut tap = Tap::default();
        tap.key(VK_LWIN, true, false, false);
        tap.key(b'L' as u16, true, false, false);
        assert_eq!(tap.key(VK_LWIN, true, false, false), Step::Mask);
        assert_eq!(tap.key(VK_LWIN, false, true, false), Step::Open);
    }
}
