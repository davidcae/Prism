use super::*;
use windows::{
    Win32::{
        Foundation::{HWND as WinHwnd, PROPERTYKEY},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        },
        UI::Shell::{
            ADLT_FREQUENT, ADLT_RECENT, ApplicationDocumentLists,
            Common::IObjectArray,
            IApplicationDocumentLists, IShellItem,
            PropertiesSystem::{
                GPS_FASTPROPERTIESONLY, IPropertyStore, SHGetPropertyStoreForWindow,
                SHGetPropertyStoreFromParsingName,
            },
            SIGDN_FILESYSPATH,
        },
    },
    core::{GUID, PCWSTR, PWSTR},
};

pub struct Apartment;
impl Apartment {
    pub unsafe fn init() -> Option<Self> {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .is_ok()
            .then(|| Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub(crate) unsafe fn take_string(raw: PWSTR) -> Option<String> {
    if raw.0.is_null() {
        return None;
    }
    let s = raw.to_string().ok();
    CoTaskMemFree(Some(raw.0.cast()));
    s.filter(|t| !t.is_empty())
}
unsafe fn identifier(store: IPropertyStore) -> Option<String> {
    let key = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    let mut value = store.GetValue(&key).ok()?;
    let result = PropVariantToStringAlloc(&value)
        .ok()
        .and_then(|v| take_string(v));
    let _ = PropVariantClear(&mut value);
    result
}
pub(super) unsafe fn app_id(app: &App, launcher: &str) -> Option<String> {
    if app.explorer() {
        return Some("Microsoft.Windows.Explorer".into());
    }
    if let Some(id) = launcher.strip_prefix(r"shell:AppsFolder\") {
        return Some(id.into());
    }
    if !app.hwnd.is_null()
        && let Ok(store) = SHGetPropertyStoreForWindow(WinHwnd(app.hwnd))
        && let Some(id) = identifier(store)
    {
        return Some(id);
    }
    if !launcher.to_ascii_lowercase().ends_with(".lnk") || launcher.starts_with(r"\\") {
        return None;
    }
    identifier(
        SHGetPropertyStoreFromParsingName(
            PCWSTR(wide(launcher).as_ptr()),
            None,
            GPS_FASTPROPERTIESONLY,
        )
        .ok()?,
    )
}
unsafe fn destinations(id: &str) -> Option<(&'static str, Vec<String>)> {
    let lists: IApplicationDocumentLists =
        CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER).ok()?;
    lists.SetAppID(PCWSTR(wide(id).as_ptr())).ok()?;
    for (kind, label) in [(ADLT_RECENT, "Recent"), (ADLT_FREQUENT, "Frequent")] {
        let Ok(items): Result<IObjectArray, _> = lists.GetList(kind, 8) else {
            continue;
        };
        let mut paths = Vec::new();
        for index in 0..items.GetCount().unwrap_or(0).min(8) {
            let Ok(item): Result<IShellItem, _> = items.GetAt(index) else {
                continue;
            };
            if let Ok(raw) = item.GetDisplayName(SIGDN_FILESYSPATH)
                && let Some(path) = take_string(raw)
                && !paths.contains(&path)
            {
                paths.push(path);
            }
        }
        if !paths.is_empty() {
            return Some((label, paths));
        }
    }
    None
}
fn caption(name: &str) -> String {
    let mut t: String = name
        .chars()
        .take(62)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if name.chars().count() > 62 {
        t.push('…');
    }
    t.replace('&', "&&")
}
fn name(app: &App, launcher: &str) -> String {
    if app.explorer() {
        return "File Explorer".into();
    }
    let path = if launcher.to_ascii_lowercase().ends_with(".lnk") {
        launcher
    } else {
        &app.path
    };
    let stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or("Application");
    caption(stem)
}
unsafe fn sep(m: HMENU) {
    AppendMenuW(m, MF_SEPARATOR, 0, null());
}
unsafe fn group(m: HMENU, sub: HMENU, label: &str) {
    AppendMenuW(m, MF_POPUP, sub as usize, wide(label).as_ptr());
}
unsafe fn window_items(m: HMENU, app: &App, base: usize) {
    action(m, base, "Switch to window", '\u{e8ab}');
    if IsIconic(app.hwnd) == 0 {
        action(m, base + 1, "Minimize", '\u{e921}');
    }
    if IsIconic(app.hwnd) != 0 || IsZoomed(app.hwnd) != 0 {
        action(m, base + 2, "Restore", '\u{e923}');
    }
    if IsZoomed(app.hwnd) == 0 && GetWindowLongW(app.hwnd, GWL_STYLE) as u32 & WS_MAXIMIZEBOX != 0 {
        action(m, base + 3, "Maximize", '\u{e922}');
    }
    action(m, base + 4, "Close window", '\u{e8bb}');
}
fn pin_index(s: &Settings, path: &str) -> Option<usize> {
    s.pins.iter().position(|pin| pin.eq_ignore_ascii_case(path))
}
unsafe fn app_items(m: HMENU, app: &App, s: &Settings, launcher: &str, windows: &[&App]) {
    let title = name(app, launcher);
    AppendMenuW(m, MF_DISABLED, 0, wide(&title).as_ptr());
    if !app.path.is_empty() {
        action(
            m,
            1,
            if windows.is_empty() {
                "Open"
            } else if app.explorer() {
                "New File Explorer window"
            } else {
                "Open another window"
            },
            '\u{e8a7}',
        );
        if app.explorer() {
            action(m, 5, "This PC", '\u{e977}');
            action(m, 6, "Downloads", '\u{e896}');
            action(m, 9, "Windows File Explorer", '\u{e8b7}');
        }
        let (label, symbol) = if pin_index(s, &app.path).is_some() {
            ("Unpin from Prism", '\u{e77a}')
        } else {
            ("Pin to Prism", '\u{e718}')
        };
        action(m, 2, label, symbol);
        if std::path::Path::new(&app.path).is_absolute() {
            action(m, 3, "Open file location", '\u{e838}');
            action(m, 4, "Properties", '\u{e946}');
        }
    }
    if !windows.is_empty() {
        sep(m);
    }
    if windows.len() == 1 {
        window_items(m, windows[0], 100);
    } else if windows.len() > 1 {
        for (i, a) in windows.iter().enumerate() {
            let sub = CreatePopupMenu();
            window_items(sub, a, 100 + i * 5);
            group(m, sub, &caption(&a.title));
        }
        sep(m);
        action(m, 7, "Minimize all windows", '\u{e921}');
        action(m, 8, "Close all windows", '\u{e8bb}');
    }
}
// An app's menu without its recent files, for the offscreen preview.
pub unsafe fn sample(s: &Settings, app: &App) -> HMENU {
    let m = CreatePopupMenu();
    app_items(m, app, s, &app.path, &[]);
    m
}
pub unsafe fn show(hwnd: HWND, p: POINT, s: &mut Settings, app: &App, fonts: &paint::Fonts) {
    let m = CreatePopupMenu();
    if m.is_null() {
        return;
    }
    let launcher = s.launchers.get(&app.path).unwrap_or(&app.path);
    let windows: Vec<_> = app
        .members()
        .filter(|a| !a.hwnd.is_null() && IsWindow(a.hwnd) != 0)
        .collect();
    let recent = app_id(app, launcher).and_then(|id| destinations(&id));
    if let Some((label, paths)) = &recent {
        AppendMenuW(m, MF_DISABLED, 0, wide(label).as_ptr());
        for (i, path) in paths.iter().enumerate() {
            entry(
                m,
                20 + i,
                &caption(path.rsplit('\\').next().unwrap_or(path)),
                false,
            );
        }
        sep(m);
    }
    app_items(m, app, s, launcher, &windows);
    SetForegroundWindow(hwnd);
    let id = paint::menu::track(m, hwnd, p, s, fonts);
    DestroyMenu(m);
    PostMessageW(hwnd, WM_NULL, 0, 0);
    match id {
        1 if app.explorer() => open_files(None),
        1 => open_pin(&app.path),
        2 => {
            let mut updated = s.clone();
            if let Some(i) = pin_index(s, &app.path) {
                updated.pins.remove(i);
            } else {
                updated.pins.push(app.path.clone());
            }
            if updated.save().is_ok() {
                *s = updated;
            } else {
                MessageBoxW(
                    hwnd,
                    wide("Could not save your pins.").as_ptr(),
                    wide("Prism").as_ptr(),
                    MB_OK,
                );
            }
        }
        3 => {
            let pidl = ILCreateFromPathW(wide(&app.path).as_ptr());
            if !pidl.is_null() {
                SHOpenFolderAndSelectItems(pidl, 0, null(), 0);
                ILFree(pidl);
            }
        }
        4 => {
            SHObjectProperties(hwnd, SHOP_FILEPATH as u32, wide(&app.path).as_ptr(), null());
        }
        5 => open_files(Some(std::path::Path::new("This PC"))),
        6 => open_files(
            std::env::var_os("USERPROFILE")
                .map(|p| std::path::PathBuf::from(p).join("Downloads"))
                .as_deref(),
        ),
        9 => {
            crate::redirect::let_one_through();
            shortcut(b'E');
        }
        7 | 8 => {
            for a in windows {
                if IsWindow(a.hwnd) != 0 {
                    tools::window_command(if id == 7 { 32 } else { 35 }, a);
                }
            }
        }
        20..=27 => {
            if let Some((_, paths)) = recent
                && let Some(path) = paths.get(id - 20)
            {
                let folder = std::path::Path::new(path);
                if app.explorer() && folder.is_dir() {
                    open_files(Some(folder));
                } else {
                    launch(path);
                }
            }
        }
        100.. => {
            if let Some(a) = windows.get((id - 100) / 5)
                && IsWindow(a.hwnd) != 0
            {
                let action = (id - 100) % 5;
                if action == 0 {
                    if IsIconic(a.hwnd) != 0 {
                        ShowWindowAsync(a.hwnd, SW_RESTORE);
                    }
                    SetForegroundWindow(a.hwnd);
                } else {
                    tools::window_command(31 + action, a);
                }
            }
        }
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouped_menu_has_separate_window_commands() {
        let a = App {
            hwnd: null_mut(),
            path: r"C:\Example.exe".into(),
            title: "test".into(),
            others: vec![],
        };
        unsafe {
            let m = CreatePopupMenu();
            app_items(m, &a, &Settings::default(), &a.path, &[&a, &a]);
            for i in 0..2 {
                let sub = GetSubMenu(m, 6 + i);
                assert!(!sub.is_null());
                assert_eq!(GetMenuItemID(sub, 0), 100 + 5 * i as u32);
                assert_eq!(
                    GetMenuItemID(sub, GetMenuItemCount(sub) - 1),
                    104 + 5 * i as u32
                );
            }
            assert_eq!(GetMenuItemID(m, GetMenuItemCount(m) - 1), 8);
            DestroyMenu(m);
        }
    }
    #[test]
    fn pinned_menu_has_specific_actions() {
        let a = App {
            hwnd: null_mut(),
            path: r"C:\Apps\example.exe".into(),
            title: "test".into(),
            others: vec![],
        };
        let s = Settings {
            pins: vec![a.path.to_uppercase()],
            ..Settings::default()
        };
        assert_eq!(name(&a, r"C:\Apps\A&B.lnk"), "A&&B");
        assert_eq!(pin_index(&s, &a.path), Some(0));
        unsafe {
            let m = CreatePopupMenu();
            app_items(m, &a, &s, &a.path, &[]);
            assert_eq!(GetMenuItemCount(m), 5);
            for i in 1..5 {
                assert_eq!(GetMenuItemID(m, i), i as u32);
            }
            DestroyMenu(m);
        }
    }
}
