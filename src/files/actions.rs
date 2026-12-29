// What can be done to files: the menus, their commands, and the steps that
// have to happen outside the window's own state.
use super::*;
use windows::{
    Win32::{
        Foundation::{HWND as Window, POINT as Point, POINTL},
        System::{
            Com::IDataObject,
            Ole::{DROPEFFECT, IDropTarget, IDropTarget_Impl, RegisterDragDrop},
            SystemServices::MODIFIERKEYS_FLAGS,
        },
    },
    core::{Ref, Result, implement, s},
};

const OPEN: usize = 1;
const OPEN_WITH: usize = 2;
const NEW_WINDOW: usize = 3;
const CUT: usize = 4;
const COPY: usize = 5;
const PASTE: usize = 6;
const RENAME: usize = 7;
const DELETE: usize = 8;
const COPY_PATH: usize = 9;
const PROPERTIES: usize = 10;
const NEW_FOLDER: usize = 11;
const REFRESH: usize = 12;
const HIDDEN: usize = 13;
const EXPLORER: usize = 14;
const TERMINAL: usize = 15;
const SELECT_ALL: usize = 16;
const PASTE_INTO: usize = 17;
const FOLDER_PROPERTIES: usize = 18;
const SORT: usize = 20; // to 23
const DESCENDING: usize = 24;
const PLACE_OPEN: usize = 30;
const PLACE_WINDOW: usize = 31;
const NEW_TAB: usize = 32;
const RESTORE: usize = 40;
const PURGE: usize = 41;
const EJECT: usize = 42;
const FORMAT: usize = 43;
const SHOW_IN_FOLDER: usize = 44;
const FORGET: usize = 45;
const PIN: usize = 46;
const COMPRESS: usize = 47;
const EXTRACT: usize = 48;
const MORE_OPTIONS: usize = 50;
const EMPTY_BIN: usize = 51;
const RESTORE_ALL: usize = 52;
const UNDO: usize = 53;
const NEW_FILE: usize = 54;
const BLANK_TAB: usize = 55;
const CLEAR_RECENT: usize = 56;
const UNPIN: usize = 57;
const CUSTOMIZE: usize = 58;
const VIEW: usize = 60; // to 62
const PREVIEW: usize = 63;
const GROUP: usize = 70; // to 74
const TAB_CLOSE: usize = 80;
const TAB_OTHERS: usize = 81;
const TAB_COPY: usize = 82;

const COLUMNS: [(Column, &str); 4] = [
    (Column::Name, "Name"),
    (Column::Modified, "Date modified"),
    (Column::Kind, "Type"),
    (Column::Size, "Size"),
];

// The location a folder's path stands for; a bare computer name is its own.
fn location_of(path: &Path) -> Location {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\") {
        Some(rest) if !rest.trim_end_matches('\\').contains('\\') => {
            Location::Server(rest.trim_end_matches('\\').into())
        }
        _ => Location::Folder(path.into()),
    }
}

fn removable(root: &Path) -> bool {
    root.parent().is_none() && matches!(unsafe { GetDriveTypeW(wide_path(root).as_ptr()) }, 2 | 5)
}
fn formattable(root: &Path) -> bool {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let text = root.to_string_lossy().to_uppercase();
    root.parent().is_none()
        && !text.starts_with(&system.to_uppercase())
        && matches!(unsafe { GetDriveTypeW(wide_path(root).as_ptr()) }, 2 | 3)
}

impl Files {
    pub(super) unsafe fn open(&mut self, out: &mut Vec<Effect>) {
        let tab = self.tab();
        let chosen: Vec<(PathBuf, bool)> = tab
            .view
            .iter()
            .map(|&i| &tab.entries[i])
            .filter(|e| e.selected)
            .map(|e| (e.path.clone(), e.dir))
            .collect();
        if chosen.is_empty() {
            return;
        }
        if *self.location() == Location::RecycleBin {
            self.say("Restore it first to open it.");
            return;
        }
        if let [(path, true)] = chosen.as_slice() {
            self.go(location_of(path), true);
            return;
        }
        let files: Vec<PathBuf> = chosen
            .into_iter()
            .filter(|c| !c.1)
            .map(|c| c.0)
            .take(15)
            .collect();
        if !files.is_empty() {
            out.push(Effect::Open(files));
        }
    }

