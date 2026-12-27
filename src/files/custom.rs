// What can be changed about Files: the controls Prism Settings shows on its
// Files page, what choosing one does, and how a window takes on the result.
use super::*;
use store::Look;

pub const SECTIONS: [&str; 3] = ["Look", "Sidebar", "List and behaviour"];
pub const SIZES: [f32; 4] = [0.9, 1., 1.15, 1.3];
pub const ROWS: [f32; 3] = [25., 30., 38.];
pub const CORNERS: [f32; 3] = [0.3, 1., 1.6];
pub const SIDES: [f32; 3] = [172., 204., 256.];
const ACCENTS: [[u8; 3]; 7] = [
    [144, 204, 255],
    [186, 158, 255],
    [255, 142, 186],
    [224, 90, 110],
    [255, 166, 90],
    [120, 214, 150],
    [170, 176, 190],
];
const PLACES: [&str; 11] = [
    "Home",
    "Desktop",
    "Documents",
    "Downloads",
    "Pictures",
    "Music",
    "Videos",
    "Recent",
    "Recycle Bin",
    "This PC",
    "Network",
];
const STARTS: [&str; 5] = ["Home", "This PC", "Desktop", "Downloads", "Last folder"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Set {
    Theme(u8),
    Accent(Option<[u8; 3]>),
    Glass(Option<bool>),
    Size(u8),
    Rows(u8),
    Corners(u8),
    Side(u8),
    Place(&'static str),
    Pinned,
    Drives,
    DriveBars,
    Column(usize),
    Status,
    Extensions,
    Preview,
    Hidden,
    Click(bool),
    Start(u8),
    Reset,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Label,
    // One of a row of choices, or one of a set that can each be on.
    Choice,
    Swatch,
    Switch,
}

pub struct Control {
    // Relative to the top left of the section.
    pub r: Rect,
    pub kind: Kind,
    pub label: &'static str,
    pub on: bool,
    pub set: Option<Set>,
}

// Lays controls out down the page.
struct Column {
    out: Vec<Control>,
    width: i32,
    y: i32,
    k: f32,
}
impl Column {
    fn px(&self, n: f32) -> i32 {
        (n * self.k).round() as i32
    }
    fn add(&mut self, r: Rect, kind: Kind, label: &'static str, on: bool, set: Option<Set>) {
        self.out.push(Control {
            r,
            kind,
            label,
            on,
            set,
        });
    }
    fn label(&mut self, label: &'static str) {
        let r = [0, self.y, self.width, self.px(20.)];
        self.add(r, Kind::Label, label, false, None);
        self.y += self.px(22.);
    }
    // Choices side by side, so many to a line.
    fn grid(&mut self, per_line: usize, items: &[(&'static str, bool, Set)]) {
        let gap = self.px(4.);
        let n = per_line as i32;
        let cell = (self.width - gap * (n - 1)) / n;
        for (i, &(label, on, set)) in items.iter().enumerate() {
            let (line, at) = ((i / per_line) as i32, (i % per_line) as i32);
            let r = [
                at * (cell + gap),
                self.y + line * self.px(32.),
                cell,
                self.px(28.),
            ];
            self.add(r, Kind::Choice, label, on, Some(set));
        }
        self.y += items.len().div_ceil(per_line) as i32 * self.px(32.) + self.px(8.);
    }
    fn switch(&mut self, label: &'static str, on: bool, set: Set) {
        let r = [0, self.y, self.width, self.px(30.)];
        self.add(r, Kind::Switch, label, on, Some(set));
        self.y += self.px(32.);
    }
}

// The controls of one section, laid out in logical pixels.
pub fn controls(
    section: usize,
    look: &Look,
    preview: bool,
    hidden: bool,
    width: i32,
) -> Vec<Control> {
    let mut c = Column {
        out: Vec::new(),
        width,
        y: 0,
        k: 1.,
    };
    let three = |labels: [&'static str; 3], chosen: u8, set: fn(u8) -> Set| {
        [0u8, 1, 2].map(|i| (labels[i as usize], chosen == i, set(i)))
    };

    if section == 0 {
        c.label("Theme");
        c.grid(
            3,
            &three(["Dark", "Black", "Light"], look.theme, Set::Theme),
        );
        c.label("Accent colour");
        // The first follows Prism; the rest are fixed colours.
        let swatch = c.px(26.);
        let step = (width - swatch) / ACCENTS.len() as i32;
        let choices = std::iter::once(None).chain(ACCENTS.map(Some));
        for (i, accent) in choices.enumerate() {
            let r = [i as i32 * step, c.y, swatch, swatch];
            let on = look.accent == accent;
            c.add(r, Kind::Swatch, "", on, Some(Set::Accent(accent)));
        }
        c.y += swatch + c.px(10.);
        c.label("Glass sidebar");
        c.grid(
            3,
            &[
                ("Like Prism", look.glass.is_none(), Set::Glass(None)),
                ("On", look.glass == Some(true), Set::Glass(Some(true))),
                ("Off", look.glass == Some(false), Set::Glass(Some(false))),
            ],
        );
        c.label("Size");
        c.grid(
            4,
            &[0u8, 1, 2, 3].map(|i| {
                let label = ["Small", "Normal", "Large", "Huge"][i as usize];
                (label, look.size == i, Set::Size(i))
            }),
        );
        c.label("Row spacing");
        c.grid(
            3,
            &three(["Compact", "Normal", "Roomy"], look.rows, Set::Rows),
        );
        c.label("Corners");
        c.grid(
            3,
            &three(["Square", "Soft", "Round"], look.corners, Set::Corners),
        );
    } else if section == 1 {
        c.label("Width");
        c.grid(
            3,
            &three(["Narrow", "Normal", "Wide"], look.side, Set::Side),
        );
        c.label("Places shown");
        let places = PLACES.map(|name| {
            let on = !look.hidden_places.iter().any(|h| h == name);
            (name, on, Set::Place(name))
        });
        c.grid(4, &places);
        c.switch("Pinned folders", look.pinned, Set::Pinned);
        c.switch("Drives", look.drives, Set::Drives);
        c.switch("Drive space bars", look.drive_bars, Set::DriveBars);
    } else {
        c.label("Columns in details view");
        c.grid(
            3,
            &[0, 1, 2].map(|i| {
                let label = ["Date", "Type", "Size"][i];
                (label, look.columns[i], Set::Column(i))
            }),
        );
        c.switch("File name extensions", look.extensions, Set::Extensions);
        c.switch("Hidden items", hidden, Set::Hidden);
        c.switch("Preview pane", preview, Set::Preview);
        c.switch("Status bar", look.status, Set::Status);
        c.label("Open items with");
        c.grid(
            2,
            &[
                ("Double click", !look.single_click, Set::Click(false)),
                ("Single click", look.single_click, Set::Click(true)),
            ],
        );
        c.label("New windows start in");
        let starts =
            [0u8, 1, 2, 3, 4].map(|i| (STARTS[i as usize], look.start == i, Set::Start(i)));
        c.grid(5, &starts);
    }
    c.out
}

// The choice applied to the saved look. Preview pane and hidden items belong to
// the window and are dealt with there.
pub fn apply(look: &mut Look, set: Set) {
    match set {
        Set::Theme(v) => look.theme = v,
        Set::Accent(v) => look.accent = v,
        Set::Glass(v) => look.glass = v,
        Set::Size(v) => look.size = v,
        Set::Rows(v) => look.rows = v,
        Set::Corners(v) => look.corners = v,
        Set::Side(v) => look.side = v,
        Set::Place(name) => match look.hidden_places.iter().position(|h| h == name) {
            Some(at) => {
                look.hidden_places.remove(at);
            }
            None => look.hidden_places.push(name.into()),
        },
        Set::Pinned => look.pinned = !look.pinned,
        Set::Drives => look.drives = !look.drives,
        Set::DriveBars => look.drive_bars = !look.drive_bars,
        Set::Column(i) => {
            if let Some(shown) = look.columns.get_mut(i) {
                *shown = !*shown;
            }
        }
        Set::Status => look.status = !look.status,
        Set::Extensions => look.extensions = !look.extensions,
        Set::Click(single) => look.single_click = single,
        Set::Start(v) => look.start = v,
        Set::Reset => *look = Look::default(),
        Set::Preview | Set::Hidden => {}
    }
}

impl Files {
    // Settings changed something while this window was open.
    pub(super) unsafe fn reload(&mut self) {
        let saved = store::read();
        self.grid.preview = saved.preview;
        if self.hidden != saved.hidden {
            self.hidden = saved.hidden;
            self.arrange();
        }
        self.restyle(saved.look);
    }

    // Takes on a look: colours, sizes and what is on show.
    pub(super) unsafe fn restyle(&mut self, look: Look) {
        let resize = look.size != self.look.size;
        self.look = look;
        self.places = places(&self.pins, &self.look);
        self.side_scroll = 0;
        self.fit_grid();
        if resize {
            self.rescale();
        }
        self.relayout();
        if !self.hwnd.is_null() {
            self.dress();
        }
    }

    // The parts of the look the layout needs.
    pub(super) fn fit_grid(&mut self) {
        self.grid.fit(&self.look);
    }

    // Text and icons are made afresh at the new size.
    pub(super) unsafe fn rescale(&mut self) {
        self.end_edit(false);
        self.grid.k = self.dpi * SIZES[usize::from(self.look.size).min(3)];
        self.writer = Writer::new(self.grid.k);
        self.edit_font = self.writer.font;
        self.icons.clear();
        self.kinds.clear();
        self.pictures.clear();
    }

    // Tells Windows about the colours it draws itself: the frame, the glass and
    // the text box.
    pub(super) unsafe fn dress(&self) {
        let palette = self.palette();
        set_edit_colours(palette.text, palette.field);
        let dark = i32::from(!palette.light);
        DwmSetWindowAttribute(self.hwnd, 20, (&raw const dark).cast(), 4);
        let glass = self.glass_wanted();
        // Acrylic when on, nothing when off.
        let backdrop: i32 = if glass { 3 } else { 1 };
        DwmSetWindowAttribute(self.hwnd, 38, (&raw const backdrop).cast(), 4);
        let margins = MARGINS {
            cxLeftWidth: if glass { self.grid.side() } else { 0 },
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 0,
        };
        DwmExtendFrameIntoClientArea(self.hwnd, &margins);
    }

    // How far the window's own corners are rounded; 0 leaves them to Windows.
    pub(super) fn corner(&self) -> i32 {
        if self.hwnd.is_null() || self.look.corners == 0 || unsafe { IsZoomed(self.hwnd) } != 0 {
            return 0;
        }
        // Around the cards, which sit 8 inside the window.
        self.grid.px(14. * self.grid.round + 8.)
    }

    // Windows only rounds a little, so past that the window draws its own
    // corners and asks for their alpha to count.
    // shortcut: the corners are see-through only in these four squares, so a
    // snapped window stays rounded and Windows' shadow keeps its own shape.
    pub(super) unsafe fn shape(&mut self) {
        let (w, h, r) = (self.grid.w, self.grid.h, self.corner());
        if self.shaped == (w, h, r) {
            return;
        }
        self.shaped = (w, h, r);
        let preference: i32 = i32::from(r > 0);
        DwmSetWindowAttribute(self.hwnd, 33, (&raw const preference).cast(), 4);
        let border: u32 = if r > 0 { 0xffff_fffe } else { 0xffff_ffff };
        DwmSetWindowAttribute(self.hwnd, 34, (&raw const border).cast(), 4);
        let region = CreateRectRgn(0, 0, r, r);
        for (x, y) in [(w - r, 0), (0, h - r), (w - r, h - r)] {
            let corner = CreateRectRgn(x, y, x + r, y + r);
            CombineRgn(region, region, corner, RGN_OR);
            DeleteObject(corner);
        }
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: i32::from(r > 0),
            hRgnBlur: region,
            fTransitionOnMaximized: 0,
        };
        DwmEnableBlurBehindWindow(self.hwnd, &blur);
        DeleteObject(region);
    }

    pub(super) fn glass_wanted(&self) -> bool {
        self.look.glass.unwrap_or_else(|| self.s.glass_enabled())
    }

    // A file's name as the list shows it.
    pub(super) fn shown_name(&self, entry: &Entry) -> String {
        if self.look.extensions || entry.dir {
            return entry.name.clone();
        }
        Path::new(&entry.name)
            .file_stem()
            .map_or_else(|| entry.name.clone(), |s| s.to_string_lossy().into_owned())
    }

    // Where a window opened without a folder starts.
    pub(super) fn start_place(saved: &store::Saved) -> Option<Location> {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let under = |name: &str| {
            use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
            let id = if name == "Desktop" {
                &FOLDERID_Desktop
            } else {
                &FOLDERID_Downloads
            };
            // Asking Windows finds a folder that OneDrive or the user moved.
            unsafe {
                let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
                let text = path.to_string().ok();
                CoTaskMemFree(Some(path.0 as *const _));
                text.map(|t| Location::Folder(t.into()))
            }
        };
        let home = home.map(Location::Folder);
        match saved.look.start {
            1 => Some(Location::Computer),
            2 => under("Desktop").or(home),
            3 => under("Downloads").or(home),
            4 => saved
                .recent
                .iter()
                .find(|p| p.is_dir())
                .map(|p| Location::Folder(p.clone()))
                .or(home),
            _ => home,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_changes_something() {
        let look = Look::default();
        let mut count = 0;
        for section in 0..SECTIONS.len() {
            for c in controls(section, &look, false, false, 448) {
                let Some(set) = c.set else { continue };
                count += 1;
                // Choosing what isn't chosen changes the look.
                if !c.on && !matches!(set, Set::Preview | Set::Hidden) {
                    let mut changed = look.clone();
                    apply(&mut changed, set);
                    assert_ne!(changed, look, "{set:?}");
                }
            }
        }
        assert!(count > 50);
    }

    // The one place the layout takes its values, at opening and at each change.
    #[test]
    fn every_layout_choice_reaches_the_grid() {
        let mut grid = Grid {
            w: 1040,
            h: 640,
            k: 1.,
            view: ViewKind::Details,
            preview: false,
            widths: [170, 150, 90],
            row_height: 30.,
            side_width: 204.,
            shown: [true; 3],
            status: true,
            round: 1.,
        };
        grid.fit(&Look {
            rows: 2,
            side: 0,
            corners: 2,
            columns: [false, true, false],
            status: false,
            ..Default::default()
        });
        assert_eq!((grid.row_height, grid.side_width), (ROWS[2], SIDES[0]));
        assert_eq!((grid.round, grid.status), (CORNERS[2], false));
        assert_eq!(grid.shown, [false, true, false]);
    }

    #[test]
    fn places_toggle_and_reset_restores_the_defaults() {
        let mut look = Look::default();
        apply(&mut look, Set::Place("Music"));
        assert_eq!(look.hidden_places, ["Music"]);
        apply(&mut look, Set::Place("Music"));
        assert!(look.hidden_places.is_empty());
        for set in [
            Set::Theme(2),
            Set::Size(3),
            Set::Column(1),
            Set::Click(true),
        ] {
            apply(&mut look, set);
        }
        assert_eq!(
            (look.theme, look.size, look.columns),
            (2, 3, [true, false, true])
        );
        apply(&mut look, Set::Reset);
        assert_eq!(look, Look::default());
    }

    #[test]
    fn a_saved_look_with_unknown_values_keeps_the_rest_of_the_file() {
        let saved: store::Saved = serde_json::from_str(
            r#"{"pins":["C:\\a"],"look":{"theme":9,"rows":7,"added_later":true}}"#,
        )
        .unwrap();
        assert_eq!(saved.pins.len(), 1);
        assert_eq!((saved.look.theme, saved.look.rows), (9, 7));
        assert!(saved.look.status);
    }
}
