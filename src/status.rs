use super::*;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use windows::Win32::{
    Foundation::HWND as Handle,
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationRangeValuePattern, TreeScope_Descendants,
        UIA_RangeValuePatternId,
    },
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub unread: u32,
    pub attention: bool,
    pub progress: Option<u8>,
}
impl Status {
    fn merge(&mut self, other: Self) {
        self.unread = self.unread.max(other.unread);
        self.attention |= other.attention;
        self.progress = match (self.progress, other.progress) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}
fn transfer(text: &str) -> bool {
    [
        "download",
        "upload",
        "copying",
        "moving",
        "transferring",
        "installing",
        "extracting",
        "complete",
        "remaining",
        "updating",
        "progress",
        "transferred",
    ]
    .iter()
    .any(|v| text.contains(v))
}
fn parse(label: &str) -> Status {
    let text = label.trim().to_lowercase();
    let mut value = Status::default();
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some((count, _)) = text.strip_prefix(open).and_then(|v| v.split_once(close)) {
            value.unread = count.trim_end_matches('+').parse().unwrap_or(0);
        }
    }
    for keyword in [
        "unread",
        "new message",
        "notification",
        "new mail",
        "mention",
    ] {
        if let Some((before, after)) = text.split_once(keyword) {
            let digits = before
                .trim_end()
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap_or("");
            let count = digits
                .parse()
                .or_else(|_| {
                    after
                        .strip_prefix('s')
                        .unwrap_or(after)
                        .trim_start_matches([' ', ':'])
                        .split(|c: char| !c.is_ascii_digit())
                        .next()
                        .unwrap_or("")
                        .parse()
                })
                .unwrap_or(0);
            value.unread = value.unread.max(count);
        }
    }
    if transfer(&text)
        && let Some((left, _)) = text.split_once('%')
    {
        let num = left
            .trim_end()
            .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
            .next()
            .unwrap_or("");
        if let Ok(n) = num.parse::<f32>()
            && (0.0..100.0).contains(&n)
        {
            value.progress = Some(n as u8);
        }
    }
    value
}
type Table = HashMap<usize, Status>;
type Request = Vec<(usize, String, String)>;
unsafe fn task_buttons(ui: &IUIAutomation) -> windows::core::Result<Vec<(String, String, Status)>> {
    let shell = tray::explorer_tray();
    if shell.is_null() {
        return Ok(vec![]);
    }
    let bridge = FindWindowExW(
        shell,
        null_mut(),
        wide("Windows.UI.Composition.DesktopWindowContentBridge").as_ptr(),
        null(),
    );
    if bridge.is_null() {
        return Ok(vec![]);
    }
    let root = ui.ElementFromHandle(Handle(bridge))?;
    let list = root.FindAll(TreeScope_Descendants, &ui.CreateTrueCondition()?)?;
    let mut result = vec![];
    for i in 0..list.Length()? {
        let Ok(el) = list.GetElement(i) else { continue };
        if !el
            .CurrentClassName()
            .is_ok_and(|v| v.to_string().contains("TaskListButton"))
        {
            continue;
        }
        let name = el.CurrentName().unwrap_or_default().to_string();
        let mut status = parse(&name);
        status.merge(parse(
            &el.CurrentItemStatus().unwrap_or_default().to_string(),
        ));
        if status == Status::default() {
            continue;
        }
        let id = el.CurrentAutomationId().unwrap_or_default().to_string();
        result.push((
            id.split_once(": ")
                .map_or(id.as_str(), |v| v.1)
                .to_lowercase(),
            name.split(" - ").next().unwrap_or("").to_lowercase(),
            status,
        ));
    }
    Ok(result)
}
fn is_progress_class(class: &str) -> bool {
    class.eq_ignore_ascii_case("msctls_progress32")
        || (class.starts_with("WindowsForms")
            && class
                .split('.')
                .nth(1)
                .is_some_and(|part| part.eq_ignore_ascii_case("msctls_progress32")))
}
unsafe extern "system" fn progress_child(h: HWND, param: LPARAM) -> i32 {
    let mut name = [0u16; 64];
    let len = GetClassNameW(h, name.as_mut_ptr(), 64);
    if len >= 17
        && is_progress_class(&String::from_utf16_lossy(&name[..len as usize]))
        && IsWindowVisible(h) != 0
    {
        *(param as *mut HWND) = h;
        return 0;
    }
    1
}
unsafe fn progress(ui: &IUIAutomation, h: HWND) -> Option<u8> {
    let mut control: HWND = null_mut();
    EnumChildWindows(h, Some(progress_child), (&raw mut control) as isize);
    if control.is_null() {
        return None;
    }
    use windows_sys::Win32::UI::Controls::{PBM_GETPOS, PBM_GETRANGE, PBS_MARQUEE};
    if GetWindowLongW(control, GWL_STYLE) as u32 & PBS_MARQUEE != 0 {
        return None;
    }
    // Only read scalar values from native progress bars. Never pass a cross-process pointer.
    let get = |message, which| {
        let mut result = 0;
        (SendMessageTimeoutW(
            control,
            message,
            which,
            0,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            60,
            &mut result,
        ) != 0)
            .then_some(result as i32 as f64)
    };
    if let (Some(lo), Some(hi), Some(position)) = (
        get(PBM_GETRANGE, 1),
        get(PBM_GETRANGE, 0),
        get(PBM_GETPOS, 0),
    ) && hi > lo
    {
        let ratio = (position - lo) / (hi - lo);
        return (ratio > 0. && ratio < 1.).then_some((100. * ratio).round().min(99.) as u8);
    }
    let element = ui.ElementFromHandle(Handle(control)).ok()?;
    let range: IUIAutomationRangeValuePattern =
        element.GetCurrentPatternAs(UIA_RangeValuePatternId).ok()?;
    let min = range.CurrentMinimum().ok()?;
    let ratio = (range.CurrentValue().ok()? - min) / (range.CurrentMaximum().ok()? - min);
    (0.0..1.0).contains(&ratio).then_some((100. * ratio) as u8)
}
unsafe fn read(ui: &IUIAutomation, request: Request) -> Table {
    let buttons = task_buttons(ui).unwrap_or_default();
    let mut table = Table::new();
    for (handle, path, launcher) in request {
        let hwnd = handle as HWND;
        if hwnd.is_null() || IsWindow(hwnd) == 0 {
            continue;
        }
        let app = App {
            hwnd,
            path,
            title: String::new(),
            others: vec![],
        };
        let mut status = Status::default();
        if !buttons.is_empty() {
            let id = app_menu::app_id(&app, &launcher)
                .unwrap_or_default()
                .to_lowercase();
            let file = app
                .path
                .rsplit(char::from(92))
                .next()
                .unwrap_or("")
                .to_lowercase();
            for (key, name, info) in &buttons {
                if !id.is_empty() && *key == id
                    || !file.is_empty()
                        && (key.rsplit(char::from(92)).next() == Some(&file)
                            || file.trim_end_matches(".exe") == name)
                {
                    status.merge(*info);
                }
            }
        }
        if status.progress.is_none() {
            status.progress = progress(ui, hwnd);
        }
        if status != Status::default() {
            table.insert(handle, status);
        }
    }
    table
}
pub struct Feed {
    tx: SyncSender<Request>,
    rx: Receiver<Table>,
    table: Table,
    flash: HashSet<usize>,
    pub message: u32,
    bar: HWND,
}
impl Feed {
    pub unsafe fn new(bar: HWND) -> Self {
        let (tx, input) = sync_channel(1);
        let (out, rx) = sync_channel(1);
        std::thread::spawn(move || {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            if let Ok(ui) =
                CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            {
                while let Ok(request) = input.recv() {
                    if out.send(read(&ui, request)).is_err() {
                        break;
                    }
                }
            }
            CoUninitialize();
        });
        let message = RegisterWindowMessageW(wide("SHELLHOOK").as_ptr());
        RegisterShellHookWindow(bar);
        Self {
            tx,
            rx,
            table: Table::new(),
            flash: HashSet::new(),
            message,
            bar,
        }
    }
    pub fn scan(&mut self, s: &Settings, apps: &[App]) {
        let mut request = vec![];
        for a in apps
            .iter()
            .flat_map(App::members)
            .filter(|a| !a.hwnd.is_null())
        {
            request.push((
                a.hwnd as usize,
                a.path.clone(),
                s.launchers.get(&a.path).unwrap_or(&a.path).clone(),
            ));
        }
        self.flash.retain(|id| request.iter().any(|t| t.0 == *id));
        if s.badges || s.progress {
            let _ = self.tx.try_send(request);
        }
    }
    pub fn flash(&mut self, h: usize) {
        self.flash.insert(h);
    }
    pub fn update(&mut self, active: HWND) -> bool {
        let mut changed = self.flash.remove(&(active as usize));
        if let Ok(table) = self.rx.try_recv() {
            changed |= table != self.table;
            self.table = table;
        }
        changed
    }
    pub fn for_app(&self, app: &App) -> Status {
        let mut value = Status::default();
        for a in app.members().filter(|a| !a.hwnd.is_null()) {
            let h = a.hwnd as usize;
            value.merge(parse(&a.title));
            if let Some(v) = self.table.get(&h) {
                value.merge(*v);
            }
            value.attention |= self.flash.contains(&h);
        }
        value
    }
}
impl Drop for Feed {
    fn drop(&mut self) {
        unsafe {
            DeregisterShellHookWindow(self.bar);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supports_wrapped_controls() {
        assert!(is_progress_class("msctls_progress32"));
        assert!(is_progress_class(
            "WindowsForms10.msctls_progress32.app.0.3eae4b2_r3_ad1"
        ));
        assert!(!is_progress_class("WindowsForms10.EDIT.app.0.3eae4b2"));
    }
    #[test]
    fn counts_are_not_window_counts() {
        assert_eq!(parse("(12) Mail").unread, 12);
        assert_eq!(parse("[3] Team").unread, 3);
        assert_eq!(
            parse("Chat - 2 running windows, 42 unread messages").unread,
            42
        );
        assert_eq!(parse("Browser - 2 running windows").unread, 0);
        assert_eq!(parse("notifications: 5").unread, 5);
    }
    #[test]
    fn recognizes_transfer_percentages_only() {
        assert_eq!(parse("48% complete").progress, Some(48));
        assert_eq!(parse("Downloading 81.7%").progress, Some(81));
        assert_eq!(parse("Volume 90%").progress, None);
        assert_eq!(parse("100% complete").progress, None);
        assert_eq!(parse("Transfer complete").progress, None);
    }
    #[test]
    fn group_keeps_unread_count_and_slowest_transfer() {
        let mut s = parse("(2) Email");
        s.merge(parse("Downloading 64%"));
        s.merge(parse("Downloading 31%"));
        s.merge(parse("2 unread messages"));
        assert_eq!(s.unread, 2);
        assert_eq!(s.progress, Some(31));
    }
}