    // The chosen items as the Recycle Bin knows them.
    fn binned(&self, all: bool) -> Vec<ops::Binned> {
        let tab = self.tab();
        tab.view
            .iter()
            .map(|&i| &tab.entries[i])
            .filter(|e| all || e.selected)
            .filter_map(|e| {
                Some(ops::Binned {
                    stored: e.path.clone(),
                    original: Path::new(e.note.as_ref()?).join(&e.name),
                })
            })
            .collect()
    }

    pub(super) unsafe fn delete(&mut self, forever: bool, out: &mut Vec<Effect>) {
        let items = self.selected();
        if items.is_empty() {
            return;
        }
        match self.location() {
            Location::RecycleBin => out.push(Effect::Purge(self.binned(false))),
            Location::Recent => self.forget(&items),
            l if l.changes() => {
                out.push(Effect::Start(ops::Op::Delete { items, forever }));
            }
            _ => {}
        }
    }
    unsafe fn forget(&mut self, paths: &[PathBuf]) {
        store::update(|s| s.recent.retain(|p| !paths.contains(p)));
        self.load();
    }

    pub(super) unsafe fn clip(&mut self, cut: bool, out: &mut Vec<Effect>) {
        let paths = self.selected();
        let allowed = if cut {
            self.location().changes()
        } else {
            self.location().copies()
        };
        if !allowed || paths.is_empty() {
            return;
        }
        self.cut = if cut {
            paths.iter().cloned().collect()
        } else {
            HashSet::new()
        };
        out.push(Effect::Clip(paths, cut));
    }
    pub(super) fn paste(&mut self, out: &mut Vec<Effect>) {
        if let Some(folder) = self.location().path() {
            out.push(Effect::Paste(folder.into()));
        }
    }
    pub(super) fn select_all(&mut self) {
        let tab = self.tab_mut();
        for &i in &tab.view {
            tab.entries[i].selected = true;
        }
    }
    pub(super) fn new_item(&mut self, folder: bool, out: &mut Vec<Effect>) {
        let Some(parent) = self.location().path().map(Path::to_path_buf) else {
            return;
        };
        let base = if folder {
            "New folder"
        } else {
            "New text document.txt"
        };
        let name = model::free_name(base, |n| parent.join(n).exists());
        let tab = self.tab_mut();
        tab.filter.clear();
        tab.rename_wanted = true;
        out.push(Effect::Start(if folder {
            ops::Op::NewFolder { parent, name }
        } else {
            ops::Op::NewFile { parent, name }
        }));
    }
    pub(super) fn undo_last(&mut self, out: &mut Vec<Effect>) {
        match self.undo.pop() {
            Some((_, undo)) => out.push(Effect::Start(ops::Op::Undo(undo))),
            None => self.say("Nothing to undo."),
        }
    }

