// Prism Files: a file explorer in Prism's style, run as its own process by
// `prism --files [folder]` so a slow drive never holds up the taskbar.
use super::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    os::windows::ffi::OsStrExt,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
use windows_sys::Win32::{
    Globalization::*, Storage::FileSystem::*, System::Time::*, UI::Controls::MARGINS,
};

mod actions;
pub(crate) mod custom;
mod draw;
mod flow;
mod input;
mod lock;
mod model;
mod ops;
mod shell;
pub(crate) mod store;
mod zip;
use draw::{Grid, Writer, inside};
use flow::{Flow, Rect};
use model::{Column, Entry, Groups, History, Location, ViewKind};
use paint::Image;

const WM_LISTED: u32 = WM_APP + 71;
const WM_ICONS: u32 = WM_APP + 72;
const WM_DONE: u32 = WM_APP + 73;
const WM_EDIT: u32 = WM_APP + 74;
const WM_REDRAW: u32 = WM_APP + 75;
const WM_PREVIEWED: u32 = WM_APP + 76;
const WM_LEAVE: u32 = 0x02A3;
const EM_SETSEL: u32 = 0xB1;
const EN_KILLFOCUS: u32 = 0x200;
const EN_CHANGE: u32 = 0x300;
const WATCH_TIMER: usize = 1;
const BOX_TIMER: usize = 2;
// The most results one search will collect.
const MOST_FOUND: usize = 5000;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Hit {
    #[default]
    None,
    Caption,
    Button(usize),
    Tab(usize),
    TabClose(usize),
    NewTab,
    Back,
    Forward,
    Up,
    Crumb(usize),
    Address,
    Search,
    More,
    Place(usize),
    Column(Column),
    // The line between two columns: which width it changes.
    Divider(usize),
    // On an item, where a drag moves it.
    Row(usize),
    // Beside an item's name, where a click selects but a drag draws a box.
    Space(usize),
    List,
    Scroll,
    Preview,
    // Opens the Files page of Prism Settings.
    Gear,
}

#[derive(Clone, PartialEq)]
enum Editing {
    Address,
    Search,
    Rename(PathBuf),
}

// What the mouse is doing while its button is down.
#[derive(Default)]
enum Drag {
    #[default]
    None,
    Scroll(i32),
    Column {
        which: usize,
        right: i32,
    },
    // Pressed on an item. `only` is the one to keep selected if this turns out
    // to be a click rather than a drag.
    Items {
        from: POINT,
        only: Option<usize>,
    },
    // A box over the items, in content coordinates.
    Box {
        from: (i32, i32),
        to: (i32, i32),
        base: Vec<bool>,
    },
}

struct Place {
    label: String,
    glyph: char,
    to: Location,
    section: &'static str,
    pinned: bool,
}

#[derive(Clone)]
enum MenuAt {
    Items,
    Background,
    Place(usize),
    Tab(usize),
}

