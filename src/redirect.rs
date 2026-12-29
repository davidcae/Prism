// "Show in folder" and the Recycle Bin start Explorer itself, which no folder
// setting can catch, so the bar reopens those windows in Prism Files. Only
// while Prism Files is the chosen folder opener (folder-handler.ps1).
// shortcut: Explorer's window shows for a moment first, and a folder Explorer
// adds as a tab to a window already open stays there.
use std::{
    cell::RefCell,
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Once,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use windows::{
    Win32::{
        System::{Com::*, Ole::OleInitialize, Variant::VARIANT},
        UI::Shell::*,
    },
    core::Interface,
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::{Registry::*, SystemInformation::GetTickCount64, Threading::GetCurrentThreadId},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

// Until this tick the next Explorer window was asked for by name, and stays.
static ALLOWED: AtomicU64 = AtomicU64::new(0);

pub fn let_one_through() {
    ALLOWED.store(unsafe { GetTickCount64() } + 5000, Ordering::Release);
}

// What Prism Files should open for Explorer's folder; None leaves Explorer be.
// An empty path is Prism Files' own starting place.
fn target(folder: &str, selected: Option<&str>, is_dir: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let name = match folder.to_ascii_uppercase().as_str() {
        "::{645FF040-5081-101B-9F08-00AA002F954E}" => "Recycle Bin",
        "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}" => "This PC",
        "::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}" => "Network",
        // Home, under either of its names.
        "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}" | "::{679F85CB-0220-4080-B29B-5540CC05AAB6}" => {
            ""
        }
        _ if is_dir(Path::new(folder)) => {
            // A highlighted file is passed on so it stays highlighted.
            return Some(selected.filter(|s| !s.is_empty()).unwrap_or(folder).into());
        }
        // Control Panel, phones, zip files and libraries.
        _ => return None,
    };
    Some(name.into())
}

unsafe fn is_explorer(h: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = GetClassNameW(h, class.as_mut_ptr(), 32).max(0) as usize;
    String::from_utf16_lossy(&class[..n]) == "CabinetWClass"
}

unsafe fn chosen() -> bool {
    let key: Vec<u16> = "Software\\Classes\\Directory\\shell\\open\\command\0"
        .encode_utf16()
        .collect();
    let mut value = [0u16; 600];
    let mut bytes = size_of_val(&value) as u32;
    let read = RegGetValueW(
        HKEY_CURRENT_USER,
        key.as_ptr(),
        std::ptr::null(),
        RRF_RT_REG_SZ,
        std::ptr::null_mut(),
        value.as_mut_ptr().cast(),
        &mut bytes,
    ) == 0;
    read && String::from_utf16_lossy(&value[..bytes as usize / 2]).contains("prism.exe\" --files")
}

// The window's folder and first highlighted item, once Explorer can tell.
unsafe fn read(h: HWND) -> windows::core::Result<Option<(IWebBrowser2, String, Option<String>)>> {
    let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
    for i in 0..windows.Count()? {
        let Ok(item) = windows.Item(&VARIANT::from(i)) else {
            continue;
        };
        let browser: IWebBrowser2 = item.cast()?;
        if browser.HWND()?.0 as usize != h as usize {
            continue;
        }
        // The highlight is set a moment after the window appears.
        std::thread::sleep(Duration::from_millis(250));
        let view: IShellFolderViewDual = browser.Document()?.cast()?;
        let folder: Folder2 = view.Folder()?.cast()?;
        let path = folder.Self_()?.Path()?.to_string();
        let selected = view
            .SelectedItems()
            .and_then(|s| s.Item(&VARIANT::from(0)))
            .and_then(|s| s.Path())
            .ok()
            .map(|p| p.to_string());
        return Ok(Some((browser, path, selected)));
    }
    Ok(None)
}

unsafe fn take_over(h: HWND) {
    if GetTickCount64() < ALLOWED.swap(0, Ordering::AcqRel) || !chosen() {
        return;
    }
    for _ in 0..20 {
        if let Ok(Some((browser, folder, selected))) = read(h) {
            if let Some(open) = target(&folder, selected.as_deref(), Path::is_dir)
                && let Ok(exe) = std::env::current_exe()
            {
                let mut command = std::process::Command::new(exe);
                command.arg("--files");
                if !open.as_os_str().is_empty() {
                    command.arg(open);
                }
                // Explorer's window only goes once ours is on its way.
                if let Ok(child) = command.spawn() {
                    AllowSetForegroundWindow(child.id());
                    let _ = browser.Quit();
                }
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

thread_local! {
    static SEEN: RefCell<HashSet<usize>> = RefCell::default();
}

unsafe extern "system" fn shown(
    _: HWINEVENTHOOK,
    _: u32,
    h: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // Only posted here: talking to Explorer from inside the hook can re-enter it.
    if object == OBJID_WINDOW && is_explorer(h) && SEEN.with_borrow_mut(|s| s.insert(h as usize)) {
        PostThreadMessageW(GetCurrentThreadId(), WM_APP, h as usize, 0);
    }
}

// Windows already open when the bar starts are left alone.
unsafe extern "system" fn note(h: HWND, _: isize) -> i32 {
    if is_explorer(h) {
        SEEN.with_borrow_mut(|s| s.insert(h as usize));
    }
    1
}

pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| unsafe {
            let _ = OleInitialize(None);
            EnumWindows(Some(note), 0);
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                std::ptr::null_mut(),
                Some(shown),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                // The hook runs inside GetMessageW, so it posts to get here.
                if msg.hwnd.is_null() && msg.message == WM_APP {
                    take_over(msg.wParam as HWND);
                } else {
                    DispatchMessageW(&msg);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::target;

    #[test]
    fn only_folders_prism_can_show_are_taken_over() {
        let dir = |p: &std::path::Path| p.starts_with(r"C:\a");
        let open = |f: &str, s| target(f, s, dir).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(open(r"C:\a", None).as_deref(), Some(r"C:\a"));
        assert_eq!(
            open(r"C:\a", Some(r"C:\a\x.txt")).as_deref(),
            Some(r"C:\a\x.txt")
        );
        let bin = "::{645ff040-5081-101b-9f08-00aa002f954e}";
        assert_eq!(open(bin, None).as_deref(), Some("Recycle Bin"));
        assert_eq!(open("::{26EE0668-A00A-44D7-9371-BEB064C98683}", None), None);
    }
}