    // Takes in what finished operations did.
    pub(super) unsafe fn finished(&mut self) {
        while let Ok((id, outcome)) = self.outcomes.1.try_recv() {
            self.working = self.working.saturating_sub(1);
            if let Some(undo) = outcome.undo {
                self.undo.push(undo);
                if self.undo.len() > 30 {
                    self.undo.remove(0);
                }
            }
            let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                continue;
            };
            if outcome.status == ops::FINISHED {
                let here = tab.location.path().map(Path::to_path_buf);
                let landed: Vec<PathBuf> = outcome
                    .made
                    .iter()
                    .filter(|p| p.parent() == here.as_deref())
                    .cloned()
                    .collect();
                if !landed.is_empty() {
                    tab.wanted = landed;
                }
            } else {
                tab.wanted.clear();
                tab.rename_wanted = false;
            }
            if outcome.status == ops::FAILED {
                tab.message = Some(
                    outcome
                        .message
                        .unwrap_or_else(|| "Windows couldn't finish that.".into()),
                );
            }
        }
        // Search results are pruned rather than searched for again.
        if matches!(self.location(), Location::Search { .. }) {
            self.tab_mut().entries.retain(|e| e.path.exists());
            self.arrange();
        } else {
            self.load();
        }
    }

    unsafe fn pin(&mut self, path: &Path) {
        let saved = store::update(|s| {
            if !s.pins.iter().any(|p| p == path) {
                s.pins.push(path.into());
            }
        });
        self.pins = saved.pins;
        self.places = places(&self.pins, &self.look);
    }
    unsafe fn unpin(&mut self, path: &Path) {
        let saved = store::update(|s| s.pins.retain(|p| p != path));
        self.pins = saved.pins;
        self.places = places(&self.pins, &self.look);
    }

    unsafe fn view_menus(&self, m: HMENU) {
        let line = |m: HMENU| {
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        };
        let view = CreatePopupMenu();
        for (i, (kind, label)) in [
            (ViewKind::Details, "Details"),
            (ViewKind::Icons, "Icons"),
            (ViewKind::Large, "Large icons"),
        ]
        .into_iter()
        .enumerate()
        {
            entry(view, VIEW + i, label, self.grid.view == kind);
        }
        line(view);
        entry(view, PREVIEW, "Preview pane", self.grid.preview);
        entry(view, HIDDEN, "Hidden items", self.hidden);
        AppendMenuW(m, MF_POPUP, view as usize, wide("View").as_ptr());
        symbol_last(m, '\u{e890}');
        if *self.location() == Location::Computer {
            return;
        }
        let sort = CreatePopupMenu();
        for (i, (column, label)) in COLUMNS.into_iter().enumerate() {
            entry(sort, SORT + i, label, self.sort == column);
        }
        line(sort);
        entry(sort, DESCENDING, "Descending", self.descending);
        AppendMenuW(m, MF_POPUP, sort as usize, wide("Sort by").as_ptr());
        symbol_last(m, '\u{e8cb}');
        let group = CreatePopupMenu();
        entry(group, GROUP, "None", self.group.is_none());
        for (i, (column, label)) in COLUMNS.into_iter().enumerate() {
            entry(group, GROUP + 1 + i, label, self.group == Some(column));
        }
        AppendMenuW(m, MF_POPUP, group as usize, wide("Group by").as_ptr());
        symbol_last(m, '\u{f168}');
    }

    // The menu for what was right-clicked.
    pub(super) unsafe fn menu(&mut self, kind: &MenuAt) -> HMENU {
        let m = CreatePopupMenu();
        let line = |m: HMENU| {
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        };
        match kind {
            MenuAt::Items => {
                let tab = self.tab();
                let chosen: Vec<&Entry> = tab
                    .view
                    .iter()
                    .map(|&i| &tab.entries[i])
                    .filter(|e| e.selected)
                    .collect();
                let Some(first) = chosen.first() else {
                    return m;
                };
                let one = chosen.len() == 1;
                let location = self.location();
                if *location == Location::RecycleBin {
                    action(m, RESTORE, "Restore", '\u{e777}');
                    action(m, PURGE, "Delete permanently", '\u{e74d}');
                    return m;
                }
                action(m, OPEN, "Open", '\u{e8a7}');
                if one && !first.dir {
                    action(m, OPEN_WITH, "Open with…", '\u{e7ac}');
                }
                if one && first.dir {
                    action(m, NEW_TAB, "Open in new tab", '\u{e7c3}');
                    action(m, NEW_WINDOW, "Open in new window", '\u{e78b}');
                }
                if one && matches!(location, Location::Search { .. } | Location::Recent) {
                    action(m, SHOW_IN_FOLDER, "Open file location", '\u{e838}');
                }
                if location.copies() {
                    line(m);
                    if location.changes() {
                        action(m, CUT, "Cut", '\u{e8c6}');
                    }
                    action(m, COPY, "Copy", '\u{e8c8}');
                    if one && first.dir && ops::clipboard_has_files() {
                        action(m, PASTE_INTO, "Paste into folder", '\u{e77f}');
                    }
                }
                if location.changes() {
                    line(m);
                    if one {
                        action(m, RENAME, "Rename", '\u{e8ac}');
                    }
                    action(m, DELETE, "Delete", '\u{e74d}');
                    line(m);
                    action(m, COMPRESS, "Compress to zip", '\u{f012}');
                    if one && first.extension() == "zip" {
                        action(m, EXTRACT, "Extract all", '\u{e8b7}');
                    }
                }
                line(m);
                if *location == Location::Recent {
                    action(m, FORGET, "Remove from Recent", '\u{e894}');
                }
                let network = matches!(location, Location::Network | Location::Server(_));
                if one && first.dir && !network && !self.pins.contains(&first.path) {
                    action(m, PIN, "Pin to sidebar", '\u{e718}');
                }
                action(m, COPY_PATH, "Copy as path", '\u{e71b}');
                if one && removable(&first.path) {
                    action(m, EJECT, "Eject", '\u{f847}');
                }
                if one && formattable(&first.path) {
                    action(m, FORMAT, "Format…", '\u{eda2}');
                }
                if !network {
                    if one {
                        action(m, PROPERTIES, "Properties", '\u{e946}');
                    }
                    line(m);
                    action(m, MORE_OPTIONS, "More options…", '\u{e712}');
                }
            }
            MenuAt::Background => {
                let location = self.location();
                let folder = location.path().is_some();
                if let Some((word, _)) = self.undo.last()
                    && location.changes()
                {
                    action(m, UNDO, &format!("Undo {word}"), '\u{e7a7}');
                    line(m);
                }
                if folder {
                    let new = CreatePopupMenu();
                    action(new, NEW_FOLDER, "Folder", '\u{e8f4}');
                    action(new, NEW_FILE, "Text file", '\u{e8a5}');
                    AppendMenuW(m, MF_POPUP, new as usize, wide("New").as_ptr());
                    symbol_last(m, '\u{e710}');
                    if ops::clipboard_has_files() {
                        action(m, PASTE, "Paste", '\u{e77f}');
                    }
                }
                if *location == Location::RecycleBin {
                    action(m, RESTORE_ALL, "Restore all items", '\u{e777}');
                    action(m, EMPTY_BIN, "Empty Recycle Bin", '\u{e74d}');
                }
                if location.copies() {
                    action(m, SELECT_ALL, "Select all", '\u{e8b3}');
                }
                line(m);
                self.view_menus(m);
                action(m, CUSTOMIZE, "Customize…", '\u{e713}');
                action(m, REFRESH, "Refresh", '\u{e72c}');
                if *location == Location::Recent {
                    action(m, CLEAR_RECENT, "Clear recent folders", '\u{e894}');
                }
                line(m);
                action(m, BLANK_TAB, "New tab", '\u{e7c3}');
                if let Some(path) = location.path() {
                    if !self.pins.iter().any(|p| p == path) {
                        action(m, PIN, "Pin this folder", '\u{e718}');
                    }
                    action(m, EXPLORER, "Open in Windows Explorer", '\u{e8b7}');
                    action(m, TERMINAL, "Open in Terminal", '\u{e756}');
                    action(m, FOLDER_PROPERTIES, "Folder properties", '\u{e946}');
                    line(m);
                    action(m, MORE_OPTIONS, "More options…", '\u{e712}');
                }
            }
            MenuAt::Place(i) => {
                let Some(place) = self.places.get(*i) else {
                    return m;
                };
                action(m, PLACE_OPEN, "Open", '\u{e8a7}');
                action(m, NEW_TAB, "Open in new tab", '\u{e7c3}');
                action(m, PLACE_WINDOW, "Open in new window", '\u{e78b}');
                if place.to == Location::RecycleBin {
                    line(m);
                    action(m, EMPTY_BIN, "Empty Recycle Bin", '\u{e74d}');
                }
                if let Some(path) = place.to.path() {
                    line(m);
                    let drive = path.parent().is_none();
                    if place.pinned {
                        action(m, UNPIN, "Unpin", '\u{e77a}');
                    } else if !drive && !self.pins.iter().any(|p| p == path) {
                        action(m, PIN, "Pin to sidebar", '\u{e718}');
                    }
                    if removable(path) {
                        action(m, EJECT, "Eject", '\u{f847}');
                    }
                    if formattable(path) {
                        action(m, FORMAT, "Format…", '\u{eda2}');
                    }
                    action(m, PROPERTIES, "Properties", '\u{e946}');
                    action(m, MORE_OPTIONS, "More options…", '\u{e712}');
                }
            }
            MenuAt::Tab(_) => {
                action(m, TAB_COPY, "Duplicate tab", '\u{e8c8}');
                action(m, TAB_CLOSE, "Close tab", '\u{e8bb}');
                if self.tabs.len() > 1 {
                    action(m, TAB_OTHERS, "Close other tabs", '\u{e894}');
                }
            }
        }
        m
    }

    pub(super) unsafe fn command(&mut self, id: usize, kind: MenuAt, at: POINT) -> Vec<Effect> {
        let mut out = Vec::new();
        let folder = self.location().path().map(Path::to_path_buf);
        // What the command is about: the place clicked, or what is chosen.
        let place = match kind {
            MenuAt::Place(i) => self.places.get(i).map(|p| p.to.clone()),
            _ => None,
        };
        let target = match &place {
            Some(to) => to.path().map(Path::to_path_buf),
            None => self.selected().into_iter().next(),
        };
        match id {
            OPEN => self.open(&mut out),
            OPEN_WITH => out.extend(target.map(|p| Effect::Verb("openas", p))),
            NEW_TAB => match place {
                Some(to) => self.new_tab(to, true),
                None => {
                    if let Some(path) = target {
                        self.new_tab(location_of(&path), true);
                    }
                }
            },
            NEW_WINDOW => out.extend(target.map(|p| Effect::NewWindow(location_of(&p)))),
            CUT => self.clip(true, &mut out),
            COPY => self.clip(false, &mut out),
            PASTE => self.paste(&mut out),
            PASTE_INTO => out.extend(target.map(Effect::Paste)),
            RENAME => self.begin_rename(),
            DELETE => self.delete(false, &mut out),
            COPY_PATH => {
                let text: Vec<String> = self
                    .selected()
                    .iter()
                    .map(|p| format!("\"{}\"", p.display()))
                    .collect();
                out.push(Effect::Text(text.join("\r\n")));
            }
            PROPERTIES => out.extend(target.map(|p| Effect::Verb("properties", p))),
            NEW_FOLDER => self.new_item(true, &mut out),
            NEW_FILE => self.new_item(false, &mut out),
            REFRESH => self.load(),
            HIDDEN => {
                self.hidden = !self.hidden;
                self.arrange();
            }
            EXPLORER => {
                // The bar would otherwise bring this window straight back.
                let bar = FindWindowW(wide("PrismGlassTaskbar").as_ptr(), null());
                if !bar.is_null() {
                    PostMessageW(bar, crate::ALLOW_EXPLORER, 0, 0);
                }
                out.extend(
                    folder.map(|p| Effect::Run("explorer.exe", p.to_string_lossy().into_owned())),
                )
            }
            TERMINAL => {
                out.extend(folder.map(|p| Effect::Run("wt.exe", p.to_string_lossy().into_owned())))
            }
            SELECT_ALL => self.select_all(),
            FOLDER_PROPERTIES => out.extend(folder.map(|p| Effect::Verb("properties", p))),
            id if (SORT..SORT + 4).contains(&id) => {
                let column = COLUMNS[id - SORT].0;
                if column != self.sort {
                    self.sort_by(column);
                }
            }
            DESCENDING => {
                self.descending = !self.descending;
                self.arrange();
            }
            PLACE_OPEN => {
                if let Some(to) = place {
                    self.go(to, true);
                }
            }
            PLACE_WINDOW => out.extend(place.map(Effect::NewWindow)),
            RESTORE => out.push(Effect::Start(ops::Op::Restore(self.binned(false)))),
            RESTORE_ALL => out.push(Effect::Start(ops::Op::Restore(self.binned(true)))),
            PURGE => out.push(Effect::Purge(self.binned(false))),
            EMPTY_BIN => out.push(Effect::EmptyBin),
            EJECT => out.extend(target.map(Effect::Eject)),
            FORMAT => out.extend(target.map(Effect::Format)),
            SHOW_IN_FOLDER => {
                if let Some(path) = target
                    && let Some(parent) = path.parent()
                {
                    self.go(Location::Folder(parent.into()), true);
                    self.tab_mut().wanted = vec![path];
                }
            }
            FORGET => {
                let paths = self.selected();
                self.forget(&paths);
            }
            CLEAR_RECENT => {
                store::update(|s| s.recent.clear());
                self.load();
            }
            PIN => {
                if let Some(path) = target.or(folder) {
                    self.pin(&path);
                }
            }
            UNPIN => {
                if let Some(path) = target {
                    self.unpin(&path);
                }
            }
            COMPRESS => {
                let items = self.selected();
                // Beside the items, which in search results may be elsewhere.
                if let Some(parent) = items.first().and_then(|p| p.parent()) {
                    out.push(Effect::Start(ops::Op::Zip {
                        folder: parent.into(),
                        items,
                    }));
                }
            }
            EXTRACT => {
                if let Some(zip) = target
                    && let Some(to) = zip.parent().map(Path::to_path_buf)
                {
                    out.push(Effect::Start(ops::Op::Unzip { zip, to }));
                }
            }
            MORE_OPTIONS => {
                let background = matches!(kind, MenuAt::Background);
                out.push(Effect::WindowsMenu {
                    items: match place {
                        Some(_) => target.into_iter().collect(),
                        None if background => Vec::new(),
                        None => self.selected(),
                    },
                    folder: folder.filter(|_| background),
                    listed: matches!(kind, MenuAt::Items),
                    at,
                });
            }
            UNDO => self.undo_last(&mut out),
            CUSTOMIZE => open_settings(),
            BLANK_TAB => {
                let at = self.location().clone();
                self.new_tab(at, true);
            }
            id if (VIEW..VIEW + 3).contains(&id) => {
                self.set_view([ViewKind::Details, ViewKind::Icons, ViewKind::Large][id - VIEW]);
            }
            PREVIEW => {
                self.grid.preview = !self.grid.preview;
                self.relayout();
                if self.grid.preview && self.grid.pane().is_none() {
                    self.say("Widen the window to see the preview pane.");
                }
            }
            id if (GROUP..GROUP + 5).contains(&id) => {
                self.group = (id > GROUP).then(|| COLUMNS[id - GROUP - 1].0);
                self.tab_mut().scroll = 0;
                self.arrange();
            }
            TAB_CLOSE | TAB_OTHERS | TAB_COPY => {
                if let MenuAt::Tab(i) = kind
                    && i < self.tabs.len()
                {
                    match id {
                        TAB_CLOSE => self.close_tab(i, &mut out),
                        TAB_COPY => {
                            let to = self.tabs[i].location.clone();
                            self.new_tab(to, true);
                        }
                        _ => {
                            let keep = self.tabs.swap_remove(i);
                            self.tabs = vec![keep];
                            self.current = 0;
                            self.switch_tab(0);
                        }
                    }
                }
            }
            _ => {}
        }
        self.redraw();
        out
    }

    // Windows' menu hands some commands back. They act on what that menu was
    // opened on, never on whatever else is chosen in the list.
    pub(super) unsafe fn handed_back(
        &mut self,
        verb: &str,
        items: &[PathBuf],
        folder: Option<&Path>,
        listed: bool,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        // A drive or a share is never cut or deleted.
        let roots = items.iter().any(|p| p.parent().is_none());
        // As in Prism's own menus, a sidebar folder is never cut or deleted:
        // those are Home, Documents and the like.
        let changes = listed && self.location().changes();
        match verb {
            "paste" => out.extend(
                folder
                    .or(items.first().map(PathBuf::as_path))
                    .filter(|p| p.is_dir())
                    .map(|p| Effect::Paste(p.into())),
            ),
            // Empty space in a folder has nothing else to act on.
            _ if folder.is_some() || items.is_empty() => {}
            "copy" => {
                self.cut.clear();
                out.push(Effect::Clip(items.into(), false));
            }
            "cut" if changes && !roots => {
                self.cut = items.iter().cloned().collect();
                out.push(Effect::Clip(items.into(), true));
            }
            "delete" if listed && *self.location() == Location::Recent => self.forget(items),
            "delete" if changes && !roots => out.push(Effect::Start(ops::Op::Delete {
                items: items.into(),
                forever: false,
            })),
            "rename" if listed => self.begin_rename(),
            "cut" | "delete" => self.say("That can't be cut or deleted from here."),
            _ => {}
        }
        out
    }

    // Leaves a drive before it is taken away or wiped.
    unsafe fn leave(&mut self, root: &Path) {
        let current = self.current;
        for i in 0..self.tabs.len() {
            if self.tabs[i]
                .location
                .path()
                .is_some_and(|p| p.starts_with(root))
            {
                self.current = i;
                self.go(Location::Computer, true);
            }
        }
        self.current = current;
        self.relayout();
        self.title();
        self.watch();
    }
}