// Things that may run other message loops, so they happen once the window's
// state is no longer borrowed.
enum Effect {
    Menu(MenuAt, POINT),
    Open(Vec<PathBuf>),
    Verb(&'static str, PathBuf),
    NewWindow(Location),
    Start(ops::Op),
    Clip(Vec<PathBuf>, bool),
    Paste(PathBuf),
    Text(String),
    Run(&'static str, String),
    Show(SHOW_WINDOW_CMD),
    Close,
    Destroy,
    // The flag says whether whatever takes them may move them.
    DragOut(Vec<PathBuf>, bool),
    WindowsMenu {
        items: Vec<PathBuf>,
        folder: Option<PathBuf>,
        // Opened on what is chosen in the list.
        listed: bool,
        at: POINT,
    },
    Eject(PathBuf),
    Format(PathBuf),
    EmptyBin,
    Purge(Vec<ops::Binned>),
}

#[derive(Clone, Copy)]
struct Space {
    free: u64,
    total: u64,
}
// Room left on the drive being looked at, and on each built-in drive.
#[derive(Default)]
struct Disks {
    here: Option<Space>,
    fixed: HashMap<PathBuf, Space>,
}
unsafe fn space(folder: &Path) -> Option<Space> {
    let (mut free, mut total) = (0u64, 0u64);
    let ok = GetDiskFreeSpaceExW(
        wide_path(folder).as_ptr(),
        &mut free,
        &mut total,
        null_mut(),
    );
    (ok != 0).then_some(Space { free, total })
}
unsafe fn disks(location: &Location) -> Disks {
    Disks {
        here: location.path().and_then(|p| space(p)),
        fixed: drives(false)
            .into_iter()
            .filter(|d| d.1 == 3)
            .filter_map(|d| space(&d.0).map(|s| (d.0, s)))
            .collect(),
    }
}

// What a listing thread sends back.
enum Arrival {
    Listed(Result<Vec<Entry>, String>, Disks),
    Found(Vec<Entry>),
    Searched { capped: bool },
}
// The tab and the request it answers.
type Listing = (u64, u64, Arrival);

struct Tab {
    id: u64,
    location: Location,
    history: History,
    entries: Vec<Entry>,
    // Positions in `entries`, filtered and sorted.
    view: Vec<usize>,
    groups: Groups,
    scroll: i32,
    focus: Option<usize>,
    anchor: usize,
    filter: String,
    error: Option<String>,
    loading: bool,
    generation: u64,
    // Items to select once they are listed.
    wanted: Vec<PathBuf>,
    rename_wanted: bool,
    message: Option<String>,
    room: Option<Space>,
    // Tells a search still running that nobody wants it any more.
    cancel: Arc<AtomicBool>,
}
impl Tab {
    fn new(id: u64, location: Location) -> Self {
        Self {
            id,
            location,
            history: History::default(),
            entries: Vec::new(),
            view: Vec::new(),
            groups: Vec::new(),
            scroll: 0,
            focus: None,
            anchor: 0,
            filter: String::new(),
            error: None,
            loading: false,
            generation: 0,
            wanted: Vec::new(),
            rename_wanted: false,
            message: None,
            room: None,
            cancel: Arc::default(),
        }
    }
}
impl Drop for Tab {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Files {
    s: Settings,
    fonts: Rc<paint::Fonts>,
    hwnd: HWND,
    grid: Grid,
    // The screen's own scaling, before the chosen size.
    dpi: f32,
    look: store::Look,
    writer: Writer,
    edit_font: HFONT,

    tabs: Vec<Tab>,
    current: usize,
    next_id: u64,
    // How things are listed, shared by every tab.
    sort: Column,
    descending: bool,
    hidden: bool,
    group: Option<Column>,
    // Where the current tab's items sit.
    flow: Flow,
    listings: (mpsc::Sender<Listing>, mpsc::Receiver<Listing>),

    places: Vec<Place>,
    pins: Vec<PathBuf>,
    side_scroll: i32,
    shaped: (i32, i32, i32),
    fixed: HashMap<PathBuf, Space>,
    crumbs: Vec<(Rect, Location)>,
    hover: Hit,
    pressed: Hit,
    drag: Drag,
    // Files being dragged over the window, and where they would land.
    dropping: Vec<PathBuf>,
    drop: Option<Hit>,
    editing: Option<(Editing, HWND)>,
    cut: HashSet<PathBuf>,
    typed: (String, Instant),

    icons: HashMap<String, Option<Image>>,
    kinds: HashMap<String, String>,
    icon_requests: mpsc::Sender<PathBuf>,
    icon_results: mpsc::Receiver<(PathBuf, isize)>,
    previewer: (mpsc::Sender<shell::Wanted>, mpsc::Receiver<shell::Made>),
    // Thumbnails with their size; nothing while one is being made.
    // Each with the file's modified time when it was asked for.
    pictures: HashMap<(PathBuf, i32), (u64, Option<(Image, i32, i32)>)>,
    texts: HashMap<PathBuf, (u64, Option<String>)>,

    watch: HANDLE,
    changed: bool,
    undo: Vec<(&'static str, ops::Undo)>,
    outcomes: (
        mpsc::Sender<(u64, ops::Outcome)>,
        mpsc::Receiver<(u64, ops::Outcome)>,
    ),
    working: usize,
    closing: bool,
}

thread_local! {
    static STATE: RefCell<Option<Files>> = const { RefCell::new(None) };
    static FRAME: RefCell<Option<(Vec<u8>, i32, i32)>> = const { RefCell::new(None) };
}

fn with<R>(run: impl FnOnce(&mut Files) -> R) -> Option<R> {
    STATE.with(|state| state.try_borrow_mut().ok()?.as_mut().map(run))
}

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
fn from_wide(units: &[u16]) -> String {
    let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn now_ticks() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| {
            (d.as_secs() + 11_644_473_600) * 10_000_000 + u64::from(d.subsec_nanos()) / 100
        })
}

// A file time in the user's own short date and time format.
fn when(ticks: u64) -> String {
    if ticks == 0 {
        return String::new();
    }
    unsafe {
        let ft = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut utc, mut local) = (zeroed(), zeroed());
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) == 0
        {
            return String::new();
        }
        let (mut date, mut time) = ([0u16; 64], [0u16; 64]);
        GetDateFormatEx(
            null(),
            DATE_SHORTDATE,
            &local,
            null(),
            date.as_mut_ptr(),
            date.len() as i32,
            null(),
        );
        GetTimeFormatEx(
            null(),
            TIME_NOSECONDS,
            &local,
            null(),
            time.as_mut_ptr(),
            time.len() as i32,
        );
        format!("{}  {}", from_wide(&date), from_wide(&time))
    }
}

// Every drive letter, with its type and a name for it.
unsafe fn drives(ask_all: bool) -> Vec<(PathBuf, u32, String)> {
    let mask = GetLogicalDrives();
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let letter = (b'A' + i) as char;
            let root = format!("{letter}:\\");
            let kind = GetDriveTypeW(wide(&root).as_ptr());
            let mut label = [0u16; 261];
            // Asking an empty or unreachable drive for its name can stall.
            if ask_all || kind == 3 {
                GetVolumeInformationW(
                    wide(&root).as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    0,
                );
            }
            let mut name = from_wide(&label);
            if name.is_empty() {
                name = match kind {
                    2 => "Removable drive",
                    4 => "Network drive",
                    5 => "DVD drive",
                    _ => "Local Disk",
                }
                .into();
            }
            (PathBuf::from(root), kind, format!("{name} ({letter}:)"))
        })
        .collect()
}
fn drive_glyph(kind: u32) -> char {
    match kind {
        2 => '\u{e88e}',
        4 => '\u{e8ce}',
        5 => '\u{e958}',
        _ => '\u{eda2}',
    }
}

unsafe fn computer() -> Vec<Entry> {
    drives(true)
        .into_iter()
        .map(|(root, _, name)| {
            let room = space(&root);
            Entry {
                name,
                path: root,
                dir: true,
                size: room.map_or(0, |r| r.total),
                free: room.map(|r| r.free),
                note: Some(room.map_or_else(|| "Not ready".into(), |r| model::size_text(r.free))),
                ..Default::default()
            }
        })
        .collect()
}

unsafe fn places(pins: &[PathBuf], look: &store::Look) -> Vec<Place> {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    let mut out = Vec::new();
    let mut add = |section, label: String, glyph, to, pinned| {
        out.push(Place {
            label,
            glyph,
            to,
            section,
            pinned,
        });
    };
    for (label, glyph, id) in [
        ("Home", '\u{e80f}', &FOLDERID_Profile),
        ("Desktop", '\u{e7f4}', &FOLDERID_Desktop),
        ("Documents", '\u{e8a5}', &FOLDERID_Documents),
        ("Downloads", '\u{e896}', &FOLDERID_Downloads),
        ("Pictures", '\u{e91b}', &FOLDERID_Pictures),
        ("Music", '\u{e8d6}', &FOLDERID_Music),
        ("Videos", '\u{e714}', &FOLDERID_Videos),
    ] {
        // Asking Windows finds folders that OneDrive or the user has moved.
        if let Ok(path) = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) {
            if let Ok(text) = path.to_string() {
                add(
                    "Places",
                    label.into(),
                    glyph,
                    Location::Folder(text.into()),
                    false,
                );
            }
            CoTaskMemFree(Some(path.0 as *const _));
        }
    }
    add(
        "Places",
        "Recent".into(),
        '\u{e823}',
        Location::Recent,
        false,
    );
    add(
        "Places",
        "Recycle Bin".into(),
        '\u{e74d}',
        Location::RecycleBin,
        false,
    );
    for pin in pins.iter().filter(|_| look.pinned) {
        let to = Location::Folder(pin.clone());
        add("Pinned", to.title(), '\u{e840}', to, true);
    }
    add(
        "This PC",
        "This PC".into(),
        '\u{e977}',
        Location::Computer,
        false,
    );
    for (root, kind, label) in drives(false).into_iter().filter(|_| look.drives) {
        add(
            "This PC",
            label,
            drive_glyph(kind),
            Location::Folder(root),
            false,
        );
    }
    add(
        "This PC",
        "Network".into(),
        '\u{e968}',
        Location::Network,
        false,
    );
    // Switched off by name. Pins and drives have switches of their own.
    out.retain(|p| {
        p.pinned
            || p.to.path().is_some_and(|path| path.parent().is_none())
            || !look.hidden_places.contains(&p.label)
    });
    out
}

