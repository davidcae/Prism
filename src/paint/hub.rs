use super::*;
use std::time::Instant;
const INK: [u8; 3] = [32, 22, 32];
pub const HOME: usize = 0;
pub const PLAYER: usize = 1;
pub const MIXER: usize = 2;
// How many apps and devices the mixer shows at once.
pub const APPS: usize = 4;
pub const DEVICES: usize = 7;
pub const DISPLAY: usize = 3;
pub const NETWORK: usize = 4;
pub const BLUETOOTH: usize = 5;
pub const ACTIVITY: usize = 6;
pub const START: usize = 7;
pub const NAMES: [&str; 8] = [
    "Home",
    "Now playing",
    "Volume mixer",
    "Display",
    "Network",
    "Bluetooth",
    "Activity",
    "Start",
];
const GLYPHS: [&str; 8] = [
    "\u{e80f}", "\u{e8d6}", "\u{e767}", "\u{e7f4}", "\u{e701}", "\u{e702}", "\u{e9d9}", "\u{e71d}",
];
pub type Apps = Vec<(String, String)>;

unsafe fn installed_apps() -> Apps {
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT,
        SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    };
    let Some(_com) = crate::app_menu::Apartment::init() else {
        return vec![];
    };
    let Ok(folder): Result<IShellItem, _> =
        SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
    else {
        return vec![];
    };
    let Ok(items): Result<IEnumShellItems, _> = folder.BindToHandler(None, &BHID_EnumItems) else {
        return vec![];
    };
    let mut list = vec![];
    loop {
        let mut item = [None];
        if items.Next(&mut item, None).is_err() {
            break;
        }
        let Some(app) = item[0].take() else { break };
        let name = |kind| {
            app.GetDisplayName(kind)
                .ok()
                .and_then(|v| crate::app_menu::take_string(v))
        };
        if let (Some(label), Some(id)) =
            (name(SIGDN_NORMALDISPLAY), name(SIGDN_PARENTRELATIVEPARSING))
        {
            list.push((label, format!(r"shell:AppsFolder\{id}")));
        }
    }
    list.sort_by_cached_key(|a| a.0.to_lowercase());
    list.dedup();
    list
}
#[derive(Default)]
pub struct Hub {
    pub tab: usize,
    pub list: Apps,
    pub query: String,
    pub all: bool,
    pub index: usize,
    pub offset: usize,
    pub mixer_drag: Option<String>,
    // The mixer is showing devices to choose from: true for microphones.
    pub picking: Option<bool>,
    // Start is showing the power options.
    pub power: bool,
    // Start's search box: showing its cursor, and whether all of it is selected.
    pub focus: bool,
    pub selected: bool,
    // The user's files and folders, and those the query matches: their labels
    // and paths, and which of them are folders.
    pub files: Vec<crate::search::Item>,
    pub found: Apps,
    pub found_dirs: Vec<bool>,
    pub scanning: Option<std::sync::mpsc::Receiver<Vec<crate::search::Item>>>,
    pub scanned: Option<Instant>,
    pub pending: Option<std::sync::mpsc::Receiver<Apps>>,
    pub loaded: Option<Instant>,
    pub levels: Vec<f32>,
    pub volume: f32,
    pub progress: f32,
    pub pulse: Option<(Instant, i32)>,
    pub last: Option<Instant>,
}
impl Hub {
    pub fn select(&mut self, tab: usize) {
        self.tab = tab;
        self.offset = 0;
        self.query.clear();
        self.all = false;
        self.index = 0;
        self.mixer_drag = None;
        self.picking = None;
        self.power = false;
        self.pulse = None;
        self.focus = false;
        self.selected = false;
        self.found.clear();
        self.found_dirs.clear();
        // The list of files is read again after a minute.
        if tab == START
            && !cfg!(test)
            && self.scanning.is_none()
            && self.scanned.is_none_or(|t| t.elapsed().as_secs() > 60)
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.scanning = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(crate::search::scan(&crate::search::roots()));
            });
        }
        if tab == START
            && self.pending.is_none()
            && self.loaded.is_none_or(|t| t.elapsed().as_secs() > 60)
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(unsafe { installed_apps() });
            });
        }
    }
    pub fn results(&self) -> Vec<&(String, String)> {
        let q = self.query.to_lowercase();
        let mut rows: Vec<_> = self
            .list
            .iter()
            .filter(|(name, _)| name.to_lowercase().contains(&q))
            .collect();
        if !q.is_empty() {
            rows.sort_by_key(|r| !r.0.to_lowercase().starts_with(&q));
        }
        // Apps first, then files and folders.
        rows.extend(&self.found);
        rows
    }
    // How many of the results are apps.
    fn app_count(&self) -> usize {
        self.results().len() - self.found.len()
    }
    // Typing or pasting: only the first line, up to a sensible length. It takes
    // the place of the text when that is selected.
    pub fn insert(&mut self, text: &str) {
        if std::mem::take(&mut self.selected) {
            self.query.clear();
        }
        let room = 100usize.saturating_sub(self.query.chars().count());
        let line = text.lines().next().unwrap_or_default();
        self.query
            .extend(line.chars().filter(|c| !c.is_control()).take(room));
    }
    pub fn erase(&mut self) {
        if std::mem::take(&mut self.selected) {
            self.query.clear();
        } else {
            self.query.pop();
        }
    }
    // Matches the query against the files. Done on a change, not on each frame.
    pub fn search(&mut self) {
        let path = crate::search::path_matches(&self.query, 60);
        let found: Vec<&crate::search::Item> = match &path {
            Some(items) => items.iter().collect(),
            None => crate::search::matches(&self.files, &self.query, 60),
        };
        self.found = found
            .iter()
            .map(|i| (format!("{}  \u{b7}  {}", i.name, i.folder), i.path.clone()))
            .collect();
        self.found_dirs = found.iter().map(|i| i.dir).collect();
    }
    pub fn pins(&self, s: &Settings) -> Apps {
        s.pins
            .iter()
            .map(|path| {
                let launch = s.launchers.get(path).unwrap_or(path);
                let name = self
                    .list
                    .iter()
                    .find(|r| r.1.eq_ignore_ascii_case(launch))
                    .map(|r| r.0.clone())
                    .unwrap_or_else(|| {
                        let target = if launch.to_ascii_lowercase().ends_with(".lnk") {
                            launch
                        } else {
                            path
                        };
                        let stem = std::path::Path::new(target)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("App");
                        if stem.eq_ignore_ascii_case("explorer") {
                            "Explorer".into()
                        } else {
                            stem.to_string()
                        }
                    });
                (name, path.clone())
            })
            .collect()
    }
    pub fn tick(&mut self, s: &Settings, data: &media::Data) -> bool {
        let now = Instant::now();
        let dt = self
            .last
            .replace(now)
            .map_or(0.016, |t| now.duration_since(t).as_secs_f32().min(0.06));
        let blend = if s.animate {
            1. - (-dt * 0.24 * s.speed as f32).exp()
        } else {
            1.
        };
        let mut changed = false;
        let mut ease = |v: &mut f32, goal: f32| {
            let old = *v;
            *v += (goal - *v) * blend;
            if (*v - goal).abs() < 0.001 {
                *v = goal;
            }
            changed |= old != *v;
        };
        ease(&mut self.volume, data.volume.unwrap_or(0) as f32 / 100.);
        if s.style.meter {
            self.levels.resize(42, 0.);
            for (i, v) in self.levels.iter_mut().enumerate() {
                ease(v, data.levels.get(i).copied().unwrap_or_default().sqrt());
            }
        }
        let goal = data
            .timeline
            .as_ref()
            .map_or(0., |time| (time.elapsed() / time.duration) as f32);
        if (goal - self.progress).abs() > 0.0004 || (goal == 0. && self.progress > 0.) {
            ease(&mut self.progress, goal);
        }
        if let Some((time, _)) = self.pulse {
            changed = true;
            if !s.animate || time.elapsed().as_secs_f32() * s.speed as f32 > 24. {
                self.pulse = None;
            }
        }
        changed
    }
    pub fn overlay(&self, img: &mut Image, s: &Settings, k: f32, f: &Fonts, data: &media::Data) {
        let px = |n: f32| (k * n).round() as i32;
        let width = if s.style.meter { 260. } else { 376. };
        let accent = s.style.accent;
        if let Some(clock) = &data.timeline {
            let stamp = |sec: f64| format!("{}:{:02}", (sec as u64) / 60, (sec as u64) % 60);
            let d = width - 138.;
            img.ink(
                &f.0,
                &stamp(clock.elapsed()),
                px(102.),
                px(314.),
                k * 14.,
                1.,
                [230; 3],
            );
            img.ink(
                &f.0,
                &stamp(clock.duration),
                px(66. + width - 36.),
                px(314.),
                k * 14.,
                1.,
                [230; 3],
            );
            img.panel(
                px(135.),
                px(312.),
                px(d),
                px(4.),
                2. * k,
                [255; 3],
                0.2,
                false,
            );
            img.panel(
                px(135.),
                px(312.),
                px(d * self.progress),
                px(4.),
                2. * k,
                accent,
                1.,
                false,
            );
            if clock.seek {
                img.panel(
                    px(131. + d * self.progress),
                    px(310.),
                    px(8.),
                    px(8.),
                    4. * k,
                    accent,
                    1.,
                    false,
                );
            }
        }
        let amount = self.volume * (width - 66.);
        img.panel(
            px(110.),
            px(345.),
            px(amount),
            px(6.),
            3. * k,
            accent,
            1.,
            false,
        );
        img.panel(
            px(103. + amount),
            px(341.),
            px(14.),
            px(14.),
            7. * k,
            [255; 3],
            1.,
            false,
        );
        if s.style.meter {
            for (i, &v) in self.levels.iter().enumerate() {
                let d = 4. + 84. * v;
                img.panel(
                    px(389. - d * 0.5),
                    px(76. + i as f32 * 8.),
                    px(d),
                    px(5.),
                    2.5 * k,
                    accent,
                    0.65 + 0.35 * v,
                    false,
                );
            }
        }
        if let Some((start, x)) = self.pulse {
            let t = (start.elapsed().as_secs_f32() * s.speed as f32 / 24.).min(1.);
            let r = 15. + 15. * t;
            img.panel(
                px(x as f32 - r),
                px(396. - r),
                px(2. * r),
                px(2. * r),
                r * k,
                [255; 3],
                0.35 * (1. - t),
                false,
            );
        }
    }
}
fn fit(f: &Fonts, t: &str, size: f32, max: f32) -> String {
    let font = f.0.as_scaled(size);
    let mut width = 0.;
    let mut out = String::new();
    for c in t.chars() {
        width += font.h_advance(font.glyph_id(c));
        if width > max - 8. {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}
// Like fit, but keeps the end, where the typing happens.
fn tail(f: &Fonts, t: &str, size: f32, max: f32) -> String {
    let font = f.0.as_scaled(size);
    let advance = |c| font.h_advance(font.glyph_id(c));
    if t.chars().map(advance).sum::<f32>() <= max - 8. {
        return t.into();
    }
    let mut width = advance('…');
    let mut start = t.len();
    for (at, c) in t.char_indices().rev() {
        width += advance(c);
        if width > max - 8. {
            break;
        }
        start = at;
    }
    format!("…{}", &t[start..])
}
thread_local! {static ICONS:std::cell::RefCell<std::collections::BTreeMap<(String,i32),Image>>=Default::default();}
fn pin_icon(im: &mut Image, f: &Fonts, path: &str, x: i32, y: i32, d: i32) {
    ICONS.with_borrow_mut(|cache| {
        if cache.len() > 80 {
            cache.clear();
        }
        let img = cache.entry((path.to_owned(), d)).or_insert_with(|| {
            let a = App {
                path: path.to_owned(),
                hwnd: null_mut(),
                others: vec![],
                title: String::new(),
            };
            let mut raw = Image::blank(256, 256);
            if !unsafe { icon(&mut raw, &a, 0, 0, 256) } {
                raw = tile(Window(0), f);
            }
            super::rose::resize_icon(&raw, d)
        });
        im.blit(img, x - d / 2, y - d / 2, d, d)
    });
}
pub fn render(s: &Settings, f: &Fonts, k: f32, data: &media::Data, hub: &Hub) -> Image {
    let px = |n: i32| (n as f32 * k).round() as i32;
    let mut im = Image::blank(px(452), px(452));
    let accent = readable(s.style.accent);
    let fg = [251, 249, 255];
    let muted = [203, 202, 214];
    // A deep window with solid cards on it, both shades of the bar's colour.
    let back = s.surface();
    let panel = s.card();
    let box_at = |im: &mut Image, x, y, w, h, r: f32, c: [u8; 3], a| {
        // Only the window is glass. What sits on it is a plain fill.
        let window = h == 452;
        let glass = s.glass_enabled() && window;
        let alpha = if glass {
            0.9
        } else if window {
            1.
        } else {
            a
        };
        // The rail and the large cards: a soft lift and their own lit edge.
        let large = !window && h >= 395;
        let (c, alpha) = if large { (fg, 0.05) } else { (c, alpha) };
        im.panel(px(x), px(y), px(w), px(h), k * r, c, alpha, glass);
        if large || (window && !glass) {
            im.lit_edge([px(x), px(y), px(w), px(h)], k * r);
        }
    };
    let icon_at =
        |im: &mut Image, t: &str, x, y, size, c| im.ink(&f.1, t, px(x), px(y), k * size, 1., c);
    let text =
        |im: &mut Image, t: &str, x, y, size, c| im.ink(&f.0, t, px(x), px(y), k * size, 1., c);
    let button = |im: &mut Image, label: &str, x, y, w, active| {
        box_at(
            im,
            x - w / 2,
            y - 17,
            w,
            34,
            17.,
            if active { accent } else { fg },
            if active { 1. } else { 0.10 },
        );
        text(im, label, x, y, 17., if active { INK } else { fg });
    };
    let tab = hub.tab;
    box_at(&mut im, 0, 0, 452, 452, 24., back, 0.97);
    text(&mut im, NAMES[tab], 144, 24, 22., fg);
    icon_at(&mut im, "\u{e713}", 383, 23, 17., fg);
    icon_at(&mut im, "\u{e711}", 425, 23, 14., fg);
    box_at(&mut im, 10, 46, 46, 395, 14., panel, 1.);
    for (i, g) in GLYPHS.iter().enumerate() {
        let y = 72 + 49 * i as i32;
        if i == tab {
            box_at(&mut im, 17, y - 16, 32, 32, 11., accent, 1.);
        }
        icon_at(&mut im, g, 33, y, 18., if i == tab { INK } else { fg });
    }
    let info = &data.info;
    let net = if info.network.is_empty() {
        "No connection"
    } else {
        &info.network
    };
    let bt = if info.bluetooth.is_empty() {
        "Checking…"
    } else {
        &info.bluetooth
    };
    if tab != PLAYER {
        box_at(&mut im, 66, 46, 376, 395, 14., panel, 1.);
        let row = |im: &mut Image, label: &str, value: &str, y| {
            box_at(im, 82, y - 22, 344, 44, 13., fg, 0.065);
            text(im, label, 157, y, 16., muted);
            text(im, &fit(f, value, 17., 182.), 322, y, 17., fg);
        };
        match tab {
            HOME => {
                let mut time = SYSTEMTIME::default();
                unsafe {
                    GetLocalTime(&mut time);
                }
                text(
                    &mut im,
                    &format!("{:02}:{:02}", time.wHour, time.wMinute),
                    254,
                    95,
                    51.,
                    fg,
                );
                let days = [
                    "Sunday",
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                ];
                let months = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ];
                text(
                    &mut im,
                    &format!(
                        "{}, {} {}",
                        days[time.wDayOfWeek as usize],
                        months[time.wMonth.saturating_sub(1) as usize],
                        time.wDay
                    ),
                    254,
                    132,
                    17.,
                    muted,
                );
                for (i, (dest, status)) in [
                    (NETWORK, net.to_string()),
                    (BLUETOOTH, bt.to_string()),
                    (
                        MIXER,
                        if data.muted {
                            "Muted".into()
                        } else {
                            format!("{}%", data.volume.unwrap_or(0))
                        },
                    ),
                    (ACTIVITY, format!("CPU {}%", info.usage.0)),
                ]
                .iter()
                .enumerate()
                {
                    let x = 82 + 176 * (i as i32 % 2);
                    let y = 157 + 76 * (i as i32 / 2);
                    box_at(&mut im, x, y, 168, 68, 17., fg, 0.085);
                    icon_at(&mut im, GLYPHS[*dest], x + 24, y + 34, 22., fg);
                    text(&mut im, NAMES[*dest], x + 99, y + 23, 17., fg);
                    text(
                        &mut im,
                        &fit(f, status, 15., 116.),
                        x + 99,
                        y + 44,
                        15.,
                        muted,
                    );
                }
                box_at(&mut im, 82, 310, 344, 58, 16., accent, 0.15);
                icon_at(&mut im, GLYPHS[PLAYER], 107, 339, 23., fg);
                text(
                    &mut im,
                    &fit(
                        f,
                        if data.title.is_empty() {
                            "Now playing"
                        } else {
                            &data.title
                        },
                        18.,
                        248.,
                    ),
                    252,
                    339,
                    18.,
                    fg,
                );
                icon_at(&mut im, "\u{e76c}", 405, 339, 14., fg);
                button(&mut im, "Start", 166, 401, 164, true);
                button(&mut im, "Prism settings", 342, 401, 164, false);
            }
            MIXER => {
                let slider = |im: &mut Image, y, name: &str, v: u32, mute: bool| {
                    icon_at(
                        im,
                        if mute { "\u{e74f}" } else { "\u{e767}" },
                        103,
                        y,
                        18.,
                        if mute { accent } else { fg },
                    );
                    text(im, &fit(f, name, 16., 108.), 177, y, 16., fg);
                    box_at(im, 239, y - 3, 130, 6, 3., fg, 0.19);
                    let amount = (130 * v / 100) as i32;
                    box_at(im, 239, y - 3, amount, 6, 3., accent, 1.);
                    box_at(im, 233 + amount, y - 6, 12, 12, 6., fg, 1.);
                    text(im, &format!("{v}%"), 401, y, 15., fg);
                };
                if let Some(input) = hub.picking {
                    let (title, found) = if input {
                        ("Input", &info.inputs)
                    } else {
                        ("Output", &info.outputs)
                    };
                    icon_at(&mut im, "\u{e76b}", 103, 71, 14., fg);
                    text(&mut im, title, 254, 71, 18., fg);
                    if found.is_empty() {
                        text(&mut im, "No devices found", 254, 234, 19., muted);
                    }
                    for (i, d) in found.iter().skip(hub.offset).take(DEVICES).enumerate() {
                        let y = 116 + i as i32 * 40;
                        if d.current {
                            box_at(&mut im, 82, y - 18, 344, 36, 12., accent, 0.3);
                            icon_at(&mut im, "\u{e73e}", 405, y, 13., fg);
                        }
                        text(&mut im, &fit(f, &d.name, 16., 280.), 244, y, 16., fg);
                    }
                    if found.len() > DEVICES {
                        text(&mut im, "Scroll for more", 254, 406, 15., muted);
                    }
                } else {
                    for (input, y, glyph) in [(false, 71, "\u{e7f5}"), (true, 109, "\u{e720}")] {
                        let found = if input { &info.inputs } else { &info.outputs };
                        let name = found
                            .iter()
                            .find(|d| d.current)
                            .map_or(if input { "No microphone" } else { "No output" }, |d| {
                                &d.name
                            });
                        box_at(&mut im, 82, y - 16, 344, 32, 11., fg, 0.09);
                        icon_at(&mut im, glyph, 103, y, 16., fg);
                        text(&mut im, &fit(f, name, 15., 250.), 254, y, 15., fg);
                        icon_at(&mut im, "\u{e76c}", 408, y, 12., muted);
                    }
                    slider(&mut im, 149, "System", data.volume.unwrap_or(0), data.muted);
                    text(&mut im, "Applications", 152, 186, 17., muted);
                    if info.channels.is_empty() {
                        text(&mut im, "No audio sessions", 254, 280, 19., muted);
                    }
                    for (i, ch) in info.channels.iter().skip(hub.offset).take(APPS).enumerate() {
                        slider(&mut im, 221 + i as i32 * 47, &ch.name, ch.level, ch.muted);
                    }
                    if info.channels.len() > APPS {
                        text(&mut im, "Scroll for more apps", 254, 406, 15., muted);
                    }
                }
            }
            DISPLAY => {
                // Describe the display this panel opened on, not the primary one.
                let (screen, dpi) = unsafe { (screens::bounds(), screens::dpi()) };
                let (w, h) = (screen.right - screen.left, screen.bottom - screen.top);
                row(&mut im, "Resolution", &format!("{w} × {h}"), 88);
                row(&mut im, "Scale", &format!("{}%", dpi * 100 / 96), 145);
                row(&mut im, "Prism height", &format!("{} px", s.height), 202);
                button(&mut im, "Smaller", 166, 257, 164, false);
                button(&mut im, "Larger", 342, 257, 164, false);
                button(&mut im, "Top", 166, 312, 164, s.top);
                button(&mut im, "Bottom", 342, 312, 164, !s.top);
                button(&mut im, "Windows display settings", 254, 400, 248, false);
            }
            NETWORK | BLUETOOTH => {
                icon_at(&mut im, GLYPHS[tab], 254, 97, 43., accent);
                text(
                    &mut im,
                    &fit(f, if tab == NETWORK { net } else { bt }, 24., 316.),
                    254,
                    148,
                    24.,
                    fg,
                );
                if tab == NETWORK {
                    row(
                        &mut im,
                        "Connection",
                        if info.connection.is_empty() {
                            "Unavailable"
                        } else {
                            &info.connection
                        },
                        210,
                    );
                    row(
                        &mut im,
                        "Internet",
                        if info.internet {
                            "Connected"
                        } else {
                            "Offline"
                        },
                        267,
                    );
                    row(
                        &mut im,
                        "Signal",
                        &info.signal.map_or("—".into(), |v| format!("{v} / 5")),
                        324,
                    );
                } else {
                    text(&mut im, "Paired devices", 254, 189, 17., muted);
                    if info.paired.is_empty() {
                        text(&mut im, "No devices reported", 254, 260, 18., muted);
                    }
                    for (i, name) in info.paired.iter().skip(hub.offset).take(4).enumerate() {
                        text(
                            &mut im,
                            &fit(f, name, 17., 300.),
                            254,
                            222 + i as i32 * 37,
                            17.,
                            fg,
                        );
                    }
                }
                button(&mut im, "Refresh", 149, 400, 128, false);
                button(&mut im, "Windows settings", 326, 400, 194, false);
            }
            ACTIVITY => {
                for (i, (label, value)) in [("Processor", info.usage.0), ("Memory", info.usage.1)]
                    .iter()
                    .enumerate()
                {
                    let y = 97 + i as i32 * 103;
                    text(&mut im, label, 156, y, 21., fg);
                    text(&mut im, &format!("{value}%"), 378, y, 23., accent);
                    box_at(&mut im, 100, y + 29, 308, 12, 6., fg, 0.13);
                    box_at(
                        &mut im,
                        100,
                        y + 29,
                        (308 * value / 100) as i32,
                        12,
                        6.,
                        accent,
                        1.,
                    );
                }
                row(
                    &mut im,
                    "Audio",
                    if data.playing { "Playing" } else { "Idle" },
                    305,
                );
                button(&mut im, "Volume mixer", 254, 396, 210, false);
            }
            START if hub.power => {
                icon_at(&mut im, "\u{e76b}", 103, 71, 14., fg);
                text(&mut im, "Power", 254, 71, 18., fg);
                for (i, &(_, label, glyph)) in crate::power::ALL.iter().enumerate() {
                    let y = 120 + i as i32 * 48;
                    box_at(&mut im, 82, y - 21, 344, 42, 13., fg, 0.09);
                    icon_at(&mut im, &glyph.to_string(), 107, y, 17., fg);
                    text(&mut im, label, 254, y, 17., fg);
                }
            }
            START => {
                box_at(&mut im, 82, 62, 344, 42, 21., fg, 0.11);
                icon_at(&mut im, "\u{e721}", 106, 83, 18., fg);
                let empty = hub.query.is_empty();
                let shown = if empty && !hub.focus {
                    "Type to search".to_string()
                } else {
                    tail(f, &hub.query, 18., 275.)
                };
                let font = f.0.as_scaled(18.);
                let wide: f32 = shown
                    .chars()
                    .map(|c| font.h_advance(font.glyph_id(c)))
                    .sum();
                if hub.selected && !empty {
                    let w = wide as i32 + 8;
                    box_at(&mut im, 254 - w / 2, 71, w, 24, 5., accent, 0.45);
                }
                text(
                    &mut im,
                    &shown,
                    254,
                    83,
                    18.,
                    if empty && !hub.focus { muted } else { fg },
                );
                if hub.focus && !hub.selected {
                    let x = 254 + (wide / 2.).round() as i32 + 1;
                    box_at(&mut im, x, 73, 2, 20, 1., fg, 0.9);
                }
                let all = hub.all || !hub.query.is_empty();
                text(
                    &mut im,
                    if !hub.query.is_empty() {
                        "Results"
                    } else if all {
                        "All apps"
                    } else {
                        "Pinned"
                    },
                    134,
                    135,
                    18.,
                    fg,
                );
                button(
                    &mut im,
                    if all { "Pinned" } else { "All apps" },
                    371,
                    135,
                    108,
                    false,
                );
                if all {
                    let list = hub.results();
                    if list.is_empty() {
                        text(
                            &mut im,
                            if hub.pending.is_some() || hub.scanning.is_some() {
                                "Searching…"
                            } else {
                                "Nothing found"
                            },
                            254,
                            245,
                            18.,
                            muted,
                        );
                    }
                    for (i, (label, _)) in list.iter().skip(hub.offset).take(6).enumerate() {
                        let y = 178 + i as i32 * 34;
                        if hub.index == i + hub.offset {
                            box_at(&mut im, 82, y - 16, 344, 32, 11., accent, 0.23);
                        }
                        let file = (i + hub.offset).checked_sub(hub.app_count());
                        if let Some(&dir) = file.and_then(|n| hub.found_dirs.get(n)) {
                            let glyph = if dir { "\u{e8b7}" } else { "\u{e8a5}" };
                            icon_at(&mut im, glyph, 100, y, 15., fg);
                            text(&mut im, &fit(f, label, 16., 290.), 264, y, 16., fg);
                        } else {
                            text(&mut im, &fit(f, label, 17., 309.), 254, y, 17., fg);
                        }
                    }
                } else {
                    let pins = hub.pins(s);
                    if pins.is_empty() {
                        text(
                            &mut im,
                            "Your pinned apps will appear here",
                            254,
                            234,
                            17.,
                            muted,
                        );
                    }
                    for (i, (label, path)) in pins.iter().skip(hub.offset).take(8).enumerate() {
                        let x = 126 + (i as i32 % 4) * 85;
                        let y = 193 + (i as i32 / 4) * 99;
                        pin_icon(&mut im, f, path, px(x), px(y), px(40));
                        text(&mut im, &fit(f, label, 15., 83.), x, y + 37, 15., fg);
                    }
                }
                button(&mut im, "Documents", 134, 401, 104, false);
                button(&mut im, "Downloads", 246, 401, 108, false);
                button(&mut im, "Home", 338, 401, 64, true);
                button(&mut im, "", 401, 401, 50, false);
                icon_at(&mut im, "\u{e7e8}", 401, 401, 17., fg);
            }
            _ => {}
        }
        return im;
    }
    let width = if s.style.meter { 260 } else { 376 };
    let x = 66 + width / 2;
    box_at(&mut im, 66, 46, width, 395, 18., panel, 1.);
    if s.style.meter {
        box_at(&mut im, 336, 46, 106, 395, 18., panel, 1.);
    }
    if let Some(art) = &data.art {
        let mut cover = Image {
            w: 180,
            h: 180,
            data: art.as_ref().clone(),
        };
        for y in 0..180i32 {
            for x in 0..180i32 {
                let dx = (17 - x.min(179 - x)).max(0) as f32;
                let dy = (17 - y.min(179 - y)).max(0) as f32;
                let a = (17.5 - dx.hypot(dy)).clamp(0., 1.);
                let offset = ((y * 180 + x) * 4) as usize;
                for c in &mut cover.data[offset..offset + 4] {
                    *c = (*c as f32 * a) as u8;
                }
            }
        }
        let d = if data.playing { 180 } else { 162 };
        im.blit(&cover, px(x - d / 2), px(152 - d / 2), px(d), px(d));
    } else {
        box_at(&mut im, x - 90, 66, 180, 180, 18., [61, 43, 59], 1.);
        for i in 0..28 {
            let d = 144 - i * 4;
            box_at(
                &mut im,
                x - d / 2,
                156 - d / 2,
                d,
                d,
                d as f32 / 2.,
                if i % 2 == 0 {
                    [18, 14, 23]
                } else {
                    [34, 26, 38]
                },
                1.,
            );
        }
        box_at(&mut im, x - 24, 132, 48, 48, 24., accent, 1.);
        icon_at(&mut im, "\u{e8d6}", x, 156, 22., INK);
    }
    let fit = |t: &str, size: f32| {
        let font = f.0.as_scaled(size);
        let mut len = 0.;
        let mut out = String::new();
        for c in t.chars() {
            len += font.h_advance(font.glyph_id(c));
            if len > (width - 42) as f32 {
                out.push('…');
                break;
            }
            out.push(c)
        }
        out
    };
    text(
        &mut im,
        &fit(
            if data.title.is_empty() {
                "Not playing"
            } else {
                &data.title
            },
            21.,
        ),
        x,
        264,
        21.,
        fg,
    );
    // Naming the app says what the lower slider changes.
    let artist = if data.artist.is_empty() {
        "System audio"
    } else {
        &data.artist
    };
    let line = match &data.app {
        Some((name, ..)) => format!("{artist}  \u{b7}  {name}"),
        None => artist.to_string(),
    };
    text(&mut im, &fit(&line, 16.), x, 285, 16., accent);
    icon_at(
        &mut im,
        if data.muted { "\u{e74f}" } else { "\u{e767}" },
        89,
        348,
        16.,
        fg,
    );
    box_at(&mut im, 110, 345, width - 66, 6, 3., fg, 0.19);
    // Under the buttons: the playing app's volume, apart from the PC's.
    if let Some((_, level, muted)) = &data.app {
        let glyph = if *muted { "\u{e74f}" } else { "\u{e8d6}" };
        icon_at(&mut im, glyph, 89, 428, 15., fg);
        box_at(&mut im, 110, 425, width - 66, 6, 3., fg, 0.19);
        let amount = (width - 66) * (*level).min(100) as i32 / 100;
        box_at(&mut im, 110, 425, amount.max(1), 6, 3., accent, 1.);
        box_at(&mut im, 103 + amount, 421, 14, 14, 7., [255; 3], 1.);
    }
    box_at(&mut im, x - 23, 373, 46, 46, 15., accent, 1.);
    icon_at(&mut im, "\u{e892}", x - 69, 396, 21., fg);
    icon_at(
        &mut im,
        if data.playing { "\u{e769}" } else { "\u{e768}" },
        x,
        396,
        23.,
        INK,
    );
    icon_at(&mut im, "\u{e893}", x + 69, 396, 21., fg);
    im
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_prefers_prefix_and_keeps_real_ids() {
        let mut h = Hub::default();
        h.list = vec![
            ("Test Notes".into(), "a".into()),
            ("Notepad".into(), "b".into()),
        ];
        h.query = "NOTE".into();
        assert_eq!(h.results()[0].1, "b");
        h.select(HOME);
        assert!(h.query.is_empty() && h.index == 0 && !h.all);
    }
    #[test]
    fn the_search_box_pastes_one_line_and_replaces_a_selection() {
        let mut h = Hub::default();
        h.insert("ab\tc\nsecond line");
        assert_eq!(h.query, "abc");
        h.selected = true;
        h.insert("new");
        assert_eq!((h.query.as_str(), h.selected), ("new", false));
        h.erase();
        assert_eq!(h.query, "ne");
        h.selected = true;
        h.erase();
        assert!(h.query.is_empty());
        h.insert(&"x".repeat(500));
        assert_eq!(h.query.len(), 100);
    }
    #[test]
    fn meter_interpolates_and_respects_disabled_motion() {
        let mut h = Hub::default();
        let data = media::Data {
            levels: vec![1.; 42],
            volume: Some(70),
            ..Default::default()
        };
        let mut s = Settings::default();
        assert!(h.tick(&s, &data));
        assert!(h.levels[0] > 0. && h.levels[0] < 1. && h.volume < 0.7);
        s.animate = false;
        h.tick(&s, &data);
        assert_eq!(h.volume, 0.7);
        assert_eq!(h.levels[41], 1.);
        assert!(!h.tick(&s, &data));
    }
    #[test]
    #[ignore = "Uses the installed Windows app catalog"]
    fn check_catalog() {
        let list = unsafe { installed_apps() };
        assert!(!list.is_empty());
        let _com = unsafe { crate::app_menu::Apartment::init() };
        let mut valid = 0;
        for (_, path) in &list {
            unsafe {
                use windows::{
                    Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName},
                    core::PCWSTR,
                };
                let item: Result<IShellItem, _> =
                    SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None);
                if item.is_ok() {
                    valid += 1;
                }
            }
        }
        println!("{} apps, {} launch targets resolved", list.len(), valid);
        assert!(valid * 10 >= list.len() * 9);
    }
}
