use super::*;
pub mod relay;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::{
    Foundation::HWND as Handle,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, TreeScope_Descendants,
        UIA_InvokePatternId,
    },
};
pub const UNAVAILABLE: u32 = WM_APP + 41;
static BUSY: AtomicBool = AtomicBool::new(false);

// Marks the window Prism puts in front of the taskbar to hear from tray icons.
pub const RELAY_MARK: &str = "PrismTrayRelay";

// Explorer's own taskbar window. The relay has the same class and sits above
// it, so a plain FindWindow would find that instead.
pub unsafe fn explorer_tray() -> HWND {
    let (class, mark) = (wide("Shell_TrayWnd"), wide(RELAY_MARK));
    let mut h = null_mut();
    loop {
        h = FindWindowExW(null_mut(), h, class.as_ptr(), null());
        if h.is_null() || GetPropW(h, mark.as_ptr()).is_null() {
            return h;
        }
    }
}

unsafe fn popup() -> HWND {
    for class in [
        "TopLevelWindowForOverflowXamlIsland",
        "NotifyIconOverflowWindow",
    ] {
        let h = FindWindowW(wide(class).as_ptr(), null());
        if !h.is_null() && IsWindowVisible(h) != 0 {
            return h;
        }
    }
    null_mut()
}

fn chevron(label: &str) -> bool {
    matches!(
        label.trim().to_lowercase().as_str(),
        "show hidden icons"
            | "hide hidden icons"
            | "show hidden icons hide"
            | "afficher les icônes cachées"
            | "ausgeblendete symbole einblenden"
            | "mostrar iconos ocultos"
            | "mostrar ícones ocultos"
            | "mostra icone nascoste"
            | "afișați pictogramele ascunse"
            | "显示隐藏的图标"
            | "隠れているインジケーターを表示します"
    )
}
unsafe fn invoke() -> windows::core::Result<bool> {
    let bar = explorer_tray();
    if bar.is_null() {
        return Ok(false);
    }
    // Explorer hides the shell root from UIA in replacement mode. Its XAML
    // bridge still exposes the actual button, even when marked offscreen.
    let automation: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
    for (class, modern) in [
        ("Windows.UI.Composition.DesktopWindowContentBridge", true),
        ("TrayNotifyWnd", false),
    ] {
        let mut child = null_mut();
        loop {
            child = FindWindowExW(bar, child, wide(class).as_ptr(), null());
            if child.is_null() {
                break;
            }
            let root = automation.ElementFromHandle(Handle(child))?;
            let all = root.FindAll(TreeScope_Descendants, &automation.CreateTrueCondition()?)?;
            for i in 0..all.Length()? {
                let Ok(e) = all.GetElement(i) else { continue };
                let Ok(kind) = e.CurrentClassName() else {
                    continue;
                };
                if kind.to_string()
                    != if modern {
                        "SystemTray.NormalButton"
                    } else {
                        "Button"
                    }
                {
                    continue;
                }
                if e.CurrentName().is_ok_and(|n| chevron(&n.to_string())) {
                    let action: IUIAutomationInvokePattern =
                        e.GetCurrentPatternAs(UIA_InvokePatternId)?;
                    action.Invoke()?;
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

pub unsafe fn toggle(hwnd: HWND, l: &Layout, top: bool) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let screen = screens::bounds();
    let owner = hwnd as usize;
    let x = l.x
        + l.buttons
            .iter()
            .find(|b| b.0 == Tray)
            .map_or(l.w - 80, |b| b.1 + b.2 / 2);
    let y = if top { l.y + l.h + 8 } else { l.y - 8 };
    std::thread::spawn(move || {
        let was_open = !popup().is_null();
        let mut success = false;
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() {
            let invoked = invoke().unwrap_or(false);
            CoUninitialize();
            if invoked {
                for _ in 0..20 {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    let h = popup();
                    if h.is_null() != was_open {
                        continue;
                    }
                    success = true;
                    if !h.is_null() {
                        let mut r = RECT::default();
                        if GetWindowRect(h, &mut r) != 0 {
                            let w = r.right - r.left;
                            let left =
                                (x - w / 2).clamp(screen.left, (screen.right - w).max(screen.left));
                            SetWindowPos(
                                h,
                                null_mut(),
                                left,
                                if top { y } else { y - (r.bottom - r.top) },
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                            );
                        }
                    }
                    break;
                }
            }
        }
        BUSY.store(false, Ordering::Release);
        if !success {
            PostMessageW(owner as HWND, UNAVAILABLE, 0, 0);
        }
    });
}
// The button's place on screen, which apps are also told their icon is at.
pub fn button(l: &Layout) -> [i32; 4] {
    let (x, w) = l
        .buttons
        .iter()
        .find(|b| b.0 == Tray)
        .map_or((l.w - 80, 40), |b| (b.1, b.2));
    [l.x + x, l.y, w, l.h]
}

// Prism's panel of icons. Without the relay there is nothing to list, so
// Windows' own panel opens instead.
pub unsafe fn open(hwnd: HWND, l: &Layout, s: &Settings, fonts: &paint::Fonts) {
    if !relay::running() {
        toggle(hwnd, l, s.top);
        return;
    }
    let r = button(l);
    let at = POINT {
        x: r[0] + r[2] / 2,
        y: if s.top { l.y + l.h + 8 } else { l.y - 8 },
    };
    if paint::tray_panel::track(hwnd, at, s, fonts) == paint::tray_panel::Outcome::Windows {
        toggle(hwnd, l, s.top);
    }
    relay::anchor(r);
}

pub unsafe fn fallback(hwnd: HWND, s: &Settings, fonts: &paint::Fonts) -> usize {
    let mut p = POINT::default();
    GetCursorPos(&mut p);
    let m = CreatePopupMenu();
    AppendMenuW(m, MF_GRAYED, 0, wide("Hidden icons unavailable").as_ptr());
    action(m, 1, "Show Windows taskbar briefly", '\u{e8a7}');
    action(m, 2, "Taskbar settings", '\u{e713}');
    SetForegroundWindow(hwnd);
    let id = paint::menu::track(m, hwnd, p, s, fonts);
    DestroyMenu(m);
    id
}
#[test]
fn matches_only_the_overflow_control() {
    assert!(chevron("Show Hidden Icons"));
    assert!(chevron("Show Hidden Icons Hide"));
    assert!(!chevron("Hidden Icons Manager"));
    assert!(!chevron("Windows Security"));
}