// The icon and type name Windows gives a kind of file, without touching disk.
unsafe fn kind_of(extension: &str, dir: bool, size: i32) -> (Option<Image>, String) {
    let sample = if extension.is_empty() {
        "file".to_string()
    } else {
        format!("file.{extension}")
    };
    let mut info: SHFILEINFOW = zeroed();
    let attributes = if dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    SHGetFileInfoW(
        wide(&sample).as_ptr(),
        attributes,
        &mut info,
        size_of::<SHFILEINFOW>() as u32,
        SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | SHGFI_LARGEICON | SHGFI_TYPENAME,
    );
    let image = paint::icon_image(info.hIcon, size);
    if !info.hIcon.is_null() {
        DestroyIcon(info.hIcon);
    }
    (image, from_wide(&info.szTypeName))
}

// Programs, shortcuts and icon files each have a picture of their own, which
// means reading the file, so a second thread does it.
fn icon_worker(window: isize) -> (mpsc::Sender<PathBuf>, mpsc::Receiver<(PathBuf, isize)>) {
    let (ask, asked) = mpsc::channel::<PathBuf>();
    let (answer, answers) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        for path in asked {
            let mut info: SHFILEINFOW = zeroed();
            SHGetFileInfoW(
                wide_path(&path).as_ptr(),
                0,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if answer.send((path, info.hIcon as isize)).is_err() {
                break;
            }
            PostMessageW(window as HWND, WM_ICONS, 0, 0);
        }
    });
    (ask, answers)
}

// Walks a folder and everything in it for names holding the query.
fn search(
    root: &Path,
    query: &str,
    cancel: &AtomicBool,
    mut found: impl FnMut(Vec<Entry>),
) -> bool {
    let query = query.to_lowercase();
    let mut folders = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut batch = Vec::new();
    let mut total = 0;
    let mut sent = Instant::now();
    while let Some(folder) = folders.pop_front() {
        let Ok(items) = std::fs::read_dir(&folder) else {
            continue;
        };
        for item in items.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            let Ok(data) = item.metadata() else { continue };
            let name = item.file_name();
            // Links and junctions could lead round in circles.
            if data.is_dir() && !data.file_type().is_symlink() {
                folders.push_back(item.path());
            }
            if name.to_string_lossy().to_lowercase().contains(&query) {
                let mut entry = model::entry_of(item.path(), name, &data);
                let within = folder.strip_prefix(root).unwrap_or(&folder);
                entry.note = Some(within.to_string_lossy().into_owned());
                batch.push(entry);
                total += 1;
                if total >= MOST_FOUND {
                    found(batch);
                    return true;
                }
            }
        }
        if !batch.is_empty() && sent.elapsed().as_millis() > 150 {
            found(std::mem::take(&mut batch));
            sent = Instant::now();
        }
    }
    found(batch);
    false
}

// Recent folders that are still there, newest first.
fn recent() -> Vec<Entry> {
    store::read()
        .recent
        .into_iter()
        .filter_map(|path| {
            let data = std::fs::metadata(&path).ok()?;
            let name = path.file_name()?.to_os_string();
            let note = path.parent().map(|p| p.to_string_lossy().into_owned());
            let mut entry = model::entry_of(path, name, &data);
            entry.note = note;
            Some(entry)
        })
        .collect()
}

