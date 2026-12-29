#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]
use serde::{Deserialize, Serialize};
use std::{
    fs,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::{LibraryLoader::*, SystemInformation::*, Threading::*},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
mod app_menu;
mod autostart;
mod behavior;
mod devices;
mod drag;
mod files;
mod fullscreen;
mod history;
mod keyboard;
mod motion;
mod notices;
mod paint;
mod panels;
mod pins;
mod power;
mod previews;
mod redirect;
mod screens;
mod search;
mod shell;
mod status;
mod style;
mod tools;
mod tray;
mod winkey;
use paint::preferences::Preferences;
const IMPORT_WINDOWS: u32 = WM_APP + 21;
const OPEN_CONTROLS: u32 = WM_APP + 12;
const OPEN_HOME: u32 = WM_APP + 32;
const OPEN_PLAYER: u32 = WM_APP + 33;
const OPEN_START: u32 = WM_APP + 34;
const OPEN_SETTINGS: u32 = WM_APP + 10;
pub(crate) const OPEN_FILES_SETTINGS: u32 = WM_APP + 35;
pub(crate) const OPEN_CLIPBOARD: u32 = WM_APP + 36;
pub(crate) const OPEN_NOTICES: u32 = WM_APP + 37;
const OPEN_BEHAVIOR: u32 = WM_APP + 38;
const OPEN_CALENDAR: u32 = WM_APP + 39;
// Prism Files asked for Windows' own explorer.
pub(crate) const ALLOW_EXPLORER: u32 = WM_APP + 40;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    radius: u32,
    height: u32,
    gap: u32,
    tint: [u8; 3],
    opacity: u8,
    #[serde(skip)]
    preview_clear: bool,
    // Menus on a light background, for Prism Files' light theme.
    #[serde(skip)]
    light: bool,
    liquid_glass: Option<bool>,
    top: bool,
    blur: bool,
    diffusion: u32,
    reflection: u32,
    animate: bool,
    magnify: bool,
    auto_hide: bool,
    // Let maximized apps fill the screen, with the bar over them.
    overlay: bool,
    over_fullscreen: bool,
    win_key: bool,
    // Keep the bar visible to screenshots, at the cost of the bending glass.
    show_in_captures: bool,
    // Whether Prism's clipboard panel remembers what is copied.
    clipboard_history: bool,
    // Whether the volume keys show Prism's pop-up in place of Windows' one.
    volume_popup: bool,
    // Start Prism when the user signs in to Windows.
    autostart: bool,
    multiple_displays: bool,
    local_windows: bool,
    badges: bool,
    progress: bool,
    seconds: bool,
    align_left: bool,
    tooltips: bool,
    thumbnails: bool,
    show_battery: bool,
    #[serde(skip)]
    battery: Option<behavior::Battery>,
    group: bool,
    replace: bool,
    full: bool,
    zoom: u32,
    speed: u32,
    rose: bool,
    style: style::Style,
    alternate: style::Preset,
    windows_pins_imported: bool,
    pins: Vec<String>,
    launchers: std::collections::BTreeMap<String, String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            radius: 50,
            height: 64,
            gap: 12,
            tint: [25, 25, 32],
            opacity: 165,
            preview_clear: false,
            light: false,
            liquid_glass: None,
            top: false,
            blur: false,
            diffusion: 72,
            reflection: 65,
            animate: true,
            magnify: true,
            auto_hide: false,
            overlay: false,
            over_fullscreen: false,
            win_key: true,
            show_in_captures: false,
            clipboard_history: false,
            volume_popup: true,
            // Off until asked for: a first run should not add itself to sign-in.
            autostart: false,
            multiple_displays: true,
            local_windows: true,
            badges: true,
            progress: true,
            seconds: false,
            align_left: false,
            tooltips: true,
            thumbnails: true,
            show_battery: true,
            battery: None,
            group: true,
            replace: true,
            full: false,
            zoom: 36,
            speed: 100,
            rose: false,
            style: Default::default(),
            alternate: Default::default(),
            windows_pins_imported: false,
            pins: vec![],
            launchers: Default::default(),
        }
    }
}
fn config() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("PrismBar/settings.json")
}
impl Settings {
    fn effective_opacity(&self) -> u8 {
        if self.preview_clear && self.rose && self.style.glass {
            self.opacity.min(133)
        } else {
            self.opacity
        }
    }
    fn set_opacity(&mut self, opacity: u8) {
        self.preview_clear = false;
        self.opacity = opacity;
    }
    fn read() -> Self {
        let mut s: Self = fs::read(config())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.validate_style();
        s.sync_sections();
        s.gap = s.gap.min(200);
        s.radius = s.radius.min(50);
        s.speed = s.speed.clamp(50, 160);
        s.zoom = s.zoom.min(50);
        s.diffusion = s.diffusion.min(100);
        s.reflection = s.reflection.min(100);
        s
    }
    fn resolve_packages(&mut self, apps: &[App]) {
        for pin in &mut self.pins {
            let Some(id) = self.launchers.get(pin) else {
                continue;
            };
            let Some(id) = id.strip_prefix(r"shell:AppsFolder\") else {
                continue;
            };
            let Some((family, _)) = id.split_once('!') else {
                continue;
            };
            let Some((name, publisher)) = family.rsplit_once('_') else {
                continue;
            };
            let prefix = format!("\\windowsapps\\{}_", name.to_lowercase());
            let suffix = format!("__{}\\", publisher.to_lowercase());
            let filename = pin.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
            if let Some(app) = apps.iter().find(|app| {
                let path = app.path.to_ascii_lowercase();
                path.contains(&prefix)
                    && path.contains(&suffix)
                    && path.rsplit('\\').next() == Some(&filename)
            }) && *pin != app.path
            {
                if let Some(launcher) = self.launchers.remove(pin) {
                    self.launchers.insert(app.path.clone(), launcher);
                }
                *pin = app.path.clone();
            }
        }
    }
    fn save(&self) -> std::io::Result<()> {
        let path = config();
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, path)
    }
}
#[derive(Clone, PartialEq, Debug)]
struct App {
    hwnd: HWND,
    path: String,
    title: String,
    others: Vec<App>,
}
unsafe extern "system" fn collect(h: HWND, data: LPARAM) -> i32 {
    if IsWindowVisible(h) == 0 || GetWindowTextLengthW(h) == 0 || h == GetShellWindow() {
        return 1;
    }
    let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
    if style & WS_EX_APPWINDOW == 0
        && (style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 || !GetWindow(h, GW_OWNER).is_null())
    {
        return 1;
    }
    let mut cloaked = 0u32;
    DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
    if cloaked != 0 {
        return 1;
    }
    let mut title = [0; 512];
    let n = GetWindowTextW(h, title.as_mut_ptr(), 512);
    if n <= 0 {
        return 1;
    }
    let mut id = 0;
    GetWindowThreadProcessId(h, &mut id);
    if id == GetCurrentProcessId() {
        return 1;
    }
    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    let mut path = String::new();
    if !process.is_null() {
        let mut buf = [0; 2048];
        let mut len = 2048;
        if QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) != 0 {
            path = String::from_utf16_lossy(&buf[..len as usize]);
        }
        CloseHandle(process);
    }
    // A Prism Files window belongs with File Explorer's button.
    let mut class = [0; 32];
    let n_class = GetClassNameW(h, class.as_mut_ptr(), 32) as usize;
    if String::from_utf16_lossy(&class[..n_class]) == "PrismFiles" {
        path = windows_explorer().to_string_lossy().into_owned();
    }
    (*(data as *mut Vec<App>)).push(App {
        others: vec![],
        hwnd: h,
        path,
        title: String::from_utf16_lossy(&title[..n as usize]),
    });
    1
}
impl App {
    fn members(&self) -> impl Iterator<Item = &App> {
        std::iter::once(self).chain(&self.others)
    }
    fn explorer(&self) -> bool {
        self.path
            .rsplit('\\')
            .next()
            .is_some_and(|p| p.eq_ignore_ascii_case("explorer.exe"))
    }
    fn same_app(&self, other: &Self) -> bool {
        if self.path.is_empty() || !self.path.eq_ignore_ascii_case(&other.path) {
            return false;
        }
        let file = self
            .path
            .rsplit('\\')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        !matches!(
            file.as_str(),
            "applicationframehost.exe" | "rundll32.exe" | "dllhost.exe"
        )
    }
}
fn grouped(windows: Vec<App>, enabled: bool) -> Vec<App> {
    if !enabled {
        return windows;
    }
    let mut groups: Vec<App> = vec![];
    for window in windows {
        if let Some(first) = groups.iter_mut().find(|a| a.same_app(&window)) {
            first.others.push(window)
        } else {
            groups.push(window)
        }
    }

    groups
}
fn ordered(pins: &[String], old: &[App], mut live: Vec<App>) -> Vec<App> {
    live.sort_by_key(|a| {
        old.iter()
            .flat_map(App::members)
            .position(|o| o.hwnd == a.hwnd)
            .unwrap_or(usize::MAX)
    });
    let mut out = vec![];
    for pin in pins {
        if let Some(i) = live.iter().position(|a| a.path.eq_ignore_ascii_case(pin)) {
            let mut app = live.remove(i);
            app.path = pin.clone();
            out.push(app)
        } else {
            out.push(App {
                others: vec![],
                hwnd: null_mut(),
                path: pin.clone(),
                title: pin.rsplit('\\').next().unwrap_or(pin).into(),
            })
        }
    }
    out.extend(live);
    out
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Start,
    Search,
    Explorer,
    Window(usize),
    More,
    Clock,
    Battery,
    Tasks,
    Controls,
    Tray,
    Alerts,
    Stats,
    Music,
    Clipboard,
    Network,
    Sound,
    Desktop,
    Options,
}
use Item::*;
struct Layout {
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    buttons: Vec<(Item, i32, i32)>,
}
impl Layout {
    fn new(s: &Settings, work: RECT, dpi: u32, count: usize) -> Self {
        if s.rose || s.style.custom {
            return style::layout(s, work, dpi, count);
        }
        let avail = work.right - work.left;
        let h = ((s.height * dpi / 96) as i32).min(avail / 7).max(16);
        let unit = h * 82 / 100;
        let wide = s.full && avail >= h * 15;
        let tools = avail >= h * 10;
        let battery_width = if s.show_battery && s.battery.is_some() && tools {
            h * 15 / 10
        } else {
            0
        };
        let fixed = battery_width
            + 2 * (h / 4)
            + h * 14 / 10
            + 2 * unit
            + if tools { unit * 2 } else { 0 }
            + if wide { h * 2 + 2 * unit } else { 0 };
        let limit = ((avail - fixed) / unit - 3).max(1) as usize;
        let mut buttons = vec![];
        let mut x = h / 4;
        let mut add = |id, width| {
            buttons.push((id, x, width));
            x += width;
        };
        if wide {
            add(Stats, 2 * h);
        }
        for id in [Start, Search] {
            add(id, unit)
        }
        if tools {
            add(Tasks, unit);
        }
        if !s.windows_pins_imported {
            add(Explorer, unit);
        }
        for i in 0..count.min(limit) {
            add(
                if i + 1 == limit && count > limit {
                    More
                } else {
                    Window(i)
                },
                unit,
            )
        }
        if wide {
            add(Tray, unit);
            add(Alerts, unit);
        }
        if tools {
            add(Controls, unit);
        }
        if battery_width > 0 {
            add(Battery, battery_width);
        }
        add(Clock, h * 14 / 10);
        add(Desktop, unit);
        add(Options, unit);
        let content = x + h / 4;
        let w = if s.full { avail } else { content };
        for (_, left, _) in &mut buttons {
            *left += (w - content) / 2;
        }
        if wide {
            let mut end = false;
            let mut first = None;
            for (id, left, _) in &mut buttons {
                if *id == Stats {
                    *left = h / 4;
                }
                if *id == Tray {
                    end = true;
                }
                if s.align_left && !end && *id != Stats {
                    *left -= *first.get_or_insert(*left - (h / 4 + 2 * h));
                }
                if end {
                    *left += (w - content) / 2;
                }
            }
        }
        let gap = if s.full { 0 } else { (s.gap * dpi / 96) as i32 };
        Self {
            w,
            h,
            x: work.left + if s.align_left { 0 } else { (avail - w) / 2 },
            y: if s.top {
                work.top + gap
            } else {
                work.bottom - h - gap
            },
            buttons,
        }
    }
    fn headroom(&self, s: &Settings) -> i32 {
        if s.native_blur() { 0 } else { self.h / 2 }
    }
    fn surface(&self, s: &Settings) -> Self {
        let extra = self.headroom(s);
        Self {
            w: self.w,
            h: self.h + extra,
            x: self.x,
            y: self.y - if s.top { 0 } else { extra },
            buttons: vec![],
        }
    }
    fn hit(&self, p: POINT) -> Option<Item> {
        if p.y < self.y || p.y >= self.y + self.h {
            return None;
        }
        self.buttons
            .iter()
            .find(|(_, x, w)| (self.x + x..self.x + x + w).contains(&p.x))
            .map(|b| b.0)
    }
}
unsafe fn shortcut(key: u8) {
    for (k, f) in [
        (VK_LWIN as u8, 0),
        (key, 0),
        (key, KEYEVENTF_KEYUP),
        (VK_LWIN as u8, KEYEVENTF_KEYUP),
    ] {
        if k != 0 {
            keybd_event(k, 0, f, 0)
        }
    }
}
unsafe fn launch(path: &str) {
    ShellExecuteW(
        null_mut(),
        null(),
        wide(path).as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
}
// The folder Windows asks Prism Files to open. A drive arrives as "C:\" in
// quotes, where the backslash swallows the closing quote and leaves C:".
fn folder_argument(argument: std::ffi::OsString) -> PathBuf {
    match argument.to_str().and_then(|a| a.strip_suffix('"')) {
        Some(drive) => PathBuf::from(format!("{drive}\\")),
        None => PathBuf::from(argument),
    }
}
fn windows_explorer() -> PathBuf {
    PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("explorer.exe")
}
// The File Explorer button opens Prism Files; Windows' own if that can't start.
unsafe fn open_files(folder: Option<&std::path::Path>) {
    if !files::spawn(folder) {
        launch("explorer.exe");
    }
}
unsafe fn open_pin(path: &str) {
    if windows_explorer()
        .to_string_lossy()
        .eq_ignore_ascii_case(path)
    {
        open_files(None);
        return;
    }
    // Prism's own entry on the bar is the file explorer's window.
    if std::env::current_exe().is_ok_and(|me| me.to_string_lossy().eq_ignore_ascii_case(path)) {
        files::spawn(None);
        return;
    }
    // Use the stable Windows shortcut or packaged app ID instead of running
    // a versioned WindowsApps binary directly.
    let settings = Settings::read();
    let launch_path = settings
        .launchers
        .get(path)
        .map(String::as_str)
        .unwrap_or(path);
    launch(launch_path)
}
unsafe fn switch(a: &App) {
    if a.hwnd.is_null() {
        open_pin(&a.path)
    } else if IsWindow(a.hwnd) != 0 {
        if GetForegroundWindow() == a.hwnd {
            ShowWindowAsync(a.hwnd, SW_MINIMIZE);
        } else {
            if IsIconic(a.hwnd) != 0 {
                ShowWindowAsync(a.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(a.hwnd);
        }
    }
}
unsafe fn menu_gap() -> i32 {
    (6 * screens::dpi() / 96) as i32
}
// Gives the item just added a symbol; the menu drawing reads it back.
unsafe fn symbol_last(m: HMENU, symbol: char) {
    let info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_DATA,
        dwItemData: symbol as usize,
        ..zeroed()
    };
    SetMenuItemInfoW(m, (GetMenuItemCount(m) - 1) as u32, 1, &info);
}
unsafe fn action(m: HMENU, id: usize, label: &str, symbol: char) {
    entry(m, id, label, false);
    symbol_last(m, symbol);
}
// Where a bar menu opens: just off the bar, lined up with the button it came
// from, or with the pointer on an empty stretch.
fn anchor(l: &Layout, top: bool, item: Option<Item>, click: POINT, gap: i32) -> POINT {
    let x = l
        .buttons
        .iter()
        .find(|b| Some(b.0) == item)
        .map_or(click.x, |b| l.x + b.1);
    let y = if top { l.y + l.h + gap } else { l.y - gap };
    POINT { x, y }
}
unsafe fn entry(m: HMENU, id: usize, label: &str, checked: bool) {
    AppendMenuW(
        m,
        if checked { MF_CHECKED } else { 0 },
        id,
        wide(label).as_ptr(),
    );
}
unsafe fn menu(
    hwnd: HWND,
    p: POINT,
    s: &mut Settings,
    apps: &[App],
    item: Option<Item>,
    fonts: &paint::Fonts,
) -> bool {
    if item == Some(Start) {
        tools::action(23);
        return true;
    }
    if let Some(Window(i)) = item {
        if let Some(app) = apps.get(i) {
            app_menu::show(hwnd, p, s, app, fonts);
        }
        return true;
    }
    if item == Some(Explorer) {
        let explorer = App {
            hwnd: null_mut(),
            others: vec![],
            title: "File Explorer".into(),
            path: windows_explorer().to_string_lossy().into_owned(),
        };
        app_menu::show(hwnd, p, s, &explorer, fonts);
        return true;
    }
    let choices: Vec<_> = apps.iter().flat_map(App::members).collect();
    let m = context_menu(&choices, item);
    SetForegroundWindow(hwnd);
    let id = paint::menu::track(m, hwnd, p, s, fonts);
    DestroyMenu(m);
    PostMessageW(hwnd, WM_NULL, 0, 0);
    run_command(hwnd, &choices, id)
}
// What the bar's own right-click menu lists.
unsafe fn context_menu(choices: &[&App], item: Option<Item>) -> HMENU {
    let m = CreatePopupMenu();
    if item == Some(More) {
        for (i, a) in choices.iter().enumerate() {
            entry(m, 100 + i, &a.title.replace('&', "&&"), false)
        }
    } else {
        match item {
            Some(Clock | Alerts) => {
                action(m, 46, "Adjust date and time", '\u{e787}');
                action(m, 47, "Notification settings", '\u{ea8f}');
            }
            Some(Sound | Controls) => {
                action(m, 48, "Volume mixer", '\u{e9e9}');
                action(m, 49, "Sound settings", '\u{e767}');
            }
            Some(Network) => action(m, 50, "Network and internet settings", '\u{e774}'),
            _ => {}
        }
        if matches!(item, Some(Clock | Alerts | Sound | Controls | Network)) {
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        }
        // Related things sit together: things to open, then Prism itself.
        action(m, 26, "Control Center", '\u{e9e9}');
        action(m, 28, "Quick settings", '\u{e945}');
        action(m, 62, "Prism Files", '\u{e8b7}');
        action(m, 27, "Task Manager", '\u{e9d9}');
        action(m, 29, "Show hidden icons", '\u{e70e}');
        action(m, 57, "Focus taskbar", '\u{e7c4}');
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        action(m, 23, "Prism Settings…", '\u{e713}');
        action(m, 30, "Import Windows taskbar pins…", '\u{e718}');
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        let sub = CreatePopupMenu();
        for (i, &(_, label, glyph)) in power::ALL.iter().enumerate() {
            action(sub, 70 + i, label, glyph);
        }
        AppendMenuW(m, MF_POPUP, sub as usize, wide("Power").as_ptr());
        symbol_last(m, '\u{e7e8}');
        action(m, 22, "Exit Prism", '\u{e711}');
    }
    m
}
// Nothing here changes a setting: that all happens in Prism Settings.
// Returns false to exit.
unsafe fn run_command(hwnd: HWND, choices: &[&App], id: usize) -> bool {
    match id {
        22 => return false,
        70..=74 => {
            power::run(power::ALL[id - 70].0);
            return true;
        }
        62 => {
            files::spawn(None);
            return true;
        }
        46..=50 => {
            match id {
                46 => launch("ms-settings:dateandtime"),
                47 => launch("ms-settings:notifications"),
                48 => tools::action(7),
                49 => tools::action(11),
                _ => launch("ms-settings:network"),
            }
            return true;
        }
        57 => {
            PostMessageW(hwnd, keyboard::FOCUS, 0, 0);
            return true;
        }
        30 => {
            PostMessageW(hwnd, IMPORT_WINDOWS, 0, 0);
            return true;
        }
        29 => {
            PostMessageW(hwnd, WM_APP + 19, 0, 0);
            return true;
        }
        26 => {
            PostMessageW(hwnd, OPEN_CONTROLS, 0, 0);
            return true;
        }
        27 => {
            tools::action(20);
            return true;
        }
        28 => {
            shortcut(b'A');
            return true;
        }
        23 => {
            PostMessageW(hwnd, OPEN_SETTINGS, 0, 0);
            return true;
        }
        100.. => {
            if let Some(a) = choices.get(id - 100) {
                switch(a)
            }
            return true;
        }
        _ => {}
    }
    true
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        _ => DefWindowProcW(h, msg, w, l),
    }
}
unsafe fn blur(hwnd: HWND, s: &Settings, l: &Layout) {
    // The optional undocumented accent API can be absent or ignored by DWM.
    #[repr(C)]
    struct Data {
        attr: u32,
        value: *mut i32,
        len: usize,
    }
    let user = GetModuleHandleW(wide("user32.dll").as_ptr());
    if let Some(api) = GetProcAddress(user, c"SetWindowCompositionAttribute".as_ptr().cast()) {
        let set: unsafe extern "system" fn(HWND, *mut Data) -> i32 = std::mem::transmute(api);
        let mut policy = [if s.native_blur() { 3 } else { 0 }, 0, 0, 0];
        set(
            hwnd,
            &mut Data {
                attr: 19,
                value: policy.as_mut_ptr(),
                len: 16,
            },
        );
        let d = if s.full {
            0
        } else {
            l.h * s.radius as i32 / 50
        };
        let region = if s.native_blur() {
            CreateRoundRectRgn(0, 0, l.w + 1, l.h + 1, d, d)
        } else {
            null_mut()
        };
        if SetWindowRgn(hwnd, region, 1) == 0 && !region.is_null() {
            DeleteObject(region);
        }
    }
}
fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if std::env::args().any(|arg| arg == "--taskbar-guard") {
            shell::guard();
            return;
        }
        let fonts = paint::Fonts::load();
        let mut s = Settings::read();
        for arg in std::env::args().skip(1) {
            match arg.as_str() {
                "--rose-glass" => {
                    s.select_style(2);
                    s.set_glass(true);
                }
                "--solid" => s.set_glass(false),
                "--preview-clear" => s.preview_clear = true,
                "--rose" => s.select_style(2),
                "--full-width" => s.select_style(1),
                "--bottom" => s.top = false,
                "--floating" => s.select_style(0),
                "--top" => s.top = true,
                _ => {}
            }
        }
        // The file explorer is its own process, separate from the taskbar.
        let mut args = std::env::args_os();
        if args.any(|a| a == "--files") {
            let folder = args
                .next()
                .filter(|a| !a.to_string_lossy().starts_with("--"));
            files::run(s, fonts, folder.map(folder_argument));
            return;
        }
        if std::env::args().any(|a| a == "--preview") {
            let sample = ["notepad.exe", "cmd.exe", "Taskmgr.exe"].map(|file| App {
                others: vec![],
                hwnd: null_mut(),
                path: format!(r"C:\Windows\System32\{file}"),
                title: file.into(),
            });
            let l = Layout::new(
                &s,
                RECT {
                    right: 1920,
                    bottom: 1080,
                    ..zeroed()
                },
                192,
                sample.len(),
            );
            let mut time = zeroed();
            GetLocalTime(&mut time);
            paint::Renderer::default()
                .draw(
                    &l,
                    &s,
                    &sample,
                    &motion::Motion::default(),
                    null_mut(),
                    time,
                    &fonts,
                )
                .save(if s.rose && s.glass_enabled() {
                    "rose-glass-preview.png"
                } else if s.rose {
                    "rose-preview.png"
                } else {
                    "preview.png"
                });
            if std::env::args().any(|a| a == "--motion-preview") {
                paint::motion_preview(&fonts, &sample);
            }
            Preferences::preview(&s, &fonts);
            paint::liquid_preview(&fonts, &s, &sample);
            paint::tray_panel::preview(&s, &fonts, "target/tray.png");
            paint::list_panel::preview(&s, &fonts, "target/notices.png");
            paint::calendar_panel::preview(&s, &fonts, "target/calendar.png");
            paint::volume_popup::preview(&s, &fonts, "target/volume.png");
            let choices: Vec<_> = sample.iter().collect();
            let bar = context_menu(&choices, Some(Options));
            let app = app_menu::sample(&s, &sample[0]);
            paint::menu::preview(&[(bar, None), (app, None)], &s, &fonts, "target/menu.png");
            DestroyMenu(bar);
            DestroyMenu(app);
            files::preview(&s, fonts, "target/files.png", "target/files-glass.png");
            return;
        }
        let request = std::env::args().find_map(|arg| match arg.as_str() {
            "--focus" => Some(keyboard::FOCUS),
            "--home" => Some(OPEN_HOME),
            "--start" => Some(OPEN_START),
            "--media" => Some(OPEN_PLAYER),
            "--controls" => Some(OPEN_CONTROLS),
            "--settings" => Some(OPEN_SETTINGS),
            "--files-settings" => Some(OPEN_FILES_SETTINGS),
            _ => None,
        });
        let name = wide("PrismGlassTaskbar");
        let existing = FindWindowW(name.as_ptr(), null());
        if !existing.is_null() {
            PostMessageW(existing, request.unwrap_or(OPEN_SETTINGS), 0, 0);
            return;
        }
        run_bar(s, fonts, request, null_mut(), None);
    }
}
// How much of the screen edge to take from other apps: positive at the top,
// negative at the bottom, zero when Prism leaves the Windows taskbar alone.
// A single pixel hides that taskbar while apps keep the whole screen.
fn reserved(s: &Settings, bar: i32) -> i32 {
    if !s.replace {
        0
    } else if s.auto_hide || s.overlay {
        if s.top { 1 } else { -1 }
    } else {
        bar
    }
}
unsafe fn run_bar(
    mut s: Settings,
    fonts: paint::Fonts,
    request: Option<u32>,
    owner: HWND,
    quit: Option<&std::sync::atomic::AtomicBool>,
) {
    let primary = owner.is_null();
    let mut displays = screens::Displays::default();
    let mut reservation = screens::Reservation::default();
    let mut modified = fs::metadata(config()).and_then(|m| m.modified()).ok();
    let name = wide(if primary {
        "PrismGlassTaskbar"
    } else {
        "PrismSecondaryTaskbar"
    });
    let instance = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_HAND),
        lpszClassName: name.as_ptr(),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        name.as_ptr(),
        wide("Prism").as_ptr(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    let _com = app_menu::Apartment::init();
    let mut importer = pins::Import::default();
    if primary && !s.windows_pins_imported {
        importer.start(false);
    }
    let mut feed: Option<media::Feed> = None;
    let mut usage = tools::Usage::default();
    let mut apps = Vec::new();
    let mut refresh = true;
    let mut scan = std::time::Instant::now();
    let mut last = None;
    let mut geometry = None;
    let mut renderer = paint::Renderer::default();
    let mut light = paint::light::Light::default();
    let mut motion = motion::Motion::default();
    let mut frame = std::time::Instant::now();
    let mut entrance: Option<std::time::Instant> = None;
    let mut prefs = Preferences::default();
    let mut previews = previews::Previews::default();
    let drag = drag::Registration::new(hwnd);
    if drag.is_none() {
        DragAcceptFiles(hwnd, 1);
    }
    let mut shell = shell::Replacement::default();
    if let Some(message) = request {
        PostMessageW(hwnd, message, 0, 0);
    }
    let mut leaving = None;
    let mut registered = None;
    let mut raised: HWND = null_mut();
    // The full-screen window last seen on this display.
    let mut covered: HWND = null_mut();
    if primary {
        paint::volume_popup::start();
        winkey::start();
    }
    let mut hide = behavior::AutoHide::default();
    let mut tooltip = paint::tooltip::Tooltip::default();
    if primary {
        redirect::start();
    }
    let mut keys = keyboard::Navigation::new(hwnd, primary);
    let mut indicators = status::Feed::new(hwnd);
    let mut clicked = None;
    let mut interval = 32;
    SetTimer(hwnd, 1, interval, None);
    let mut msg: MSG = zeroed();
    loop {
        if quit.is_some_and(|q| q.load(std::sync::atomic::Ordering::Acquire)) {
            break;
        }
        let Some(monitor) = screens::info() else {
            break;
        };
        let screen = monitor.rcMonitor;
        if primary {
            winkey::enable(s.replace && s.win_key);
            history::watch(s.clipboard_history);
            if registered != Some(s.autostart) {
                autostart::apply(s.autostart);
                registered = Some(s.autostart);
            }
            winkey::enable_volume(s.replace && s.volume_popup);
        }
        let work = if s.replace { screen } else { monitor.rcWork };
        if importer.poll(&mut s, hwnd) {
            refresh = true;
            last = None;
        }
        if refresh || scan.elapsed().as_millis() >= 700 {
            refresh = false;
            scan = std::time::Instant::now();
            let stamp = fs::metadata(config()).and_then(|m| m.modified()).ok();
            if stamp != modified && stamp.is_some() && GetCapture().is_null() {
                modified = stamp;
                s = Settings::read();
                renderer = paint::Renderer::default();
                last = None;
                prefs.redraw(&s, &fonts);
            }
            if primary {
                displays.sync(s.multiple_displays, hwnd);
            }
            if (s.full || s.rose || s.style.custom) && usage.read() {
                last = None;
            }
            let power = behavior::power();
            if s.battery != power {
                if s.battery.is_some() != power.is_some() {
                    renderer = paint::Renderer::default();
                }
                s.battery = power;
                last = None;
            }
            let mut live: Vec<App> = vec![];
            EnumWindows(Some(collect), (&raw mut live) as isize);
            s.resolve_packages(&live);
            if s.multiple_displays && s.local_windows && GetSystemMetrics(SM_CMONITORS) > 1 {
                let current = MonitorFromRect(&screen, MONITOR_DEFAULTTOPRIMARY);
                live.retain(|a| MonitorFromWindow(a.hwnd, MONITOR_DEFAULTTONEAREST) == current);
            }
            let new = grouped(ordered(&s.pins, &apps, live), s.group);
            indicators.scan(&s, &new);
            if apps != new {
                if apps.len() != new.len()
                    || apps
                        .iter()
                        .zip(&new)
                        .any(|(a, b)| a.hwnd != b.hwnd || a.path != b.path)
                {
                    renderer = paint::Renderer::default();
                }
                apps = new;
                last = None
            }
        }
        let folder = !s.windows_pins_imported && apps.iter().any(App::explorer);
        let mut l = Layout::new(&s, work, screens::dpi(), apps.len() - usize::from(folder));
        if folder {
            for (id, _, _) in &mut l.buttons {
                match id {
                    Explorer => *id = Window(0),
                    Window(n) => *n += 1,
                    _ => {}
                }
            }
        }
        if drag.is_some() {
            drag::update(&l, &apps);
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        if primary {
            paint::volume_popup::set_place(paint::volume_popup::Place {
                x: l.x + l.w / 2,
                y: if s.top { l.y + l.h } else { l.y },
                top: s.top,
                glass: s.glass_enabled(),
                surface: s.surface(),
                accent: s.style.accent,
            });
        }
        let focused = keys.point(hwnd, &l);
        if let Some(point) = focused {
            p = point;
        }
        let hidden = hide.update(
            &s,
            &l,
            work,
            p,
            focused.is_some() || clicked.is_some() || previews.visible() || prefs.needs_media(),
        );
        let hover = if hidden { None } else { motion.hit(&l, &s, p) };
        let now = std::time::Instant::now();
        let active = GetForegroundWindow();
        if indicators.update(active) {
            last = None;
        }
        motion.selected=l.buttons.iter().position(|&(id,_,_)|matches!(id,Window(n) if !active.is_null() && apps[n].members().any(|a|a.hwnd==active)));
        let moving = motion.step(&l, &s, p, (now - frame).as_secs_f32());
        frame = now;
        let mut opening = prefs.advance(&s) || entrance.is_some();
        if s.rose || s.style.custom || prefs.needs_media() {
            let source = feed.get_or_insert_with(media::Feed::new);
            source.watch(prefs.watch());
            let snapshot = source.snapshot();
            if renderer.media.volume != snapshot.volume
                || renderer.media.muted != snapshot.muted
                || renderer.media.playing != snapshot.playing
            {
                last = None;
            }
            opening |= prefs.update_media(&s, &fonts, &snapshot);
            renderer.media = snapshot;
        } else {
            feed = None;
        }
        opening |= prefs.feedback(&s);
        let tick = if moving || opening || hover.is_some() {
            12
        } else {
            32
        };
        if tick != interval {
            interval = tick;
            SetTimer(hwnd, 1, tick, None);
        }
        let mut time = zeroed();
        GetLocalTime(&mut time);
        let state = (
            hover,
            active,
            s.seconds.then_some(time.wSecond),
            time.wMinute,
            time.wHour,
            l.x,
            l.y,
            l.w,
            l.h,
        );
        let holds_space = !s.auto_hide && !s.overlay;
        // A screen stays covered while the user works on another one.
        let covering = if fullscreen::full_screen(active, screen, holds_space) {
            covered = active;
            true
        } else {
            let elsewhere = MonitorFromWindow(active, MONITOR_DEFAULTTONEAREST)
                != MonitorFromRect(&screen, MONITOR_DEFAULTTOPRIMARY);
            let still = elsewhere && fullscreen::full_screen(covered, screen, holds_space);
            if !still {
                covered = null_mut();
            }
            still
        };
        // A full-screen app that is itself topmost would otherwise stay above the bar.
        if covering && s.over_fullscreen && raised != covered {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        raised = if covering { covered } else { null_mut() };
        let fullscreen = covering && !s.over_fullscreen;
        let exit = if hidden && s.animate && !fullscreen && IsWindowVisible(hwnd) != 0 {
            let elapsed = leaving.get_or_insert(now).elapsed().as_secs_f32();
            (elapsed * s.speed as f32 / 18.).min(1.)
        } else {
            leaving = None;
            1.
        };
        opening |= exit < 1.;
        if fullscreen || hidden || focused.is_some() || clicked.is_some() || drag::active() {
            previews.hide();
        } else {
            previews.update(&l, &s, hover, &apps, p);
        }
        let hint = hover.filter(|_| {
            s.tooltips
                && !fullscreen
                && clicked.is_none()
                && !drag::active()
                && !previews.visible()
                && (focused.is_some() || WindowFromPoint(p) == hwnd)
        });
        tooltip.update(&l, &s, hint, &apps, &fonts, time);
        if light.update(
            hwnd,
            &l,
            &s,
            screen,
            fullscreen || hidden || !s.glass_enabled(),
        ) {
            renderer.base = None;
            last = None;
        }
        if fullscreen || hidden && exit >= 1. {
            entrance = None;
            if IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
            last = None;
        } else if moving || exit < 1. || entrance.is_some() || last != Some(state) {
            if renderer.base.is_none() {
                renderer.colors.clone_from(&light.colors);
                renderer.backdrop = light.backdrop.clone();
            }
            renderer.usage = usage.values;
            let mut image = renderer.draw(&l, &s, &apps, &motion, active, time, &fonts);
            let inset = renderer.inset(&s, l.h);
            image.indicators(
                &s,
                &l,
                &motion,
                &apps,
                &indicators,
                &fonts,
                focused.is_some(),
                inset,
            );
            let mut surface = l.surface(&s);
            if s.animate && IsWindowVisible(hwnd) == 0 {
                entrance = Some(std::time::Instant::now());
            }
            if !s.animate {
                entrance = None;
            }
            if exit < 1. {
                let t = exit * exit;
                let shift = (t * l.h as f32 * 0.68).round() as i32;
                surface.y += if s.top { -shift } else { shift };
                paint::display_alpha(hwnd, &surface, &image, (255. * (1. - t)) as u8);
            } else if let Some(start) = entrance {
                let t = (start.elapsed().as_secs_f32() * s.speed as f32 / 30.).min(1.);
                let rest = (1. - t).powi(3);
                let dir = if s.top { -1. } else { 1. };
                surface.y += (dir * l.h as f32 * 0.52 * rest * (1. - 1.7 * t)).round() as i32;
                paint::display_alpha(hwnd, &surface, &image, (255. - 230. * rest) as u8);
                if t >= 1. {
                    entrance = None;
                }
            } else {
                paint::display(hwnd, &surface, &image);
            }
            light.presented(&l, &s, &image, entrance.is_none());
            let shape = (l.w, l.h, s.radius, s.native_blur(), s.full);
            if geometry != Some(shape) {
                if s.native_blur() || geometry.is_some() {
                    blur(hwnd, &s, &l)
                }
                geometry = Some(shape);
            }
            if IsWindowVisible(hwnd) == 0 {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            last = if exit < 1. { None } else { Some(state) };
        }
        let extent = if geometry.is_none() {
            0
        } else if s.top {
            reserved(&s, l.y + l.h - screen.top)
        } else {
            reserved(&s, l.y - work.bottom)
        };
        if primary {
            // Icons are only Prism's to show while Windows' taskbar is hidden,
            // and the relay leaves before that taskbar comes back.
            if !s.replace {
                tray::relay::stop();
            }
            shell.sync(extent);
            if s.replace {
                tray::relay::start(hwnd);
                tray::relay::anchor(tray::button(&l));
            }
        } else {
            reservation.sync(screen, extent);
        }
        // Pace animation frames with the compositor. Drain queued input before drawing again.
        if (moving || opening) && !fullscreen && DwmFlush() == 0 {
            // A pointer move is sampled directly above. Do not spend another frame on stale moves.
            while PeekMessageW(&mut msg, hwnd, WM_MOUSEMOVE, WM_MOUSEMOVE, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    PostQuitMessage(0);
                    break;
                }
            }
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                continue;
            }
            if msg.message == WM_QUIT {
                break;
            }
        } else if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
            break;
        }
        let keyboard_click = msg.hwnd == hwnd && msg.message == WM_KEYDOWN && focused.is_some();
        if keyboard_click {
            let key = msg.wParam as u16;
            let point = focused.unwrap();
            match key {
                VK_TAB if GetKeyState(VK_CONTROL as i32) < 0 => {
                    keys.next_display();
                    continue;
                }
                VK_RETURN | VK_SPACE | VK_APPS | VK_F10 => {
                    if (msg.lParam & (1 << 30)) != 0 {
                        continue;
                    }
                    keys.end(false);
                    msg.pt = point;
                    if key == VK_RETURN || key == VK_SPACE {
                        clicked = hover;
                        motion.down(&l, clicked);
                        msg.message = WM_LBUTTONUP;
                    } else {
                        msg.message = WM_RBUTTONUP;
                    }
                }
                VK_UP | VK_DOWN => {
                    if let Some(Window(i)) = hover {
                        let at = anchor(&l, s.top, Some(Window(i)), point, menu_gap());
                        menu(hwnd, at, &mut s, &apps[i..=i], Some(More), &fonts);
                    }
                    continue;
                }
                _ => {
                    keys.navigate(key, &l, &apps);
                    continue;
                }
            }
        }
        match msg.message {
            WM_HOTKEY if msg.wParam == keyboard::ID => {
                keys.route(hwnd, p);
            }
            keyboard::FOCUS => keys.start(hwnd),
            n if n != 0 && n == indicators.message && msg.wParam == 0x8006 => {
                indicators.flash(msg.lParam as usize);
                last = None;
            }
            WM_TIMER => {}
            WM_LBUTTONDOWN if msg.hwnd == previews.hwnd && !msg.hwnd.is_null() => {
                previews.down(msg.pt)
            }
            WM_LBUTTONUP | WM_MBUTTONUP if msg.hwnd == previews.hwnd && !msg.hwnd.is_null() => {
                previews.click(msg.pt, msg.message == WM_MBUTTONUP);
            }
            WM_DROPFILES if msg.hwnd == hwnd => {
                tools::drop_files(msg.wParam as HDROP, &mut s);
                refresh = true;
            }
            ALLOW_EXPLORER => redirect::let_one_through(),
            n if n == WM_APP + 19 => tray::open(hwnd, &l, &s, &fonts),
            tray::UNAVAILABLE => match tray::fallback(hwnd, &s, &fonts) {
                1 => shell.reveal(),
                2 => launch("ms-settings:taskbar"),
                _ => {}
            },
            IMPORT_WINDOWS if !primary => {
                PostMessageW(owner, IMPORT_WINDOWS, 0, 0);
            }
            IMPORT_WINDOWS => importer.start(true),
            OPEN_HOME => prefs.dashboard(&s, &fonts),
            OPEN_START => prefs.start(&s, &fonts, false),
            OPEN_PLAYER => prefs.music(&s, &fonts),
            OPEN_CONTROLS => prefs.controls(&s, &fonts),
            WM_MOUSEWHEEL if msg.hwnd == hwnd => match motion.hit(&l, &s, msg.pt) {
                Some(Sound | Controls) => tools::action(if ((msg.wParam >> 16) as i16) > 0 {
                    6
                } else {
                    4
                }),
                Some(Window(i)) => {
                    let group = &apps[i];
                    let windows: Vec<_> = group.members().collect();
                    let n = windows.len();
                    if n > 1 {
                        let pos = windows
                            .iter()
                            .position(|a| a.hwnd == active)
                            .unwrap_or(n - 1);
                        switch(
                            windows[(pos
                                + if ((msg.wParam >> 16) as i16) > 0 {
                                    1
                                } else {
                                    n - 1
                                })
                                % n],
                        );
                    }
                }
                _ => {}
            },
            WM_MBUTTONUP if msg.hwnd == hwnd => match motion.hit(&l, &s, msg.pt) {
                Some(Sound | Controls) => tools::action(5),
                Some(Window(i)) => tools::window_command(31, &apps[i]),
                _ => {}
            },
            OPEN_SETTINGS => prefs.settings(&s, &fonts),
            OPEN_FILES_SETTINGS => prefs.files_settings(&s, &fonts),
            OPEN_BEHAVIOR => prefs.behavior(&s, &fonts),
            OPEN_CLIPBOARD => {
                let at = panels::beside(&l, Item::Clipboard, s.top);
                panels::clipboard(hwnd, at, &s, &fonts)
            }
            OPEN_CALENDAR => {
                let at = panels::beside(&l, Item::Clock, s.top);
                paint::calendar_panel::track(hwnd, at, &s, &fonts)
            }
            OPEN_NOTICES => {
                let at = panels::beside(&l, Item::Alerts, s.top);
                panels::notifications(hwnd, at, &s, &fonts)
            }
            _ if prefs.owns(msg.hwnd) => {
                let old_group = s.group;
                if prefs.event(&msg, &mut s, &fonts, feed.as_ref()) {
                    refresh |= old_group != s.group;
                    renderer = paint::Renderer::default();
                    last = None;
                }
            }
            WM_LBUTTONDOWN if msg.hwnd == hwnd => {
                keys.end(false);
                tooltip.hide();
                clicked = motion.hit(&l, &s, msg.pt);
                motion.down(&l, clicked);
                SetCapture(hwnd);
            }

            WM_LBUTTONUP | WM_RBUTTONUP if msg.hwnd == hwnd => {
                tooltip.hide();
                motion.up();
                ReleaseCapture();
                // Resolve right-clicks at the actual release point in this layered window.
                let mut click = msg.pt;
                if msg.message == WM_RBUTTONUP && !keyboard_click {
                    click = POINT {
                        x: msg.lParam as i16 as i32,
                        y: (msg.lParam >> 16) as i16 as i32,
                    };
                    ClientToScreen(hwnd, &mut click);
                }
                let item = motion.hit(&l, &s, click);
                previews.hide();
                if msg.message == WM_LBUTTONUP {
                    let down = clicked.take();
                    if down != item {
                        if let (Some(Window(from)), Some(Window(to))) = (down, item)
                            && from < apps.len()
                            && to < apps.len()
                        {
                            let moved = apps.remove(from);
                            apps.insert(to, moved);
                            if s.pins.contains(&apps[to].path) {
                                let mut pins = Vec::new();
                                for a in &apps {
                                    if s.pins.contains(&a.path) && !pins.contains(&a.path) {
                                        pins.push(a.path.clone());
                                    }
                                }
                                s.pins = pins;
                                let _ = s.save();
                            }
                            renderer = paint::Renderer::default();
                            last = None;
                        }
                        continue;
                    }
                }
                if msg.message == WM_LBUTTONUP && item == Some(Options) {
                    prefs.settings(&s, &fonts);
                    continue;
                }
                if msg.message == WM_RBUTTONUP || matches!(item, Some(Options | More)) {
                    let at = anchor(&l, s.top, item, click, menu_gap());
                    if !menu(hwnd, at, &mut s, &apps, item, &fonts) {
                        if !primary {
                            PostMessageW(owner, WM_CLOSE, 0, 0);
                        }
                        break;
                    }
                    prefs.redraw(&s, &fonts);
                    renderer = paint::Renderer::default();
                    refresh = true;
                    last = None;
                } else {
                    match item {
                        Some(Start) => prefs.start(&s, &fonts, false),
                        Some(Search) => prefs.start(&s, &fonts, true),
                        Some(Stats) => prefs.activity(&s, &fonts),
                        Some(Sound) => prefs.mixer(&s, &fonts),
                        Some(Music) => prefs.music(&s, &fonts),
                        Some(Clipboard) => {
                            let at = panels::beside(&l, Clipboard, s.top);
                            panels::clipboard(hwnd, at, &s, &fonts)
                        }
                        Some(Network) => prefs.network(&s, &fonts),
                        Some(Tasks) => tools::action(12),
                        Some(Controls) => prefs.dashboard(&s, &fonts),
                        Some(Alerts) => {
                            let at = panels::beside(&l, Alerts, s.top);
                            panels::notifications(hwnd, at, &s, &fonts)
                        }
                        Some(Tray) => tray::open(hwnd, &l, &s, &fonts),
                        Some(Explorer) => open_files(None),
                        Some(Desktop) => shortcut(b'D'),
                        Some(Battery) => launch("ms-settings:powersleep"),
                        Some(Clock) => {
                            let at = panels::beside(&l, Clock, s.top);
                            paint::calendar_panel::track(hwnd, at, &s, &fonts)
                        }
                        Some(Window(i)) => {
                            if GetKeyState(VK_SHIFT as i32) < 0 && !apps[i].path.is_empty() {
                                if GetKeyState(VK_CONTROL as i32) < 0 {
                                    behavior::elevated(hwnd, &s, &apps[i]);
                                } else {
                                    open_pin(&apps[i].path);
                                }
                            } else if GetKeyState(VK_CONTROL as i32) < 0
                                && !apps[i].others.is_empty()
                            {
                                switch(behavior::next(&apps[i], active));
                            } else if apps[i].others.is_empty() {
                                switch(&apps[i])
                            } else if keyboard_click || !previews.show(&l, &s, &apps[i], msg.pt.x) {
                                let at = anchor(&l, s.top, item, msg.pt, menu_gap());
                                menu(hwnd, at, &mut s, &apps[i..=i], Some(More), &fonts);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    previews.hide();
    drop(indicators);
    drop(keys);
    drop(drag);
    displays.stop();
    reservation.sync(RECT::default(), 0);
    // Out of the way before Windows' taskbar comes back.
    if primary {
        tray::relay::stop();
        history::watch(false);
    }
    shell.sync(0);
    DestroyWindow(hwnd);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_drive_from_windows_keeps_its_backslash() {
        let read = |a: &str| super::folder_argument(a.into()).display().to_string();
        assert_eq!(read("C:\""), "C:\\");
        assert_eq!(read("C:\\a b"), "C:\\a b");
    }

    #[test]
    fn menus_open_from_their_button_and_clear_of_the_bar() {
        let l = Layout {
            x: 100,
            y: 0,
            w: 800,
            h: 32,
            buttons: vec![(Start, 0, 40), (Clock, 40, 90)],
        };
        let click = POINT { x: 160, y: 20 };
        let at = anchor(&l, true, Some(Clock), click, 6);
        assert_eq!((at.x, at.y), (140, 38));
        let at = anchor(&l, true, None, click, 6);
        assert_eq!((at.x, at.y), (160, 38));
        let at = anchor(&Layout { y: 1048, ..l }, false, Some(Start), click, 6);
        assert_eq!((at.x, at.y), (100, 1042));
    }
    #[test]
    fn floating_hides_the_windows_taskbar_but_takes_one_pixel() {
        let mut s = super::Settings {
            top: true,
            overlay: true,
            ..Default::default()
        };
        assert_eq!(super::reserved(&s, 40), 1);
        s.top = false;
        assert_eq!(super::reserved(&s, -40), -1);
        s.overlay = false;
        assert_eq!(super::reserved(&s, -40), -40);
        s.replace = false;
        s.overlay = true;
        assert_eq!(super::reserved(&s, -40), 0);
    }
    use super::*;
    #[test]
    fn clear_preview_preserves_saved_opacity_until_adjusted() {
        let mut s = Settings::default();
        s.select_style(2);
        s.toggle_rose_glass();
        s.opacity = 255;
        s.preview_clear = true;
        assert_eq!(s.effective_opacity(), 133);
        let saved: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(saved.effective_opacity(), 255);
        s.set_opacity(189);
        assert_eq!(s.effective_opacity(), 189);
    }
    #[test]
    fn imported_pins_have_no_duplicate_explorer_launcher() {
        let mut s = Settings {
            windows_pins_imported: true,
            ..Default::default()
        };
        for mode in [0, 1, 2] {
            s.select_style(mode);
            let l = Layout::new(
                &s,
                RECT {
                    right: 1920,
                    bottom: 1080,
                    ..Default::default()
                },
                96,
                4,
            );
            assert!(!l.buttons.iter().any(|b| b.0 == Explorer));
            assert_eq!(
                l.buttons
                    .iter()
                    .filter(|b| matches!(b.0, Window(_)))
                    .count(),
                4
            );
        }
    }
    #[test]
    fn app_order_is_stable_and_pins_survive_exit() {
        let a = |i: usize, path: &str| App {
            others: vec![],
            hwnd: i as HWND,
            path: path.into(),
            title: path.into(),
        };
        let old = [a(1, "a"), a(2, "b")];
        let pins = ["c".into()];
        let next = ordered(&pins, &old, vec![a(2, "b"), a(3, "c"), a(1, "a")]);
        assert_eq!(next, [a(3, "c"), a(1, "a"), a(2, "b")]);
        assert_eq!(ordered(&pins, &next, vec![]), [a(0, "c")]);
    }
    #[test]
    fn grouping_handles_pins_shared_hosts_and_unknown_windows() {
        let a = |i: usize, path: &str| App {
            hwnd: i as HWND,
            path: path.into(),
            title: i.to_string(),
            others: vec![],
        };
        let raw = vec![
            a(1, "C:\\X.exe"),
            a(2, "c:\\x.exe"),
            a(3, ""),
            a(4, ""),
            a(5, "C:\\explorer.exe"),
            a(6, "ApplicationFrameHost.exe"),
            a(7, "ApplicationFrameHost.exe"),
        ];
        assert_eq!(grouped(raw.clone(), false), raw);
        let pins = vec!["C:\\X.exe".into()];
        let groups = grouped(ordered(&pins, &[], raw.clone()), true);
        assert!(groups.iter().any(App::explorer));
        assert_eq!(groups.len(), 6);
        assert_eq!(groups[0].members().count(), 2);
        let mut reversed = raw;
        reversed.reverse();
        assert_eq!(groups, grouped(ordered(&pins, &groups, reversed), true));
    }
    #[test]
    fn full_width_fills_work_area_and_keeps_buttons_centered() {
        let s = Settings {
            full: true,
            ..Settings::default()
        };
        let l = Layout::new(
            &s,
            RECT {
                left: 10,
                top: 0,
                right: 1930,
                bottom: 1080,
            },
            96,
            5,
        );
        assert_eq!((l.x, l.w, l.y + l.h), (10, 1920, 1080));
        let (_, x, w) = l.buttons.last().unwrap();
        assert!((l.buttons[0].1 - (l.w - x - w)).abs() <= 1);
    }
    #[test]
    fn zoom_has_no_overshoot_and_can_be_disabled() {
        let mut s = Settings {
            zoom: 50,
            ..Settings::default()
        };
        let l = Layout::new(
            &s,
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            96,
            2,
        );
        let p = POINT {
            x: l.x + l.buttons[0].1 + l.buttons[0].2 / 2,
            y: l.y + 10,
        };
        let mut motion = motion::Motion::default();
        for dt in [0.006, 0.017, 0.03].into_iter().cycle().take(100) {
            let old = motion.transform(0).0;
            motion.step(&l, &s, p, dt);
            assert!((old..=1.5).contains(&motion.transform(0).0));
        }
        assert_eq!(motion.transform(0).0, 1.5);
        s.magnify = false;
        for _ in 0..60 {
            motion.step(&l, &s, p, 0.016);
        }
        assert_eq!(motion.transform(0), (1., 0.));
    }
    #[test]
    fn layout_and_hit_testing() {
        for (width, dpi) in [(800, 192), (1280, 96), (1920, 144), (3840, 192)] {
            for height in [50, 64, 80] {
                for top in [true, false] {
                    let work = RECT {
                        left: 0,
                        top: 40,
                        right: width,
                        bottom: 1000,
                    };
                    let s = Settings {
                        height,
                        top,
                        ..Default::default()
                    };
                    let l = Layout::new(&s, work, dpi, 100);
                    assert!(l.x >= 0 && l.x + l.w <= width && l.y >= 40 && l.y + l.h <= 1000);
                    assert!(l.buttons.iter().any(|b| b.0 == More));
                    for &(id, x, w) in &l.buttons {
                        assert_eq!(
                            l.hit(POINT {
                                x: l.x + x + w / 2,
                                y: l.y + l.h / 2
                            }),
                            Some(id)
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn packaged_pin_tracks_version_changes() {
        let mut s = Settings::default();
        let old = r"C:\Program Files\WindowsApps\Example_1_x64__pub\app\Test.exe".to_string();
        let id = r"shell:AppsFolder\Example_pub!Test".to_owned();
        s.pins.push(old.clone());
        s.launchers.insert(old, id.clone());
        let next = r"C:\Program Files\WindowsApps\Example_2_x64__pub\app\Test.exe".to_owned();
        s.resolve_packages(&[App {
            hwnd: null_mut(),
            path: next.clone(),
            title: String::new(),
            others: vec![],
        }]);
        assert_eq!(s.pins[0], next);
        assert_eq!(s.launchers[&next], id);
    }
    #[test]
    fn partial_config_uses_defaults() {
        let s: Settings = serde_json::from_str(r#"{"radius":12}"#).unwrap();
        assert_eq!(s.height, 64);
        assert_eq!(s.radius, 12);
    }
}
mod media;
