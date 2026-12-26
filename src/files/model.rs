// The explorer's logic that needs no window: locations, listing, sorting and
// grouping, history, names and the text shown in columns.
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    ffi::OsString,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::{Storage::FileSystem::*, UI::Shell::StrCmpLogicalW};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Location {
    Computer,
    Folder(PathBuf),
    RecycleBin,
    Network,
    Server(String),
    Recent,
    Search { root: PathBuf, query: String },
}

fn server_of(path: &Path) -> Option<String> {
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => {
                Some(server.to_string_lossy().into_owned())
            }
            _ => None,
        },
        _ => None,
    }
}
fn folder_title(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.to_string_lossy().trim_end_matches('\\').to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl Location {
    // The folder new and pasted items can go into.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Folder(p) => Some(p),
            _ => None,
        }
    }
    // Whether the items listed are ordinary files that can be renamed,
    // deleted, cut or zipped.
    pub fn changes(&self) -> bool {
        matches!(self, Self::Folder(_) | Self::Search { .. })
    }
    pub fn copies(&self) -> bool {
        self.changes() || *self == Self::Recent
    }
    pub fn title(&self) -> String {
        match self {
            Self::Computer => "This PC".into(),
            Self::Folder(p) => folder_title(p),
            Self::RecycleBin => "Recycle Bin".into(),
            Self::Network => "Network".into(),
            Self::Server(name) => name.clone(),
            Self::Recent => "Recent".into(),
            Self::Search { query, .. } => format!("Search: {query}"),
        }
    }
    pub fn parent(&self) -> Option<Location> {
        match self {
            Self::Computer | Self::RecycleBin | Self::Network | Self::Recent => None,
            Self::Server(_) => Some(Self::Network),
            Self::Search { root, .. } => Some(Self::Folder(root.clone())),
            Self::Folder(p) => Some(match p.parent() {
                Some(up) if !up.as_os_str().is_empty() => Self::Folder(up.into()),
                _ => server_of(p).map_or(Self::Computer, Self::Server),
            }),
        }
    }
    // Each step down to here, for the path bar.
    pub fn crumbs(&self) -> Vec<(String, Location)> {
        match self {
            Self::Folder(p) => {
                let server = server_of(p);
                let mut out = match &server {
                    Some(server) => vec![
                        ("Network".to_string(), Self::Network),
                        (server.clone(), Self::Server(server.clone())),
                    ],
                    None => vec![("This PC".to_string(), Self::Computer)],
                };
                let mut steps: Vec<&Path> = p
                    .ancestors()
                    .filter(|a| !a.as_os_str().is_empty())
                    .collect();
                steps.reverse();
                out.extend(steps.into_iter().map(|a| {
                    let at = Self::Folder(a.into());
                    (at.title(), at)
                }));
                out
            }
            Self::Server(_) => vec![
                ("Network".into(), Self::Network),
                (self.title(), self.clone()),
            ],
            Self::Search { root, .. } => {
                let mut out = Self::Folder(root.clone()).crumbs();
                out.push((self.title(), self.clone()));
                out
            }
            _ => vec![(self.title(), self.clone())],
        }
    }
}

// What was typed in the path bar.
pub fn typed(text: &str, var: impl Fn(&str) -> Option<String>) -> Option<Location> {
    let text = text.trim().trim_matches('"').trim();
    if text.is_empty() {
        return None;
    }
    for place in [
        Location::Computer,
        Location::RecycleBin,
        Location::Network,
        Location::Recent,
    ] {
        if text.eq_ignore_ascii_case(&place.title()) {
            return Some(place);
        }
    }
    if let Some(server) = text.strip_prefix(r"\\") {
        let server = server.trim_end_matches('\\');
        if !server.is_empty() && !server.contains('\\') {
            return Some(Location::Server(server.into()));
        }
    }
    let mut out = String::new();
    let mut rest = text;
    // %NAME% stands for an environment variable, as in Windows' own path bar.
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else {
            break;
        };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match var(name) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    if out.len() == 2 && out.ends_with(':') {
        out.push('\\');
    }
    let path = PathBuf::from(out);
    path.is_absolute().then_some(Location::Folder(path))
}