impl Files {
    unsafe fn new(
        s: Settings,
        fonts: Rc<paint::Fonts>,
        hwnd: HWND,
        k: f32,
        location: Location,
    ) -> Self {
        let saved = store::read();
        let dpi = k;
        let k = dpi * custom::SIZES[usize::from(saved.look.size).min(3)];
        let writer = Writer::new(k);
        let edit_font = writer.font;
        let mut grid = Grid {
            w: 0,
            h: 0,
            k,
            view: saved.view,
            preview: saved.preview,
            widths: saved.widths,
            row_height: 30.,
            side_width: 204.,
            shown: [true; 3],
            status: true,
            round: 1.,
        };
        grid.fit(&saved.look);
        let (icon_requests, icon_results) = icon_worker(hwnd as isize);
        Self {
            s,
            fonts,
            hwnd,
            grid,
            dpi,
            look: saved.look.clone(),
            writer,
            edit_font,
            tabs: vec![Tab::new(1, location)],
            current: 0,
            next_id: 2,
            sort: saved.sort,
            descending: saved.descending,
            hidden: saved.hidden,
            group: saved.group,
            flow: Flow::default(),
            listings: mpsc::channel(),
            places: places(&saved.pins, &saved.look),
            pins: saved.pins,
            side_scroll: 0,
            shaped: (0, 0, 0),
            fixed: HashMap::new(),
            crumbs: Vec::new(),
            hover: Hit::None,
            pressed: Hit::None,
            drag: Drag::None,
            dropping: Vec::new(),
            drop: None,
            editing: None,
            cut: HashSet::new(),
            typed: (String::new(), Instant::now()),
            icons: HashMap::new(),
            kinds: HashMap::new(),
            icon_requests,
            icon_results,
            previewer: shell::previewer(hwnd as isize, WM_PREVIEWED),
            pictures: HashMap::new(),
            texts: HashMap::new(),
            watch: INVALID_HANDLE_VALUE,
            changed: false,
            undo: Vec::new(),
            outcomes: mpsc::channel(),
            working: 0,
            closing: false,
        }
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }
    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.current]
    }
    fn location(&self) -> &Location {
        &self.tabs[self.current].location
    }
    fn say(&mut self, message: impl Into<String>) {
        self.tab_mut().message = Some(message.into());
    }
    // The entry at a position on screen.
    fn entry(&self, at: usize) -> Option<&Entry> {
        let tab = self.tab();
        tab.view.get(at).map(|&i| &tab.entries[i])
    }

    // A row's icon and type name.
    unsafe fn looks(&mut self, index: usize) -> (Option<Image>, String) {
        let entry = &self.tabs[self.current].entries[index];
        let extension = entry.extension();
        let key = if entry.dir {
            "\\dir".to_string()
        } else {
            format!(".{extension}")
        };
        let drive = entry.path.parent().is_none() && entry.dir;
        let own = drive || matches!(extension.as_str(), "exe" | "lnk" | "ico");
        let path = entry.path.clone();
        let dir = entry.dir;
        if !self.kinds.contains_key(&key) {
            let (icon, kind) = kind_of(&extension, dir, self.grid.px(32.));
            self.icons.insert(key.clone(), icon);
            self.kinds.insert(key.clone(), kind);
        }
        let kind = self.kinds[&key].clone();
        if own {
            let full = path.to_string_lossy().into_owned();
            match self.icons.get(&full) {
                Some(Some(icon)) => return (Some(icon.clone()), kind),
                Some(None) => {}
                None => {
                    self.icons.insert(full, None);
                    let _ = self.icon_requests.send(path);
                }
            }
        }
        (self.icons[&key].clone(), kind)
    }

    // A thumbnail, asked for the first time it is wanted.
    fn picture(
        &mut self,
        path: &Path,
        size: i32,
        online_only: bool,
        modified: u64,
    ) -> Option<(Image, i32, i32)> {
        let key = (path.to_path_buf(), size);
        if let Some((seen, made)) = self.pictures.get(&key)
            && *seen == modified
        {
            return made.clone();
        }
        // Enough for several screens; past that, start again.
        if self.pictures.len() > 500 {
            self.pictures.clear();
        }
        // A changed file shows its old picture until the new one is made.
        let old = self.pictures.remove(&key).and_then(|p| p.1);
        self.pictures.insert(key, (modified, old.clone()));
        let _ = self.previewer.0.send(shell::Wanted::Picture {
            path: path.into(),
            size,
            // Making a thumbnail would download an online-only file.
            icon_only: online_only,
        });
        old
    }

    fn receive_previews(&mut self) {
        while let Ok(made) = self.previewer.1.try_recv() {
            match made {
                shell::Made::Picture { path, size, pixels } => {
                    let image = pixels.map(|(w, h, data)| {
                        let mut image = Image::blank(w, h);
                        image.data = data;
                        (image, w, h)
                    });
                    if let Some(slot) = self.pictures.get_mut(&(path, size)) {
                        slot.1 = image;
                    }
                }
                shell::Made::Text(path, text) => {
                    if let Some(slot) = self.texts.get_mut(&path) {
                        slot.1 = Some(text);
                    }
                }
            }
        }
    }

    unsafe fn redraw(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        self.shape();
        let image = self.draw();
        let (w, h) = (self.grid.w, self.grid.h);
        FRAME.set(Some((image.data, w, h)));
        InvalidateRect(self.hwnd, null(), 0);
    }

    fn status(&self) -> String {
        let tab = self.tab();
        if let Some(message) = &tab.message {
            return message.clone();
        }
        if matches!(self.editing, Some((Editing::Search, _))) && tab.location.path().is_some() {
            return "Press Enter to search inside folders too.".into();
        }
        if tab.error.is_some() || tab.loading && tab.view.is_empty() {
            return String::new();
        }
        let n = tab.view.len();
        let mut text = format!("{n} item{}", if n == 1 { "" } else { "s" });
        let chosen: Vec<&Entry> = tab
            .view
            .iter()
            .map(|&i| &tab.entries[i])
            .filter(|e| e.selected)
            .collect();
        if !chosen.is_empty() {
            text += &format!("     {} selected", chosen.len());
            if chosen.iter().all(|e| !e.dir) {
                let total = chosen.iter().map(|e| e.size).sum();
                text += &format!(", {}", model::size_text(total));
            }
        }
        if tab.loading {
            text += "     Searching…";
        }
        if self.working > 0 {
            text += "     Working…";
        }
        text
    }

    unsafe fn watch(&mut self) {
        if self.watch != INVALID_HANDLE_VALUE {
            FindCloseChangeNotification(self.watch);
            self.watch = INVALID_HANDLE_VALUE;
        }
        let Some(path) = self.location().path() else {
            return;
        };
        let Some(root) = path.ancestors().last() else {
            return;
        };
        // Holding a handle would stop a removable drive being ejected.
        if GetDriveTypeW(wide_path(root).as_ptr()) != 3 {
            return;
        }
        self.watch = FindFirstChangeNotificationW(
            wide_path(path).as_ptr(),
            0,
            FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE,
        );
    }

    // Reads the current location on another thread.
    unsafe fn load(&mut self) {
        self.changed = false;
        let window = self.hwnd as isize;
        let sender = self.listings.0.clone();
        let tab = &mut self.tabs[self.current];
        tab.generation += 1;
        tab.loading = true;
        tab.cancel.store(true, Ordering::Relaxed);
        tab.cancel = Arc::default();
        let (id, generation) = (tab.id, tab.generation);
        let cancel = tab.cancel.clone();
        let location = tab.location.clone();
        // Results pile up as they are found, so a new search starts empty.
        if matches!(location, Location::Search { .. }) {
            tab.entries.clear();
            tab.view.clear();
            tab.focus = None;
        }
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            let send = |arrival| {
                if sender.send((id, generation, arrival)).is_ok() {
                    unsafe { PostMessageW(window as HWND, WM_LISTED, 0, 0) };
                }
            };
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let result = match &location {
                Location::Computer => Ok(unsafe { computer() }),
                Location::Folder(path) => model::list(path),
                Location::RecycleBin => Ok(shell::recycle_bin()),
                Location::Network | Location::Server(_) => unsafe { shell::network(&location) },
                Location::Recent => Ok(recent()),
                Location::Search { root, query } => {
                    let capped = search(root, query, &cancel, |batch| {
                        send(Arrival::Found(batch));
                    });
                    if !cancel.load(Ordering::Relaxed) {
                        send(Arrival::Searched { capped });
                    }
                    return;
                }
            };
            send(Arrival::Listed(result, unsafe { disks(&location) }));
        });
    }

    unsafe fn arrive(&mut self) {
        while let Ok((id, generation, arrival)) = self.listings.1.try_recv() {
            let Some(at) = self
                .tabs
                .iter()
                .position(|t| t.id == id && t.generation == generation)
            else {
                continue;
            };
            let active = at == self.current;
            // What was selected and in focus stays so across a refresh.
            let tab = &mut self.tabs[at];
            let mut select: HashSet<PathBuf> = tab
                .entries
                .iter()
                .filter(|e| e.selected)
                .map(|e| e.path.clone())
                .collect();
            let wanted = !tab.wanted.is_empty();
            if wanted {
                select = tab.wanted.iter().cloned().collect();
            }
            let focused = tab
                .focus
                .and_then(|f| tab.view.get(f))
                .map(|&i| tab.entries[i].path.clone());
            let finished = !matches!(arrival, Arrival::Found(_));
            match arrival {
                Arrival::Listed(result, disks) => {
                    tab.loading = false;
                    tab.room = disks.here;
                    self.fixed = disks.fixed;
                    let tab = &mut self.tabs[at];
                    match result {
                        Ok(entries) => {
                            tab.entries = entries;
                            tab.error = None;
                        }
                        Err(error) => {
                            tab.entries = Vec::new();
                            tab.error = Some(error);
                        }
                    }
                }
                Arrival::Found(batch) => tab.entries.extend(batch),
                Arrival::Searched { capped } => {
                    tab.loading = false;
                    if capped {
                        tab.message = Some(format!("Showing the first {MOST_FOUND} found."));
                    }
                }
            }
            let tab = &mut self.tabs[at];
            for e in &mut tab.entries {
                e.selected = select.contains(&e.path);
            }
            tab.focus = None;
            self.sort_tab(at);
            let tab = &mut self.tabs[at];
            tab.focus = tab.view.iter().position(|&i| {
                let e = &tab.entries[i];
                if wanted {
                    e.selected
                } else {
                    Some(&e.path) == focused.as_ref()
                }
            });
            let found = wanted && tab.focus.is_some();
            if finished {
                tab.wanted.clear();
            }
            let rename = found && std::mem::take(&mut tab.rename_wanted);
            if active {
                self.relayout();
                if found && let Some(focus) = self.tab().focus {
                    self.tab_mut().anchor = focus;
                    self.reveal(focus);
                    if rename {
                        self.begin_rename();
                    }
                }
            }
        }
    }

    // Sorts and filters one tab. What can't be seen is never left selected, so
    // no action can reach an item that is off the list.
    fn sort_tab(&mut self, at: usize) {
        let now = now_ticks();
        let (sort, descending, group, hidden) =
            (self.sort, self.descending, self.group, self.hidden);
        let tab = &mut self.tabs[at];
        let focused = tab
            .focus
            .and_then(|f| tab.view.get(f))
            .copied()
            .filter(|&i| i < tab.entries.len());
        let computer = tab.location == Location::Computer;
        let recent = tab.location == Location::Recent;
        let fixed = computer || recent || matches!(tab.location, Location::Network);
        let order = model::Order {
            column: if computer { Column::Name } else { sort },
            descending: !computer && descending,
            group: if computer { None } else { group },
            hidden: hidden || tab.location == Location::RecycleBin,
            filter: &tab.filter,
            keep: recent,
            now,
        };
        (tab.view, tab.groups) = model::arrange(&tab.entries, &order);
        // This PC lists drives by letter whatever the folder sort is.
        if computer {
            tab.view.sort_by_key(|&i| tab.entries[i].path.clone());
        }
        let _ = fixed;
        let shown: HashSet<usize> = tab.view.iter().copied().collect();
        for (i, e) in tab.entries.iter_mut().enumerate() {
            e.selected &= shown.contains(&i);
        }
        tab.focus = focused.and_then(|i| tab.view.iter().position(|&v| v == i));
        tab.anchor = tab.anchor.min(tab.view.len().saturating_sub(1));
    }
    fn arrange(&mut self) {
        self.sort_tab(self.current);
        self.relayout();
    }

    // Works out where the current tab's items sit.
    fn relayout(&mut self) {
        let tab = &self.tabs[self.current];
        self.flow = flow::flow(tab.view.len(), &tab.groups, &self.grid.shape());
        let most = self.most_scroll();
        let tab = self.tab_mut();
        tab.scroll = tab.scroll.clamp(0, most);
    }
    fn most_scroll(&self) -> i32 {
        (self.flow.height + self.grid.px(4.) - self.grid.list()[3]).max(0)
    }
    fn reveal(&mut self, at: usize) {
        let height = self.grid.list()[3] - self.grid.px(4.);
        let most = self.most_scroll();
        let to = self.flow.reveal(at, self.tab().scroll, height);
        self.tab_mut().scroll = to.clamp(0, most);
    }
    fn scroll(&mut self, by: i32) {
        let most = self.most_scroll();
        let tab = self.tab_mut();
        tab.scroll = (tab.scroll + by).clamp(0, most);
    }

    unsafe fn title(&self) {
        let title = format!("{} — Prism Files", self.location().title());
        SetWindowTextW(self.hwnd, wide(&title).as_ptr());
    }

    unsafe fn go(&mut self, to: Location, remember: bool) {
        self.end_edit(false);
        let tab = self.tab_mut();
        if remember && to != tab.location {
            let from = tab.location.clone();
            tab.history.visit(from);
        }
        tab.location = to;
        tab.entries.clear();
        tab.view.clear();
        tab.groups.clear();
        tab.wanted.clear();
        tab.rename_wanted = false;
        tab.scroll = 0;
        tab.focus = None;
        tab.filter.clear();
        tab.error = None;
        tab.message = None;
        tab.room = None;
        self.hover = Hit::None;
        self.relayout();
        self.title();
        self.watch();
        if !self.hwnd.is_null()
            && let Some(path) = self.location().path()
        {
            store::visited(path);
        }
        self.load();
    }
    unsafe fn back(&mut self) {
        let tab = self.tab_mut();
        let now = tab.location.clone();
        if let Some(to) = tab.history.back(&now) {
            self.go(to, false);
        }
    }
    unsafe fn forward(&mut self) {
        let tab = self.tab_mut();
        let now = tab.location.clone();
        if let Some(to) = tab.history.forward(&now) {
            self.go(to, false);
        }
    }
    unsafe fn up(&mut self) {
        if let Some(to) = self.location().parent() {
            let from = self.location().path().map(Path::to_path_buf);
            self.go(to, true);
            // Leave the folder just left selected, to find the way back.
            self.tab_mut().wanted.extend(from);
        }
    }

    unsafe fn switch_tab(&mut self, to: usize) {
        if to >= self.tabs.len() {
            return;
        }
        self.end_edit(false);
        self.current = to;
        self.hover = Hit::None;
        self.drag = Drag::None;
        self.relayout();
        self.title();
        self.watch();
        // Read again, in case things changed while it was out of sight. A
        // search keeps what it has.
        if !matches!(self.location(), Location::Search { .. }) && !self.tab().loading {
            self.load();
        }
    }
    unsafe fn new_tab(&mut self, to: Location, front: bool) {
        if self.tabs.len() >= 12 {
            self.say("That is as many tabs as fit.");
            return;
        }
        self.end_edit(false);
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.insert(self.current + 1, Tab::new(id, to.clone()));
        let before = self.current;
        self.current += 1;
        self.go(to, false);
        if !front {
            self.current = before;
            self.relayout();
            self.title();
            self.watch();
        }
    }
    unsafe fn close_tab(&mut self, at: usize, out: &mut Vec<Effect>) {
        if at >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            out.push(Effect::Close);
            return;
        }
        self.end_edit(false);
        self.tabs.remove(at);
        if at < self.current {
            self.current -= 1;
        } else if at == self.current {
            self.switch_tab(self.current.min(self.tabs.len() - 1));
        }
    }

    // Pins, drives and the look can have changed in another window.
    unsafe fn refresh_places(&mut self) {
        let saved = store::read();
        self.pins = saved.pins;
        self.places = places(&self.pins, &self.look);
        if saved.look != self.look {
            self.restyle(saved.look);
        }
    }
    fn palette(&self) -> draw::Palette {
        let accent = self.look.accent.unwrap_or(self.s.style.accent);
        let mut palette = draw::palette(self.look.theme, accent);
        // The dark theme takes shades of the bar's colour, deepest behind the files.
        if self.look.theme == 0 {
            let surface = self.s.surface();
            palette.back = surface;
            palette.field = self.s.card();
        }
        palette
    }

    unsafe fn selected(&self) -> Vec<PathBuf> {
        let tab = self.tab();
        tab.view
            .iter()
            .map(|&i| &tab.entries[i])
            .filter(|e| e.selected)
            .map(|e| e.path.clone())
            .collect()
    }
    fn clear_selection(&mut self) {
        for e in &mut self.tab_mut().entries {
            e.selected = false;
        }
    }
    fn click_row(&mut self, at: usize, ctrl: bool, shift: bool) {
        if at >= self.tab().view.len() {
            return;
        }
        if shift {
            if !ctrl {
                self.clear_selection();
            }
            let tab = self.tab_mut();
            let (from, to) = (tab.anchor.min(at), tab.anchor.max(at));
            for &i in &tab.view[from..=to] {
                tab.entries[i].selected = true;
            }
        } else if ctrl {
            let tab = self.tab_mut();
            let e = &mut tab.entries[tab.view[at]];
            e.selected = !e.selected;
            tab.anchor = at;
        } else {
            self.clear_selection();
            let tab = self.tab_mut();
            tab.entries[tab.view[at]].selected = true;
            tab.anchor = at;
        }
        self.tab_mut().focus = Some(at);
    }

    unsafe fn remember(&self) {
        let mut placement: WINDOWPLACEMENT = zeroed();
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(self.hwnd, &mut placement);
        let r = placement.rcNormalPosition;
        let maximized = IsZoomed(self.hwnd) != 0;
        // Pins and recent folders are left as the file has them, since another
        // window may have added to them.
        store::update(|saved| {
            saved.bounds = Some([r.left, r.top, r.right - r.left, r.bottom - r.top]);
            saved.maximized = maximized;
            saved.sort = self.sort;
            saved.descending = self.descending;
            saved.hidden = self.hidden;
            saved.view = self.grid.view;
            saved.group = self.group;
            saved.widths = self.grid.widths;
            saved.preview = self.grid.preview;
        });
    }
}

