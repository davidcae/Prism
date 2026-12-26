// What Files remembers between runs, apart from Prism's own settings. Several
// windows are several processes, so each change re-reads the file first.
use super::{
    lock,
    model::{Column, ViewKind},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

// How Files looks and behaves, as chosen in its Customize panel. Choices are
// plain numbers, so a value this build doesn't know never discards the file.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Look {
    // Dark, black, light.
    pub theme: u8,
    // Prism's own accent when there is none.
    pub accent: Option<[u8; 3]>,
    // Follows Prism's Liquid Glass switch when there is none.
    pub glass: Option<bool>,
    // Small, normal, large, extra large.
    pub size: u8,
    // Compact, normal, roomy.
    pub rows: u8,
    // Square, soft, round.
    pub corners: u8,
    // Narrow, normal, wide.
    pub side: u8,
    // Sidebar places switched off, by name.
    pub hidden_places: Vec<String>,
    pub pinned: bool,
    pub drives: bool,
    pub drive_bars: bool,
    // Date, type and size columns.
    pub columns: [bool; 3],
    pub status: bool,
    pub extensions: bool,
    pub single_click: bool,
    // Home, This PC, Desktop, Downloads, the last folder.
    pub start: u8,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            theme: 0,
            accent: None,
            glass: None,
            size: 1,
            rows: 1,
            corners: 1,
            side: 1,
            hidden_places: Vec::new(),
            pinned: true,
            drives: true,
            drive_bars: true,
            columns: [true; 3],
            status: true,
            extensions: true,
            single_click: false,
            start: 0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Saved {
    pub bounds: Option<[i32; 4]>,
    pub maximized: bool,
    pub sort: Column,
    pub descending: bool,
    pub hidden: bool,
    pub view: ViewKind,
    pub group: Option<Column>,
    // Widths of the date, type and size columns.
    pub widths: [u32; 3],
    pub preview: bool,
    pub pins: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub look: Look,
}
impl Default for Saved {
    fn default() -> Self {
        Self {
            bounds: None,
            maximized: false,
            sort: Column::Name,
            descending: false,
            hidden: false,
            view: ViewKind::Details,
            group: None,
            widths: [170, 150, 90],
            preview: false,
            pins: Vec::new(),
            recent: Vec::new(),
            look: Look::default(),
        }
    }
}

fn file() -> PathBuf {
    if lock::on() {
        // A locked run never touches the user's own file.
        lock::root().map_or_else(PathBuf::new, |r| r.join("files.json"))
    } else {
        super::config().with_file_name("files.json")
    }
}

pub fn read() -> Saved {
    let mut saved: Saved = fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    saved.widths = saved.widths.map(|w| w.clamp(60, 600));
    saved
}

pub fn update(change: impl FnOnce(&mut Saved)) -> Saved {
    let mut saved = read();
    change(&mut saved);
    let path = file();
    if path.as_os_str().is_empty() {
        return saved;
    }
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&saved) {
        let temporary = path.with_extension("tmp");
        if fs::write(&temporary, bytes).is_ok() {
            let _ = fs::rename(temporary, path);
        }
    }
    saved
}

pub fn visited(folder: &Path) -> Saved {
    update(|s| {
        s.recent.retain(|p| p != folder);
        s.recent.insert(0, folder.into());
        s.recent.truncate(20);
    })
}
