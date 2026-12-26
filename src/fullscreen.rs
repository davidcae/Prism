// Deciding whether a window fills a screen, so that its bar should get out of
// the way.
use super::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};

// The desktop and Windows' own overlays fill a screen without being an app.
const IGNORED: [&str; 6] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "XamlExplorerHostIslandWindow",
    "Windows.UI.Core.CoreWindow",
    "ForegroundStaging",
];

// A window covering the screen is full screen unless it is merely maximized.
// Some games and video players stay "maximized" while full screen, without a
// title bar. That only means full screen while the bar reserves its own space:
// otherwise any maximized window covers the whole screen.
fn fills(window: RECT, screen: RECT, zoomed: bool, titled: bool, reserved: bool) -> bool {
    let covers = window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom;
    covers && (!zoomed || (!titled && reserved))
}

pub unsafe fn full_screen(window: HWND, screen: RECT, reserved: bool) -> bool {
    if window.is_null()
        || window == GetShellWindow()
        || IsWindowVisible(window) == 0
        || IsIconic(window) != 0
    {
        return false;
    }
    let mut cloaked = 0u32;
    DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
    let mut name = [0u16; 64];
    let length = GetClassNameW(window, name.as_mut_ptr(), 64).max(0) as usize;
    if cloaked != 0 || IGNORED.contains(&String::from_utf16_lossy(&name[..length]).as_str()) {
        return false;
    }
    let mut bounds: RECT = zeroed();
    let titled = GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
    GetWindowRect(window, &mut bounds) != 0
        && fills(bounds, screen, IsZoomed(window) != 0, titled, reserved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_screen_is_told_from_maximized() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let screen = rect(0, 0, 1920, 1080);
        assert!(fills(screen, screen, false, false, true));
        // Still marked maximized, but with no title bar.
        assert!(fills(screen, screen, true, false, true));
        // An ordinary maximized window when nothing is reserved for the bar.
        assert!(!fills(rect(-8, -8, 1928, 1088), screen, true, true, false));
        assert!(!fills(rect(-8, -8, 1928, 1088), screen, true, false, false));
        // And one that stops below the bar.
        assert!(!fills(rect(-8, 24, 1928, 1088), screen, true, false, true));
    }
}