// Posted to open windows when Settings changes how Files looks.
pub const RELOAD: u32 = WM_APP + 70;

// Tells every open Files window to read the choices again.
pub unsafe fn reload_all() {
    let class = wide("PrismFiles");
    let mut h = null_mut();
    loop {
        h = FindWindowExW(null_mut(), h, class.as_ptr(), null());
        if h.is_null() {
            return;
        }
        PostMessageW(h, RELOAD, 0, 0);
    }
}

// Everything about Files is changed in Prism Settings, which the bar owns.
unsafe fn open_settings() {
    if lock::on() {
        return;
    }
    let bar = FindWindowW(wide("PrismGlassTaskbar").as_ptr(), null());
    if bar.is_null() {
        // Without a running bar, starting Prism opens the page.
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .arg("--files-settings")
                .spawn();
        }
        return;
    }
    let mut process = 0;
    GetWindowThreadProcessId(bar, &mut process);
    AllowSetForegroundWindow(process);
    PostMessageW(bar, crate::OPEN_FILES_SETTINGS, 0, 0);
}

// Opens a new Files window as a process of its own.
pub fn spawn(folder: Option<&Path>) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::process::Command::new(exe);
    command.arg("--files");
    if let Some(folder) = folder {
        command.arg(folder);
    }
    command.spawn().is_ok()
}