#[derive(Default, Clone)]
pub struct History {
    back: Vec<Location>,
    forward: Vec<Location>,
}
impl History {
    pub fn visit(&mut self, from: Location) {
        self.back.push(from);
        self.forward.clear();
    }
    pub fn back(&mut self, now: &Location) -> Option<Location> {
        let to = self.back.pop()?;
        self.forward.push(now.clone());
        Some(to)
    }
    pub fn forward(&mut self, now: &Location) -> Option<Location> {
        let to = self.forward.pop()?;
        self.back.push(now.clone());
        Some(to)
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.back.is_empty(), !self.forward.is_empty())
    }
}

#[derive(Clone, Default, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
    // FILETIME ticks, or zero when there is nothing to show.
    pub modified: u64,
    pub attributes: u32,
    pub hidden: bool,
    // Text shown in place of a file type: a drive's free space, or the folder
    // something was found in or deleted from.
    pub note: Option<String>,
    // How much room a drive has left.
    pub free: Option<u64>,
    pub selected: bool,
}
impl Entry {
    pub fn extension(&self) -> String {
        Path::new(&self.name)
            .extension()
            .filter(|_| !self.dir)
            .map_or_else(String::new, |e| e.to_string_lossy().to_lowercase())
    }
    // Stored online only: reading it would download it.
    pub fn online_only(&self) -> bool {
        // Offline, recall on open, recall on data access.
        self.attributes & (0x1000 | 0x0004_0000 | 0x0040_0000) != 0
    }
    pub fn kept_offline(&self) -> bool {
        self.attributes & 0x0008_0000 != 0
    }
}

pub fn entry_of(path: PathBuf, name: OsString, data: &std::fs::Metadata) -> Entry {
    let attributes = data.file_attributes();
    let dir = attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    Entry {
        name: name.to_string_lossy().into_owned(),
        path,
        dir,
        size: if dir { 0 } else { data.file_size() },
        modified: data.last_write_time(),
        attributes,
        hidden: attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0,
        ..Default::default()
    }
}