unsafe fn shell_open(
    owner: HWND,
    verb: Option<&str>,
    file: &[u16],
    args: *const u16,
    dir: *const u16,
) {
    let verb_text = verb.map(wide);
    let mut info: SHELLEXECUTEINFOW = zeroed();
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    // The properties sheet and "Open with" come from the item's own handler.
    info.fMask = SEE_MASK_INVOKEIDLIST;
    info.hwnd = owner;
    info.lpVerb = verb_text.as_ref().map_or(null(), |v| v.as_ptr());
    info.lpFile = file.as_ptr();
    info.lpParameters = args;
    info.lpDirectory = dir;
    info.nShow = SW_SHOWNORMAL;
    ShellExecuteExW(&mut info);
}

// Where a shortcut to a folder leads, so it opens here.
unsafe fn folder_behind(link: &Path) -> Option<PathBuf> {
    use windows::{
        Win32::{
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{Interface, PCWSTR},
    };
    let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    let file: IPersistFile = shortcut.cast().ok()?;
    file.Load(PCWSTR(wide_path(link).as_ptr()), STGM_READ)
        .ok()?;
    let mut target = [0u16; 1024];
    shortcut
        .GetPath(&mut target, std::ptr::null_mut(), 0)
        .ok()?;
    let target = PathBuf::from(from_wide(&target));
    target.is_dir().then_some(target)
}

// A locked run starts no programs and changes no drives.
fn refused() -> bool {
    if lock::on() {
        with(|f| unsafe {
            f.say("Locked to a test folder: not run.");
            f.redraw();
        });
    }
    lock::on()
}

pub(super) unsafe fn perform(hwnd: HWND, effect: Effect, fonts: &paint::Fonts) {
    let owner = Window(hwnd);
    let follow = |effects: Option<Vec<Effect>>| {
        for effect in effects.into_iter().flatten() {
            perform(hwnd, effect, fonts);
        }
    };
    match effect {
        Effect::Menu(kind, at) => {
            let Some((menu, mut s)) = with(|f| {
                f.redraw();
                // Menus take the window's colours.
                let mut s = f.s.clone();
                let palette = f.palette();
                s.style.accent = palette.accent;
                s.light = palette.light;
                s.liquid_glass = Some(f.glass_wanted() && !palette.light);
                (f.menu(&kind), s)
            }) else {
                return;
            };
            // These menus hang below the pointer whatever edge the bar is on.
            s.top = true;
            let id = paint::menu::track(menu, hwnd, at, &s, fonts);
            DestroyMenu(menu);
            if id != 0 {
                follow(with(|f| f.command(id, kind, at)));
            }
        }
        Effect::Open(files) => {
            for path in files {
                let shortcut = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
                if shortcut && let Some(folder) = folder_behind(&path) {
                    with(|f| {
                        f.go(Location::Folder(folder), true);
                        f.redraw();
                    });
                    continue;
                }
                if refused() {
                    return;
                }
                let dir = path.parent().map(wide_path);
                shell_open(
                    hwnd,
                    None,
                    &wide_path(&path),
                    null(),
                    dir.as_ref().map_or(null(), |d| d.as_ptr()),
                );
            }
        }
        Effect::Verb(verb, path) => {
            if !refused() {
                shell_open(hwnd, Some(verb), &wide_path(&path), null(), null());
            }
        }
        Effect::NewWindow(to) => {
            let arg = match &to {
                Location::Folder(path) => path.clone(),
                Location::Search { root, .. } => root.clone(),
                Location::Server(name) => format!(r"\\{name}").into(),
                other => other.title().into(),
            };
            spawn(Some(&arg));
        }
        Effect::Run(program, folder) => {
            if refused() {
                return;
            }
            let quoted = if program == "wt.exe" {
                // Terminal reads a trailing backslash as escaping the quote.
                format!("-d \"{}\\.\"", folder.trim_end_matches('\\'))
            } else {
                format!("\"{folder}\"")
            };
            shell_open(
                hwnd,
                None,
                &wide(program),
                wide(&quoted).as_ptr(),
                wide(&folder).as_ptr(),
            );
        }
        Effect::Start(op) => {
            with(|f| {
                f.working += 1;
                f.tab_mut().message = None;
                let (tab, results) = (f.tab().id, f.outcomes.0.clone());
                ops::start(hwnd as isize, WM_DONE, tab, op, results);
                f.redraw();
            });
        }
        Effect::Clip(paths, cut) => {
            if !ops::copy_to_clipboard(owner, &paths, cut) {
                with(|f| {
                    f.cut.clear();
                    f.say("The clipboard is busy. Try again.");
                    f.redraw();
                });
            }
        }
        Effect::Paste(to) => {
            let Some((from, cut)) = ops::clipboard() else {
                return;
            };
            // Moving something to where it already is does nothing.
            if cut && from.iter().all(|f| f.parent() == Some(&to)) {
                return;
            }
            with(|f| f.cut.clear());
            let op = if cut {
                ops::Op::Move { from, to }
            } else {
                ops::Op::Copy { from, to }
            };
            perform(hwnd, Effect::Start(op), fonts);
        }
        Effect::Text(text) => ops::copy_text(owner, &text),
        Effect::Show(how) => {
            ShowWindow(hwnd, how);
        }
        Effect::Close => {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        Effect::Destroy => {
            DestroyWindow(hwnd);
        }
        Effect::DragOut(paths, movable) => {
            shell::drag_out(owner, &paths, movable);
            with(|f| {
                f.drop = None;
                f.load();
                f.redraw();
            });
        }
        Effect::WindowsMenu {
            items,
            folder,
            listed,
            at,
        } => {
            let at = Point { x: at.x, y: at.y };
            let Some(verb) = shell::windows_menu(owner, &items, folder.as_deref(), listed, at)
            else {
                return;
            };
            follow(with(|f| {
                let out = f.handed_back(&verb, &items, folder.as_deref(), listed);
                f.redraw();
                out
            }));
        }
        Effect::Eject(drive) => {
            if refused() {
                return;
            }
            with(|f| f.leave(&drive));
            shell::verb(owner, &drive, s!("eject"));
            with(|f| {
                f.refresh_places();
                f.redraw();
            });
        }
        Effect::Format(drive) => {
            if refused() {
                return;
            }
            with(|f| f.leave(&drive));
            shell::format(owner, &drive);
            with(|f| {
                f.refresh_places();
                f.load();
                f.redraw();
            });
        }
        Effect::EmptyBin => {
            if refused() {
                return;
            }
            shell::empty_bin(owner);
            with(|f| {
                f.load();
                f.redraw();
            });
        }
        Effect::Purge(items) => {
            let Some(first) = items.first() else { return };
            let name = first
                .original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let what = if items.len() == 1 {
                format!("“{name}”")
            } else {
                format!("these {} items", items.len())
            };
            let question = format!("Permanently delete {what}?\n\nThis can't be undone.");
            let answer = MessageBoxW(
                hwnd,
                wide(&question).as_ptr(),
                wide("Prism Files").as_ptr(),
                MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
            );
            if answer == IDYES {
                perform(hwnd, Effect::Start(ops::Op::Purge(items)), fonts);
            }
        }
    }
}

// ---- Files dragged onto the window ----

#[implement(IDropTarget)]
struct Target {
    window: isize,
}
impl Target_Impl {
    unsafe fn client(&self, at: &POINTL) -> POINT {
        let mut p = POINT { x: at.x, y: at.y };
        ScreenToClient(self.window as HWND, &mut p);
        p
    }
    unsafe fn over(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) {
        let p = self.client(at);
        let allowed = (*effect).0;
        let wanted = with(|f| f.drag_over(p, keys.0 & 0x8 != 0, keys.0 & 0x4 != 0, allowed));
        (*effect).0 &= wanted.unwrap_or(0);
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            let paths = data.as_ref().map_or_else(Vec::new, |d| shell::dragged(d));
            with(|f| f.dropping = paths);
            self.over(keys, at, effect);
        }
        Ok(())
    }
    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe { self.over(keys, at, effect) };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        with(|f| unsafe {
            f.dropping.clear();
            f.drop = None;
            f.redraw();
        });
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            let p = self.client(at);
            let paths = data.as_ref().map_or_else(Vec::new, |d| shell::dragged(d));
            let allowed = (*effect).0;
            let found = with(|f| {
                f.dropping = paths;
                (
                    f.dropped(p, keys.0 & 0x8 != 0, keys.0 & 0x4 != 0, allowed),
                    f.fonts.clone(),
                )
            });
            let Some(((done, effects), fonts)) = found else {
                (*effect).0 = 0;
                return Ok(());
            };
            // Only a copy is reported. Moves are done here, and a source told
            // "moved" might delete the originals before they have gone.
            (*effect).0 &= if done == 1 { 1 } else { 0 };
            for e in effects {
                perform(self.window as HWND, e, &fonts);
            }
        }
        Ok(())
    }
}

// Lets the window accept files. The result must be kept while it does.
pub(super) unsafe fn accept_drops(hwnd: HWND) -> IDropTarget {
    let target: IDropTarget = Target {
        window: hwnd as isize,
    }
    .into();
    let _ = RegisterDragDrop(Window(hwnd), &target);
    target
}