// The thickness of the resize border Windows would have drawn.
unsafe fn border(hwnd: HWND) -> i32 {
    let dpi = GetDpiForWindow(hwnd);
    GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let owner = windows::Win32::Foundation::HWND(hwnd);
    let (wp, lp) = (
        windows::Win32::Foundation::WPARAM(w),
        windows::Win32::Foundation::LPARAM(l),
    );
    if let Some(result) = shell::menu_message(owner, msg, wp, lp) {
        return result.0;
    }
    match msg {
        // Keep Windows' resize, snap and maximize, without its title bar.
        WM_NCCALCSIZE if w != 0 => {
            let params = &mut *(l as *mut NCCALCSIZE_PARAMS);
            let top = params.rgrc[0].top;
            let result = DefWindowProcW(hwnd, msg, w, l);
            params.rgrc[0].top = top + if IsZoomed(hwnd) != 0 { border(hwnd) } else { 0 };
            result
        }
        WM_NCHITTEST => {
            let result = DefWindowProcW(hwnd, msg, w, l);
            if result != HTCLIENT as isize {
                return result;
            }
            let mut p = POINT {
                x: (l & 0xffff) as u16 as i16 as i32,
                y: (l >> 16) as u16 as i16 as i32,
            };
            ScreenToClient(hwnd, &mut p);
            let mut r: RECT = zeroed();
            GetClientRect(hwnd, &mut r);
            let edge = border(hwnd).min(8);
            if IsZoomed(hwnd) == 0 && p.y < edge {
                return if p.x < edge * 2 {
                    HTTOPLEFT
                } else if p.x >= r.right - edge * 2 {
                    HTTOPRIGHT
                } else {
                    HTTOP
                } as isize;
            }
            match with(|f| f.hit(p)) {
                Some(Hit::Caption) => HTCAPTION as isize,
                _ => result,
            }
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            FRAME.with_borrow(|frame| {
                let Some((data, width, height)) = frame else {
                    return;
                };
                let mut info: BITMAPINFO = zeroed();
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = *width;
                info.bmiHeader.biHeight = -*height;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                SetDIBitsToDevice(
                    dc,
                    0,
                    0,
                    *width as u32,
                    *height as u32,
                    0,
                    0,
                    0,
                    *height as u32,
                    data.as_ptr().cast(),
                    &info,
                    DIB_RGB_COLORS,
                );
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CTLCOLOREDIT => {
            let (text, field, brush) = EDIT_COLOURS.get();
            let dc = w as HDC;
            SetTextColor(dc, text);
            SetBkColor(dc, field);
            brush as isize
        }
        // Sent while the state may be in use, so handled on the next turn.
        WM_COMMAND => {
            let code = (w >> 16) as u32 & 0xffff;
            if l != 0 && matches!(code, EN_CHANGE | EN_KILLFOCUS) {
                PostMessageW(hwnd, WM_EDIT, code as usize, l);
            }
            0
        }
        WM_GETMINMAXINFO => {
            // A bigger size setting needs a bigger smallest window.
            let k = with(|f| f.grid.k).unwrap_or(GetDpiForWindow(hwnd) as f32 / 96.);
            let info = &mut *(l as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT {
                x: (780. * k) as i32,
                y: (500. * k) as i32,
            };
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => {
            if msg == WM_DPICHANGED {
                with(|f| f.message(msg, w, l));
                let r = &*(l as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                with(|f| f.dress());
                return 0;
            }
            match with(|f| f.message(msg, w, l).map(|e| (e, f.fonts.clone()))) {
                Some(Some((effects, fonts))) => {
                    for effect in effects {
                        actions::perform(hwnd, effect, &fonts);
                    }
                    0
                }
                Some(None) => DefWindowProcW(hwnd, msg, w, l),
                None => {
                    if msg == WM_SIZE {
                        PostMessageW(hwnd, WM_SIZE, w, l);
                    } else if matches!(
                        msg,
                        WM_LISTED | WM_ICONS | WM_DONE | WM_PREVIEWED | WM_CLOSE
                    ) {
                        PostMessageW(hwnd, msg, w, l);
                        return 0;
                    }
                    DefWindowProcW(hwnd, msg, w, l)
                }
            }
        }
    }
}
fn colorref(c: [u8; 3]) -> u32 {
    c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
}

thread_local! {
    // The text box's text and background, with a brush of the latter.
    static EDIT_COLOURS: std::cell::Cell<(u32, u32, HBRUSH)> =
        const { std::cell::Cell::new((0, 0, null_mut())) };
}
unsafe fn set_edit_colours(text: [u8; 3], field: [u8; 3]) {
    let old = EDIT_COLOURS.get().2;
    let brush = CreateSolidBrush(colorref(field));
    EDIT_COLOURS.set((colorref(text), colorref(field), brush));
    if !old.is_null() {
        DeleteObject(old);
    }
}

pub unsafe fn run(s: Settings, fonts: paint::Fonts, folder: Option<PathBuf>) {
    use windows::Win32::System::Ole::OleInitialize;
    let _ = OleInitialize(None);
    let class = wide("PrismFiles");
    let instance = GetModuleHandleW(null());
    let mut wc: WNDCLASSW = zeroed();
    wc.lpfnWndProc = Some(proc);
    wc.hInstance = instance;
    wc.lpszClassName = class.as_ptr();
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    wc.style = CS_DBLCLKS;
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        wide("Prism Files").as_ptr(),
        // No system menu, so Windows draws no buttons over ours.
        WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    for (which, flags) in [(ICON_BIG, SHGSI_LARGEICON), (ICON_SMALL, SHGSI_SMALLICON)] {
        let mut info: SHSTOCKICONINFO = zeroed();
        info.cbSize = size_of::<SHSTOCKICONINFO>() as u32;
        if SHGetStockIconInfo(SIID_FOLDER, SHGSI_ICON | flags, &mut info) >= 0 {
            SendMessageW(hwnd, WM_SETICON, which as usize, info.hIcon as isize);
        }
    }

    let k = GetDpiForWindow(hwnd) as f32 / 96.;
    let saved = store::read();
    // Use the last place and size, if a screen still covers it.
    let kept = saved.bounds.filter(|b| {
        let r = RECT {
            left: b[0],
            top: b[1],
            right: b[0] + b[2],
            bottom: b[1] + b[3],
        };
        !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_null()
    });
    let [x, y, w, h] = kept.unwrap_or_else(|| {
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
        let w = ((1040. * k) as i32).min(work.right - work.left);
        let h = ((680. * k) as i32).min(work.bottom - work.top);
        [
            (work.left + work.right - w) / 2,
            (work.top + work.bottom - h) / 2,
            w,
            h,
        ]
    });

    // A folder, a name such as "This PC", or a file to show in its folder.
    let file = folder.clone().filter(|f| f.is_file());
    let folder = file
        .as_ref()
        .and_then(|f| f.parent())
        .map(Path::to_path_buf)
        .or(folder);
    let start = folder
        .map(|f| {
            let text = f.to_string_lossy().into_owned();
            match model::typed(&text, |_| None) {
                Some(Location::Folder(_)) | None => Location::Folder(f),
                Some(other) => other,
            }
        })
        .or_else(|| Files::start_place(&saved))
        .unwrap_or(Location::Computer);
    let start = lock::root()
        .filter(|_| !matches!(&start, Location::Folder(p) if lock::allows(p)))
        .map_or(start, |root| {
            Location::Folder(PathBuf::from(
                root.to_string_lossy().trim_start_matches(r"\\?\"),
            ))
        });
    let fonts = Rc::new(fonts);
    let state = Files::new(s, fonts, hwnd, k, start.clone());
    STATE.set(Some(state));
    with(|f| f.dress());
    with(|f| f.go(start, false));
    if let Some(file) = file {
        with(|f| f.tab_mut().wanted = vec![file]);
    }
    let drop_target = actions::accept_drops(hwnd);
    let show = if saved.maximized {
        SW_SHOWMAXIMIZED
    } else {
        SW_SHOWNORMAL
    };
    let frame = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
    SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, frame);
    if kept.is_some() {
        // Saved bounds leave out the taskbar's strip, as this call expects;
        // moving the window there directly would creep up each time.
        let mut placement: WINDOWPLACEMENT = zeroed();
        placement.length = size_of::<WINDOWPLACEMENT>() as u32;
        placement.showCmd = show as u32;
        placement.rcNormalPosition = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        SetWindowPlacement(hwnd, &placement);
    } else {
        SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER);
        ShowWindow(hwnd, show);
    }
    SetForegroundWindow(hwnd);
    let front = GetForegroundWindow();
    if front != hwnd {
        // Opened for another program's folder, Windows keeps us behind it
        // unless we share that window's input for a moment.
        use windows_sys::Win32::{
            System::Threading::{AttachThreadInput, GetCurrentThreadId},
            UI::WindowsAndMessaging::BringWindowToTop,
        };
        let other = GetWindowThreadProcessId(front, null_mut());
        AttachThreadInput(GetCurrentThreadId(), other, 1);
        SetForegroundWindow(hwnd);
        BringWindowToTop(hwnd);
        AttachThreadInput(GetCurrentThreadId(), other, 0);
    }
    SetTimer(hwnd, WATCH_TIMER, 700, None);

    let mut msg: MSG = zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        // Enter and Escape end whatever is being typed.
        if msg.message == WM_KEYDOWN
            && matches!(msg.wParam as u16, VK_RETURN | VK_ESCAPE)
            && with(|f| f.editing.as_ref().is_some_and(|e| e.1 == msg.hwnd)) == Some(true)
        {
            PostMessageW(hwnd, WM_EDIT, msg.wParam, msg.hwnd as isize);
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    drop(drop_target);
    STATE.set(None);
}

// Offscreen check of the window with made-up contents.
pub unsafe fn preview(s: &Settings, fonts: paint::Fonts, path: &str, glass: &str) {
    let fonts = Rc::new(fonts);
    for (out, on) in [(path, false), (glass, true)] {
        let mut s = s.clone();
        s.liquid_glass = Some(on);
        let start = Location::Folder(r"C:\Users\You\Documents".into());
        let mut f = Files::new(s, fonts.clone(), null_mut(), 1., start);
        (f.grid.w, f.grid.h) = (1040, 640);
        f.grid.view = ViewKind::Details;
        f.grid.preview = false;
        f.grid.widths = [170, 150, 90];
        (f.sort, f.descending, f.hidden, f.group) = (Column::Name, false, false, None);
        f.restyle(store::Look::default());
        f.places = places(
            &[
                r"C:\Users\You\Projects".into(),
                r"C:\Users\You\School".into(),
            ],
            &f.look,
        );
        let day = 864_000_000_000u64;
        let now = now_ticks();
        let entries: Vec<Entry> = [
            ("Projects", true, 0, 1),
            ("Photos from the trip", true, 0, 9),
            ("notes & ideas.txt", false, 1_830, 0),
            ("履歴書 – résumé.pdf", false, 482_113, 3),
            ("holiday.jpg", false, 3_904_552, 12),
            ("a very long file name that keeps going well past the width of the name column so it has to be cut off.docx", false, 92_160, 2),
            ("setup.exe", false, 84_002_304, 30),
            ("backup.zip", false, 1_610_612_736, 45),
        ]
        .into_iter()
        .map(|(name, dir, size, age)| Entry {
            name: name.into(),
            path: PathBuf::from(r"C:\Users\You\Documents").join(name),
            dir,
            size,
            modified: now - age * day,
            attributes: if name == "holiday.jpg" { 0x0040_0000 } else { 0 },
            ..Default::default()
        })
        .collect();
        f.tab_mut().entries = entries.clone();
        f.tabs.push(Tab::new(
            9,
            Location::Folder(r"C:\Users\You\Pictures".into()),
        ));
        f.arrange();
        f.click_row(2, false, false);
        f.click_row(3, true, false);
        f.hover = Hit::Row(5);
        // Only C:, so a picture never shows this PC's own drive names.
        f.places.retain(|p| {
            p.to.path()
                .is_none_or(|p| p.parent().is_some() || p == Path::new("C:\\"))
        });
        // Made-up drive sizes.
        let gb = 1u64 << 30;
        let room = |i: usize| {
            let (free, total) = [(210, 931), (38, 476), (1_400, 1_863)][i % 3];
            Space {
                free: free * gb,
                total: total * gb,
            }
        };
        let roots: Vec<PathBuf> = f
            .places
            .iter()
            .filter_map(|p| p.to.path())
            .filter(|p| p.parent().is_none())
            .map(Path::to_path_buf)
            .collect();
        for (i, root) in roots.into_iter().enumerate() {
            f.fixed.insert(root, room(i));
        }
        f.tab_mut().room = Some(room(0));
        f.draw().save(out);
        if on {
            continue;
        }

        // The light and black themes with other choices.
        let pins = [PathBuf::from(r"C:\Users\You\Projects")];
        let look = store::Look {
            theme: 2,
            rows: 2,
            corners: 2,
            side: 0,
            extensions: false,
            columns: [true, false, true],
            hidden_places: vec!["Music".into(), "Videos".into(), "Network".into()],
            ..Default::default()
        };
        f.restyle(look);
        f.places = places(&pins, &f.look);
        f.draw().save(&out.replace(".png", "-light.png"));
        f.restyle(store::Look {
            theme: 1,
            size: 2,
            accent: Some([255, 166, 90]),
            status: false,
            ..Default::default()
        });
        f.say("A message still shows without the status bar.");
        f.draw().save(&out.replace(".png", "-black.png"));
        f.tab_mut().message = None;
        f.restyle(store::Look::default());
        f.places = places(&pins, &f.look);

        // Large icons, grouped by type, with the preview pane.
        f.grid.view = ViewKind::Large;
        f.grid.preview = true;
        f.group = Some(Column::Kind);
        f.hover = Hit::None;
        f.arrange();
        f.click_row(1, false, false);
        f.draw().save(&out.replace(".png", "-icons.png"));

        // Small icons with a box being drawn over them.
        f.grid.view = ViewKind::Icons;
        f.grid.preview = false;
        f.group = None;
        f.arrange();
        f.drag = Drag::Box {
            from: (30, 20),
            to: (330, 170),
            base: vec![false; f.tab().entries.len()],
        };
        f.draw().save(&out.replace(".png", "-box.png"));
        f.drag = Drag::None;

        // This PC.
        f.grid.view = ViewKind::Details;
        f.tab_mut().location = Location::Computer;
        f.tab_mut().entries = ['C', 'D', 'E']
            .into_iter()
            .enumerate()
            .map(|(i, letter)| Entry {
                name: format!("Local Disk ({letter}:)"),
                path: PathBuf::from(format!(r"{letter}:\")),
                dir: true,
                size: room(i).total,
                free: Some(room(i).free),
                note: Some(model::size_text(room(i).free)),
                ..Default::default()
            })
            .collect();
        f.tab_mut().room = None;
        f.tab_mut().focus = None;
        f.arrange();
        f.draw().save(&out.replace(".png", "-pc.png"));

        // A full-screen redraw of a big folder, timed.
        (f.grid.w, f.grid.h) = (1920, 1030);
        f.tab_mut().location = Location::Folder(r"C:\Users\You\Documents".into());
        f.tab_mut().entries = entries.iter().cycle().take(5000).cloned().collect();
        f.arrange();
        f.draw();
        let started = Instant::now();
        f.draw();
        println!("Files full-screen redraw: {:?}", started.elapsed());
    }
}