pub fn list(folder: &Path) -> Result<Vec<Entry>, String> {
    let explain = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "You don't have permission to open this folder.".to_string()
        }
        std::io::ErrorKind::NotFound => "This folder isn't there any more.".to_string(),
        _ => e.to_string(),
    };
    let mut out = Vec::new();
    for item in std::fs::read_dir(folder).map_err(explain)? {
        let Ok(item) = item else { continue };
        let Ok(data) = item.metadata() else { continue };
        out.push(entry_of(item.path(), item.file_name(), &data));
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum Column {
    #[default]
    Name,
    Modified,
    Kind,
    Size,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum ViewKind {
    #[default]
    Details,
    Icons,
    Large,
}

fn natural(a: &str, b: &str) -> Ordering {
    let wide = |s: &str| {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    unsafe { StrCmpLogicalW(wide(a).as_ptr(), wide(b).as_ptr()).cmp(&0) }
}

const DAY: u64 = 864_000_000_000;

// The group a row belongs in: its place among the groups, then its heading.
fn group_of(e: &Entry, by: Column, now: u64) -> (u32, String) {
    match by {
        Column::Name => {
            let first = e.name.chars().next().unwrap_or(' ');
            if first.is_ascii_digit() {
                (1, "0 – 9".into())
            } else if first.is_alphabetic() {
                let upper: String = first.to_uppercase().collect();
                (2 + upper.chars().next().map_or(0, u32::from), upper)
            } else {
                (0, "Symbols".into())
            }
        }
        Column::Modified => {
            let age = now.saturating_sub(e.modified) / DAY;
            let (rank, label) = match age {
                _ if e.modified == 0 => (6, "No date"),
                0 => (0, "Past day"),
                1 => (1, "Day before"),
                2..=6 => (2, "Past week"),
                7..=30 => (3, "Past month"),
                31..=364 => (4, "Past year"),
                _ => (5, "Over a year ago"),
            };
            (rank, label.into())
        }
        Column::Kind => {
            if e.dir {
                (0, "Folders".into())
            } else {
                let x = e.extension();
                if x.is_empty() {
                    (1, "Files".into())
                } else {
                    // Alphabetical by extension, after folders.
                    let rank = x
                        .bytes()
                        .chain([0; 3])
                        .take(3)
                        .fold(0, |n, b| (n << 8) | u32::from(b));
                    (2 + rank, format!("{} files", x.to_uppercase()))
                }
            }
        }
        Column::Size => {
            let (rank, label) = match e.size {
                _ if e.dir => (0, "Folders"),
                0 => (1, "Empty"),
                1..=16_383 => (2, "Tiny (under 16 KB)"),
                16_384..=1_048_575 => (3, "Small (under 1 MB)"),
                1_048_576..=134_217_727 => (4, "Medium (under 128 MB)"),
                134_217_728..=1_073_741_823 => (5, "Large (under 1 GB)"),
                _ => (6, "Huge (over 1 GB)"),
            };
            (rank, label.into())
        }
    }
}

pub struct Order<'a> {
    pub column: Column,
    pub descending: bool,
    pub group: Option<Column>,
    pub hidden: bool,
    pub filter: &'a str,
    // Recent folders keep the order they arrive in.
    pub keep: bool,
    pub now: u64,
}

// Where each group starts, and what it is called.
pub type Groups = Vec<(usize, String)>;

// The rows to show, in order. Folders come first.
pub fn arrange(entries: &[Entry], order: &Order) -> (Vec<usize>, Groups) {
    let filter = order.filter.to_lowercase();
    let mut out: Vec<usize> = (0..entries.len())
        .filter(|&i| {
            let e = &entries[i];
            (order.hidden || !e.hidden)
                && (filter.is_empty() || e.name.to_lowercase().contains(&filter))
        })
        .collect();
    let group = |e: &Entry| order.group.map(|by| group_of(e, by, order.now));
    out.sort_by(|&a, &b| {
        let (a, b) = (&entries[a], &entries[b]);
        let grouped = group(a).cmp(&group(b));
        if order.keep {
            return grouped;
        }
        grouped.then_with(|| b.dir.cmp(&a.dir)).then_with(|| {
            let by = match order.column {
                Column::Name => Ordering::Equal,
                Column::Modified => a.modified.cmp(&b.modified),
                Column::Kind => (&a.note, a.extension()).cmp(&(&b.note, b.extension())),
                Column::Size => a.size.cmp(&b.size),
            };
            let by = by.then_with(|| natural(&a.name, &b.name));
            if order.descending { by.reverse() } else { by }
        })
    });
    let mut groups: Groups = Vec::new();
    if order.group.is_some() {
        for (at, &i) in out.iter().enumerate() {
            let label = group(&entries[i]).map(|g| g.1).unwrap_or_default();
            if groups.last().is_none_or(|g| g.1 != label) {
                groups.push((at, label));
            }
        }
    }
    (out, groups)
}

// Why a name can't be used, if it can't.
pub fn bad_name(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some("A name can't be empty.");
    }
    if name.chars().any(|c| c < ' ' || r#"\/:*?"<>|"#.contains(c)) {
        return Some(r#"A name can't contain \ / : * ? " < > |"#);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Some("A name can't end with a dot or a space.");
    }
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.ends_with(|c: char| c.is_ascii_digit());
    if numbered || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return Some("Windows keeps that name for itself.");
    }
    None
}

// "Name", then "Name (2)", keeping any extension at the end.
pub fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.into();
    }
    let (stem, extension) = match base.rfind('.') {
        Some(dot) if dot > 0 => base.split_at(dot),
        _ => (base, ""),
    };
    (2..)
        .map(|n| format!("{stem} ({n}){extension}"))
        .find(|name| !taken(name))
        .unwrap()
}

// The share of a drive that is taken, from 0 to 1.
pub fn used(free: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| 1. - (free.min(total) as f64 / total as f64) as f32)
}

pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024. && unit < UNITS.len() - 1 {
        value /= 1024.;
        unit += 1;
    }
    if value < 10. {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(name: &str, dir: bool, size: u64) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from(r"C:\x").join(name),
            dir,
            size,
            ..Default::default()
        }
    }
    fn names(list: &[Entry], order: &[usize]) -> Vec<String> {
        order.iter().map(|&i| list[i].name.clone()).collect()
    }
    fn by(column: Column) -> Order<'static> {
        Order {
            column,
            descending: false,
            group: None,
            hidden: false,
            filter: "",
            keep: false,
            now: 100 * DAY,
        }
    }

    #[test]
    fn folders_come_first_and_numbers_sort_as_numbers() {
        let mut list = vec![
            entry("file10.txt", false, 1),
            entry("file2.txt", false, 30),
            entry("zoo", true, 0),
            entry("Alpha", true, 0),
            entry(".secret", false, 5),
        ];
        list[4].hidden = true;
        let order = arrange(&list, &by(Column::Name)).0;
        assert_eq!(
            names(&list, &order),
            ["Alpha", "zoo", "file2.txt", "file10.txt"]
        );
        let mut sizes = by(Column::Size);
        sizes.descending = true;
        let order = arrange(&list, &sizes).0;
        assert_eq!(
            names(&list, &order),
            ["zoo", "Alpha", "file2.txt", "file10.txt"]
        );
        let mut all = by(Column::Name);
        all.hidden = true;
        assert_eq!(arrange(&list, &all).0.len(), 5);
        let mut found = by(Column::Name);
        found.filter = "ILE1";
        assert_eq!(names(&list, &arrange(&list, &found).0), ["file10.txt"]);
    }

    #[test]
    fn groups_keep_their_rows_together() {
        let mut list = vec![
            entry("beta", false, 5_000_000),
            entry("apple", false, 10),
            entry("avocado", true, 0),
            entry("7zip", false, 0),
        ];
        list[1].modified = 100 * DAY;
        list[0].modified = 40 * DAY;
        let mut order = by(Column::Name);
        order.group = Some(Column::Name);
        let (rows, groups) = arrange(&list, &order);
        assert_eq!(names(&list, &rows), ["7zip", "avocado", "apple", "beta"]);
        let labels: Vec<_> = groups.iter().map(|g| (g.0, g.1.as_str())).collect();
        assert_eq!(labels, [(0, "0 – 9"), (1, "A"), (3, "B")]);
        order.group = Some(Column::Modified);
        let groups = arrange(&list, &order).1;
        let labels: Vec<_> = groups.iter().map(|g| g.1.as_str()).collect();
        assert_eq!(labels, ["Past day", "Past year", "No date"]);
    }

    #[test]
    fn history_goes_back_and_forward_and_a_new_visit_drops_forward() {
        let (a, b, c) = (
            Location::Computer,
            Location::Folder(r"C:\".into()),
            Location::Folder(r"C:\Users".into()),
        );
        let mut h = History::default();
        h.visit(a.clone());
        h.visit(b.clone());
        assert_eq!(h.back(&c), Some(b.clone()));
        assert_eq!(h.back(&b), Some(a.clone()));
        assert_eq!(h.back(&a), None);
        assert_eq!(h.forward(&a), Some(b.clone()));
        h.visit(b);
        assert_eq!(h.can(), (true, false));
    }

    #[test]
    fn paths_split_into_steps_and_climb_to_the_top() {
        let at = Location::Folder(r"C:\Users\Me".into());
        let steps: Vec<_> = at.crumbs().into_iter().map(|c| c.0).collect();
        assert_eq!(steps, ["This PC", "C:", "Users", "Me"]);
        let root = Location::Folder(r"C:\".into());
        assert_eq!(root.parent(), Some(Location::Computer));
        let share = Location::Folder(r"\\nas\media".into());
        assert_eq!(share.parent(), Some(Location::Server("nas".into())));
        assert_eq!(
            Location::Server("nas".into()).parent(),
            Some(Location::Network)
        );
        assert_eq!(Location::Computer.parent(), None);
    }

    #[test]
    fn typed_paths_accept_quotes_drives_variables_and_names() {
        let var = |n: &str| (n == "HOME").then(|| r"C:\Users\Me".to_string());
        assert_eq!(
            typed(r#" "%HOME%\Docs" "#, var),
            Some(Location::Folder(r"C:\Users\Me\Docs".into()))
        );
        assert_eq!(typed("d:", var), Some(Location::Folder(r"d:\".into())));
        assert_eq!(typed("this pc", var), Some(Location::Computer));
        assert_eq!(typed("recycle bin", var), Some(Location::RecycleBin));
        assert_eq!(typed(r"\\nas", var), Some(Location::Server("nas".into())));
        assert_eq!(typed("notes", var), None);
    }

    #[test]
    fn unusable_names_are_refused() {
        for name in ["", "a/b", "what?", "end.", "end ", "con", "LPT1.txt"] {
            assert!(bad_name(name).is_some(), "{name:?}");
        }
        for name in ["a & b.txt", "résumé 履歴.pdf", ".gitignore", "com10"] {
            assert!(bad_name(name).is_none(), "{name:?}");
        }
        let taken = |n: &str| n == "New folder" || n == "New folder (2)" || n == "a.txt";
        assert_eq!(free_name("New folder", taken), "New folder (3)");
        assert_eq!(free_name("a.txt", taken), "a (2).txt");
    }

    #[test]
    fn sizes_read_like_file_sizes() {
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(250 << 30), "250 GB");
        assert_eq!(used(25, 100), Some(0.75));
        assert_eq!(used(0, 0), None);
    }
}
