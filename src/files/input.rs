// The mouse, the keyboard, typing into the window, and files dragged onto it.
use super::*;

// Where dropped files would end up.
pub(super) enum Target {
    Folder(PathBuf),
    Bin,
}

fn same_drive(a: &Path, b: &Path) -> bool {
    a.components().next() == b.components().next()
}

// The effect a drop would have: copy, move or nothing.
pub(super) fn drop_effect(
    from: &[PathBuf],
    to: &Path,
    ctrl: bool,
    shift: bool,
    allowed: u32,
) -> u32 {
    const NONE: u32 = 0;
    const COPY: u32 = 1;
    const MOVE: u32 = 2;
    // A folder can't go into itself.
    if from.is_empty() || from.iter().any(|f| to.starts_with(f)) {
        return NONE;
    }
    let moving = !ctrl && (shift || from.iter().all(|f| same_drive(f, to)));
    if moving && from.iter().all(|f| f.parent() == Some(to)) {
        return NONE;
    }
    let wanted = if moving { MOVE } else { COPY };
    // What the source forbids isn't done. A copy is the safe stand-in.
    if allowed & wanted != 0 {
        wanted
    } else {
        allowed & COPY
    }
}

impl Files {
    // Where the text box for an edit goes.
    pub(super) fn edit_rect(&self, editing: &Editing) -> Option<Rect> {
        let g = self.grid;
        let boxed = |r: Rect, left: f32| {
            [
                r[0] + g.px(left),
                r[1] + g.px(7.),
                r[2] - g.px(left + 8.),
                g.px(19.),
            ]
        };
        Some(match editing {
            Editing::Address => boxed(g.address(), 10.),
            Editing::Search => boxed(g.search(), 30.),
            Editing::Rename(path) => {
                let tab = self.tab();
                let at = tab
                    .view
                    .iter()
                    .position(|&i| tab.entries[i].path == *path)?;
                let cell = self.name_cell(at);
                let list = g.list();
                if cell[1] < list[1] || cell[1] + cell[3] > list[1] + list[3] {
                    return None;
                }
                cell
            }
        })
    }

    // An item's place on screen.
    pub(super) fn item_rect(&self, at: usize) -> Rect {
        let g = self.grid;
        let [x, y, w, h] = self.flow.items.get(at).copied().unwrap_or_default();
        let origin = g.origin();
        [origin.0 + x, origin.1 + y - self.tab().scroll, w, h]
    }
    fn name_cell(&self, at: usize) -> Rect {
        let g = self.grid;
        let item = self.item_rect(at);
        if g.view == ViewKind::Details {
            let name = g.columns()[0].2;
            [
                item[0] + g.px(34.),
                item[1] + (item[3] - g.px(19.)) / 2,
                name - g.px(38.),
                g.px(19.),
            ]
        } else {
            [
                item[0] + g.px(6.),
                item[1] + item[3] - g.px(42.),
                item[2] - g.px(12.),
                g.px(19.),
            ]
        }
    }

    pub(super) unsafe fn begin_edit(&mut self, editing: Editing, text: &str, select: usize) {
        self.end_edit(false);
        let Some(r) = self.edit_rect(&editing) else {
            return;
        };
        let edit = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            r[0],
            r[1],
            r[2],
            r[3],
            self.hwnd,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if edit.is_null() {
            return;
        }
        // Suggests folders as a path is typed.
        if editing == Editing::Address {
            SHAutoComplete(edit, SHACF_FILESYS_DIRS | SHACF_AUTOSUGGEST_FORCE_ON);
        }
        self.editing = Some((editing, edit));
        SendMessageW(edit, WM_SETFONT, self.edit_font as usize, 0);
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, select as isize);
    }
    pub(super) unsafe fn begin_address(&mut self) {
        let location = self.location();
        let text = location
            .path()
            .map_or_else(|| location.title(), |p| p.to_string_lossy().into_owned());
        let all = text.encode_utf16().count();
        self.begin_edit(Editing::Address, &text, all);
    }
    pub(super) unsafe fn begin_search(&mut self) {
        let text = self.tab().filter.clone();
        self.begin_edit(Editing::Search, &text, text.encode_utf16().count());
    }
    pub(super) unsafe fn begin_rename(&mut self) {
        if !self.location().changes() {
            return;
        }
        let Some(at) = self.tab().focus else { return };
        let Some(entry) = self.entry(at) else { return };
        if !entry.selected {
            return;
        }
        let (name, path, dir) = (entry.name.clone(), entry.path.clone(), entry.dir);
        self.reveal(at);
        // Leave the extension out of the selection, so typing keeps it.
        let stem = match name.rfind('.') {
            Some(dot) if !dir && dot > 0 => &name[..dot],
            _ => &name,
        };
        let select = stem.encode_utf16().count();
        self.begin_edit(Editing::Rename(path), &name, select);
    }

    unsafe fn typed_text(edit: HWND) -> String {
        let mut buffer = vec![0; GetWindowTextLengthW(edit) as usize + 1];
        let n = GetWindowTextW(edit, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16_lossy(&buffer[..n as usize])
    }

    pub(super) unsafe fn end_edit(&mut self, commit: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        let Some((editing, edit)) = self.editing.take() else {
            return out;
        };
        let text = Self::typed_text(edit);
        DestroyWindow(edit);
        SetFocus(self.hwnd);
        if !commit {
            return out;
        }
        match editing {
            Editing::Search => {}
            Editing::Address => match model::typed(&text, |n| std::env::var(n).ok()) {
                Some(Location::Folder(p))
                    if !p.to_string_lossy().starts_with(r"\\") && p.is_file() =>
                {
                    out.push(Effect::Open(vec![p]));
                }
                Some(to) => self.go(to, true),
                None => self.say(r"Type a full path, such as C:\Users."),
            },
            Editing::Rename(old) => {
                let current = old.file_name().map(|n| n.to_string_lossy().into_owned());
                let Some(parent) = old.parent() else {
                    return out;
                };
                if current.as_deref() == Some(&text) {
                    return out;
                }
                let target = parent.join(&text);
                let same = current
                    .as_ref()
                    .is_some_and(|c| c.to_lowercase() == text.to_lowercase());
                if let Some(why) = model::bad_name(&text) {
                    self.say(why);
                } else if !same && target.exists() {
                    // Renaming onto another file could replace it.
                    self.say("Something here already has that name.");
                } else {
                    out.push(Effect::Start(ops::Op::Rename {
                        item: old,
                        name: text,
                    }));
                }
            }
        }
        out
    }

    // Enter in the search box looks inside folders too.
    unsafe fn search_deeper(&mut self) {
        let Some((Editing::Search, edit)) = &self.editing else {
            return;
        };
        let query = Self::typed_text(*edit).trim().to_string();
        let root = match self.location() {
            Location::Folder(p) => p.clone(),
            Location::Search { root, .. } => root.clone(),
            _ => return,
        };
        self.end_edit(false);
        if !query.is_empty() {
            self.go(Location::Search { root, query }, true);
        }
    }

    pub(super) unsafe fn hit(&self, p: POINT) -> Hit {
        let g = self.grid;
        for i in 0..3 {
            if inside(g.button_at(i), p) {
                return Hit::Button(i);
            }
        }
        if p.x < g.side() {
            if p.y < g.px(40.) {
                return Hit::Caption;
            }
            return self
                .side_rects()
                .0
                .into_iter()
                .position(|r| inside(r, p) && p.y < g.h - g.px(12.))
                .map_or(Hit::None, Hit::Place);
        }
        if p.y < g.px(42.) {
            let n = self.tabs.len();
            for i in 0..n {
                let tab = g.tab_rect(i, n);
                if inside(tab, p) {
                    return if inside(g.tab_close(tab), p) {
                        Hit::TabClose(i)
                    } else {
                        Hit::Tab(i)
                    };
                }
            }
            return if inside(g.new_tab(n), p) {
                Hit::NewTab
            } else {
                Hit::Caption
            };
        }
        if p.y < g.px(80.) {
            for (hit, r) in [
                (Hit::Back, g.back()),
                (Hit::Forward, g.forward()),
                (Hit::Up, g.up()),
                (Hit::More, g.more()),
                (Hit::Gear, g.gear()),
                (Hit::Search, g.search()),
            ] {
                if inside(r, p) {
                    return hit;
                }
            }
            if let Some(i) = self.crumbs.iter().position(|c| inside(c.0, p)) {
                return Hit::Crumb(i);
            }
            return if inside(g.address(), p) {
                Hit::Address
            } else {
                Hit::Caption
            };
        }
        if g.pane().is_some_and(|r| inside(r, p)) {
            return Hit::Preview;
        }
        if g.view == ViewKind::Details && inside(g.header(), p) {
            let columns = g.columns();
            for (i, c) in columns.iter().enumerate().skip(1) {
                if (p.x - c.1).abs() <= g.px(4.) {
                    let _ = i;
                    return Hit::Divider(draw::width_of(c.0));
                }
            }
            return columns
                .into_iter()
                .find(|c| p.x >= c.1 && p.x < c.1 + c.2)
                .map_or(Hit::None, |c| Hit::Column(c.0));
        }
        let list = g.list();
        if !inside(list, p) {
            return Hit::None;
        }
        if let Some((track, _)) = g.scrollbar(self.tab().scroll, self.flow.height)
            && inside(track, p)
        {
            return Hit::Scroll;
        }
        let origin = g.origin();
        let Some(at) = self
            .flow
            .at(p.x - origin.0, p.y - origin.1 + self.tab().scroll)
        else {
            return Hit::List;
        };
        let item = self.item_rect(at);
        if g.view == ViewKind::Details {
            let name = g.columns()[0];
            if p.x < name.1 + name.2 {
                Hit::Row(at)
            } else {
                Hit::Space(at)
            }
        } else {
            let inset = g.px(6.);
            let core = [
                item[0] + inset,
                item[1] + inset / 2,
                item[2] - 2 * inset,
                item[3] - inset,
            ];
            if inside(core, p) {
                Hit::Row(at)
            } else {
                Hit::List
            }
        }
    }

    // A point in the list as content coordinates.
    fn content(&self, p: POINT) -> (i32, i32) {
        let origin = self.grid.origin();
        (p.x - origin.0, p.y - origin.1 + self.tab().scroll)
    }

    fn start_box(&mut self, p: POINT, keep: bool) {
        if !keep {
            self.clear_selection();
        }
        let from = self.content(p);
        let base = self.tab().entries.iter().map(|e| e.selected).collect();
        self.drag = Drag::Box {
            from,
            to: from,
            base,
        };
    }

    // Selects what the box touches, on top of what was already chosen.
    fn stretch_box(&mut self, p: POINT) {
        let end = self.content(p);
        let Drag::Box { from, to, base } = &mut self.drag else {
            return;
        };
        *to = end;
        let area = draw::between(*from, end);
        let touched: HashSet<usize> = self.flow.touching(area).into_iter().collect();
        let base = base.clone();
        let tab = &mut self.tabs[self.current];
        for (at, &i) in tab.view.iter().enumerate() {
            let held = base.get(i).copied().unwrap_or(false);
            tab.entries[i].selected = held || touched.contains(&at);
        }
    }

    // Lets go of whatever the mouse was doing.
    unsafe fn finish_drag(&mut self) -> bool {
        let was = std::mem::take(&mut self.drag);
        if matches!(was, Drag::None) {
            return false;
        }
        KillTimer(self.hwnd, BOX_TIMER);
        ReleaseCapture();
        // A click on one of several chosen items keeps just that one.
        if let Drag::Items { only: Some(at), .. } = was {
            self.click_row(at, false, false);
        }
        true
    }

    unsafe fn release(&mut self, hit: Hit, out: &mut Vec<Effect>) {
        match hit {
            Hit::Button(0) => out.push(Effect::Show(SW_MINIMIZE)),
            Hit::Button(2) => out.push(Effect::Close),
            Hit::Button(_) => out.push(Effect::Show(if IsZoomed(self.hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            })),
            Hit::Tab(i) if i != self.current => self.switch_tab(i),
            Hit::TabClose(i) => self.close_tab(i, out),
            Hit::NewTab => {
                let at = self.location().clone();
                self.new_tab(at, true);
            }
            Hit::Back => self.back(),
            Hit::Forward => self.forward(),
            Hit::Up => self.up(),
            Hit::Crumb(i) => {
                if let Some(to) = self.crumbs.get(i).map(|c| c.1.clone()) {
                    self.go(to, true);
                }
            }
            Hit::Gear => open_settings(),
            Hit::Address => self.begin_address(),
            Hit::Search => self.begin_search(),
            Hit::More => {
                let r = self.grid.more();
                let mut at = POINT {
                    x: r[0],
                    y: r[1] + r[3],
                };
                ClientToScreen(self.hwnd, &mut at);
                out.push(Effect::Menu(MenuAt::Background, at));
            }
            Hit::Place(i) => {
                if let Some(to) = self.places.get(i).map(|p| p.to.clone()) {
                    self.go(to, true);
                }
            }
            // Drives stay in letter order.
            Hit::Column(column) if *self.location() != Location::Computer => self.sort_by(column),
            _ => {}
        }
    }

    pub(super) fn sort_by(&mut self, column: Column) {
        if self.sort == column {
            self.descending = !self.descending;
        } else {
            self.sort = column;
            // Newest and largest are usually what is being looked for.
            self.descending = matches!(column, Column::Modified | Column::Size);
        }
        self.tab_mut().scroll = 0;
        self.arrange();
    }

    pub(super) fn set_view(&mut self, view: ViewKind) {
        self.grid.view = view;
        self.tab_mut().scroll = 0;
        self.relayout();
        if let Some(at) = self.tab().focus {
            self.reveal(at);
        }
    }
    fn zoom(&mut self, closer: bool) {
        let view = match (self.grid.view, closer) {
            (ViewKind::Details, true) => ViewKind::Icons,
            (ViewKind::Icons, true) => ViewKind::Large,
            (ViewKind::Large, false) => ViewKind::Icons,
            (ViewKind::Icons, false) => ViewKind::Details,
            (same, _) => same,
        };
        if view != self.grid.view {
            self.set_view(view);
        }
    }

    unsafe fn key(&mut self, key: u16, alt: bool, out: &mut Vec<Effect>) -> bool {
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        let shift = GetKeyState(VK_SHIFT as i32) < 0;
        if alt {
            match key {
                VK_LEFT => self.back(),
                VK_RIGHT => self.forward(),
                VK_UP => self.up(),
                VK_RETURN => {
                    if let Some(path) = self.selected().into_iter().next() {
                        out.push(Effect::Verb("properties", path));
                    }
                }
                VK_F4 => out.push(Effect::Close),
                0x44 => self.begin_address(), // Alt+D
                0x50 => {
                    self.grid.preview = !self.grid.preview;
                    self.relayout();
                } // Alt+P
                _ => return false,
            }
            return true;
        }
        if ctrl {
            match key {
                0x41 => self.select_all(),
                0x43 => self.clip(false, out),
                0x58 => self.clip(true, out),
                0x56 => self.paste(out),
                0x5A => self.undo_last(out),
                0x46 => self.begin_search(),
                VK_OEM_COMMA => open_settings(),
                0x4C => self.begin_address(),
                0x48 => {
                    self.hidden = !self.hidden;
                    self.arrange();
                }
                0x4E if shift => self.new_item(true, out),
                0x4E => out.push(Effect::NewWindow(self.location().clone())),
                0x54 => {
                    let at = self.location().clone();
                    self.new_tab(at, true);
                }
                0x57 => self.close_tab(self.current, out),
                VK_TAB => {
                    let n = self.tabs.len();
                    let step = if shift { n - 1 } else { 1 };
                    self.switch_tab((self.current + step) % n);
                }
                _ => return false,
            }
            return true;
        }
        let count = self.tab().view.len();
        let last = count.saturating_sub(1);
        let grid = self.grid.view != ViewKind::Details;
        let page = self.grid.list()[3];
        let from = self.tab().focus;
        let toward = |t| Some(from.map_or(0, |f| self.flow.neighbour(f, t)));
        let target = match key {
            VK_UP => toward(flow::Toward::Up),
            VK_DOWN => toward(flow::Toward::Down),
            VK_LEFT if grid => toward(flow::Toward::Left),
            VK_RIGHT if grid => toward(flow::Toward::Right),
            VK_PRIOR => Some(self.flow.page(from.unwrap_or(0), page, false)),
            VK_NEXT => Some(self.flow.page(from.unwrap_or(0), page, true)),
            VK_HOME => Some(0),
            VK_END => Some(last),
            _ => None,
        };
        if let Some(to) = target {
            if count > 0 {
                self.click_row(to, false, shift);
                self.reveal(to);
            }
            return true;
        }
        match key {
            VK_RETURN => self.open(out),
            VK_BACK => self.back(),
            VK_F2 => self.begin_rename(),
            VK_F5 => {
                self.tab_mut().message = None;
                self.load();
            }
            VK_DELETE => self.delete(shift, out),
            VK_ESCAPE => {
                if !self.tab().filter.is_empty() {
                    self.tab_mut().filter.clear();
                    self.arrange();
                } else {
                    self.clear_selection();
                    self.cut.clear();
                }
                self.tab_mut().message = None;
            }
            VK_APPS => self.keyboard_menu(out),
            VK_F10 if shift => self.keyboard_menu(out),
            _ => return false,
        }
        true
    }
    unsafe fn keyboard_menu(&mut self, out: &mut Vec<Effect>) {
        let g = self.grid;
        let chosen = self
            .tab()
            .focus
            .filter(|&at| self.entry(at).is_some_and(|e| e.selected));
        let (mut at, kind) = match chosen {
            Some(n) => {
                self.reveal(n);
                let r = self.item_rect(n);
                (
                    POINT {
                        x: r[0] + g.px(40.),
                        y: r[1] + r[3],
                    },
                    MenuAt::Items,
                )
            }
            None => {
                let l = g.list();
                (
                    POINT {
                        x: l[0] + g.px(40.),
                        y: l[1],
                    },
                    MenuAt::Background,
                )
            }
        };
        ClientToScreen(self.hwnd, &mut at);
        out.push(Effect::Menu(kind, at));
    }

    // Typing letters jumps to the next name that starts with them.
    fn jump(&mut self, c: char) {
        if self.typed.1.elapsed().as_millis() > 900 {
            self.typed.0.clear();
        }
        self.typed.0.extend(c.to_lowercase());
        self.typed.1 = Instant::now();
        let n = self.tab().view.len();
        let start = self.tab().focus.map_or(0, |f| {
            // A fresh letter moves on; more letters may stay where they are.
            f + usize::from(self.typed.0.chars().count() == 1)
        });
        let found = (0..n).map(|i| (start + i) % n).find(|&at| {
            self.entry(at)
                .is_some_and(|e| e.name.to_lowercase().starts_with(&self.typed.0))
        });
        if let Some(at) = found {
            self.click_row(at, false, false);
            self.reveal(at);
        }
    }

    // ---- Files dragged over the window ----

    // Where files dropped at a point would go.
    pub(super) unsafe fn target_at(&self, p: POINT) -> Option<(Hit, Target)> {
        let hit = self.hit(p);
        let folder = |to: &Location| match to {
            Location::Folder(p) => Some(Target::Folder(p.clone())),
            Location::RecycleBin => Some(Target::Bin),
            _ => None,
        };
        let target = match hit {
            // Nothing goes inside a deleted folder; a drop here is a delete.
            Hit::Row(_) | Hit::Space(_) if *self.location() == Location::RecycleBin => {
                return Some((Hit::List, Target::Bin));
            }
            Hit::Row(at) | Hit::Space(at) => {
                let entry = self.entry(at)?;
                let into =
                    entry.dir && (self.location().changes() || self.location().path().is_none());
                if into {
                    Some(Target::Folder(entry.path.clone()))
                } else {
                    return folder(self.location()).map(|t| (Hit::List, t));
                }
            }
            Hit::List => folder(self.location()),
            Hit::Place(i) => folder(&self.places.get(i)?.to),
            Hit::Crumb(i) => folder(&self.crumbs.get(i)?.1),
            Hit::Tab(i) | Hit::TabClose(i) => folder(&self.tabs.get(i)?.location),
            _ => None,
        };
        Some((hit, target?))
    }

    pub(super) unsafe fn drag_over(
        &mut self,
        p: POINT,
        ctrl: bool,
        shift: bool,
        allowed: u32,
    ) -> u32 {
        let found = self.target_at(p);
        let (hit, effect) = match found {
            Some((hit, Target::Folder(to))) => {
                (hit, drop_effect(&self.dropping, &to, ctrl, shift, allowed))
            }
            // The Recycle Bin takes things by moving them.
            Some((hit, Target::Bin)) => (hit, u32::from(!self.dropping.is_empty()) * (allowed & 2)),
            None => (Hit::None, 0),
        };
        let drop = (effect != 0).then_some(hit);
        if drop != self.drop {
            self.drop = drop;
            self.redraw();
        }
        effect
    }

    pub(super) unsafe fn dropped(
        &mut self,
        p: POINT,
        ctrl: bool,
        shift: bool,
        allowed: u32,
    ) -> (u32, Vec<Effect>) {
        let found = self.target_at(p);
        let from = std::mem::take(&mut self.dropping);
        self.drop = None;
        let mut out = Vec::new();
        let effect = match found {
            Some((_, Target::Folder(to))) => {
                let effect = drop_effect(&from, &to, ctrl, shift, allowed);
                match effect {
                    1 => out.push(Effect::Start(ops::Op::Copy { from, to })),
                    2 => out.push(Effect::Start(ops::Op::Move { from, to })),
                    _ => {}
                }
                effect
            }
            Some((_, Target::Bin)) if !from.is_empty() && allowed & 2 != 0 => {
                out.push(Effect::Start(ops::Op::Delete {
                    items: from,
                    forever: false,
                }));
                2
            }
            _ => 0,
        };
        self.redraw();
        (effect, out)
    }

    pub(super) unsafe fn message(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<Vec<Effect>> {
        let mut out = Vec::new();
        let point = POINT {
            x: (l & 0xffff) as u16 as i16 as i32,
            y: (l >> 16) as u16 as i16 as i32,
        };
        // Modifiers as the mouse message reports them.
        let (shift, ctrl) = (w & 0x4 != 0, w & 0x8 != 0);
        match msg {
            WM_SIZE => {
                let mut r: RECT = zeroed();
                GetClientRect(self.hwnd, &mut r);
                if r.right <= 0 || r.bottom <= 0 {
                    return Some(out);
                }
                self.end_edit(false);
                (self.grid.w, self.grid.h) = (r.right, r.bottom);
                self.relayout();
            }
            WM_REDRAW => {}
            RELOAD => {
                out = self.end_edit(true);
                self.reload();
            }
            WM_DPICHANGED => {
                self.dpi = (w & 0xffff) as f32 / 96.;
                self.rescale();
                self.relayout();
                return None;
            }
            WM_MOUSEMOVE => match self.drag {
                Drag::Scroll(grab) => {
                    let height = self.flow.height;
                    if let Some((track, thumb)) = self.grid.scrollbar(self.tab().scroll, height) {
                        let travel = (track[3] - thumb[3]).max(1);
                        let at = (point.y - grab - track[1]).clamp(0, travel);
                        let to = i64::from(at) * i64::from(self.most_scroll()) / i64::from(travel);
                        self.tab_mut().scroll = to as i32;
                    }
                }
                Drag::Column { which, right } => {
                    let g = self.grid;
                    let spare = g.columns()[0].2 - g.px(180.);
                    let most =
                        f32::from(self.grid.widths[which] as u16) + spare.max(0) as f32 / g.k;
                    let wanted = ((right - point.x) as f32 / g.k).min(most);
                    self.grid.widths[which] = wanted.clamp(60., 600.) as u32;
                }
                Drag::Items { from, .. } => {
                    let slack = (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG));
                    if (point.x - from.x).abs() < slack.0 && (point.y - from.y).abs() < slack.1 {
                        return Some(out);
                    }
                    self.drag = Drag::None;
                    self.pressed = Hit::None;
                    ReleaseCapture();
                    let paths = self.selected();
                    if !paths.is_empty() && self.location().copies() {
                        out.push(Effect::DragOut(paths, self.location().changes()));
                    }
                    return Some(out);
                }
                Drag::Box { .. } => self.stretch_box(point),
                Drag::None => {
                    let mut leave = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut leave);
                    let hit = self.hit(point);
                    if hit == self.hover {
                        return Some(out);
                    }
                    self.hover = hit;
                }
            },
            WM_SETCURSOR => {
                if (l & 0xffff) as u32 != HTCLIENT {
                    return None;
                }
                let resizing = matches!(self.drag, Drag::Column { .. })
                    || matches!(self.hover, Hit::Divider(_));
                if !resizing {
                    return None;
                }
                SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
                return Some(out);
            }
            WM_LEAVE | WM_NCMOUSEMOVE => {
                if self.hover == Hit::None {
                    return None;
                }
                self.hover = Hit::None;
                if msg == WM_NCMOUSEMOVE {
                    self.redraw();
                    return None;
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                // Cleared first: finishing a name may have something to say.
                self.tab_mut().message = None;
                out = self.end_edit(true);
                SetFocus(self.hwnd);
                let hit = self.hit(point);
                self.pressed = hit;
                let twice = msg == WM_LBUTTONDBLCLK && !ctrl && !shift;
                // With single clicks, a double click has already opened.
                if twice && self.look.single_click && matches!(hit, Hit::Row(_)) {
                    self.pressed = Hit::None;
                    return Some(out);
                }
                match hit {
                    Hit::Row(at) | Hit::Space(at) if twice => {
                        self.click_row(at, false, false);
                        self.open(&mut out);
                    }
                    Hit::Row(at) => {
                        let chosen = self.entry(at).is_some_and(|e| e.selected);
                        let mut only = None;
                        if chosen && !ctrl && !shift {
                            // Kept as it is until it is clear this isn't a
                            // drag of everything chosen.
                            self.tab_mut().focus = Some(at);
                            only = Some(at);
                        } else {
                            self.click_row(at, ctrl, shift);
                        }
                        if self.entry(at).is_some_and(|e| e.selected) {
                            self.drag = Drag::Items { from: point, only };
                            SetCapture(self.hwnd);
                        }
                    }
                    Hit::Space(at) => {
                        if ctrl || shift {
                            self.click_row(at, ctrl, shift);
                        } else {
                            self.click_row(at, false, false);
                            self.start_box(point, false);
                            self.click_row(at, false, false);
                            SetCapture(self.hwnd);
                        }
                    }
                    Hit::List => {
                        self.start_box(point, ctrl || shift);
                        SetCapture(self.hwnd);
                        SetTimer(self.hwnd, BOX_TIMER, 40, None);
                    }
                    Hit::Divider(which) => {
                        let right = self
                            .grid
                            .columns()
                            .into_iter()
                            .find(|c| c.0 != Column::Name && draw::width_of(c.0) == which)
                            .map(|c| c.1 + c.2);
                        if let Some(right) = right {
                            self.drag = Drag::Column { which, right };
                            SetCapture(self.hwnd);
                        }
                    }
                    Hit::Scroll => {
                        let scroll = self.tab().scroll;
                        if let Some((_, thumb)) = self.grid.scrollbar(scroll, self.flow.height) {
                            if inside(thumb, point) {
                                self.drag = Drag::Scroll(point.y - thumb[1]);
                                SetCapture(self.hwnd);
                            } else {
                                let page = self.grid.list()[3];
                                self.scroll(if point.y < thumb[1] { -page } else { page });
                            }
                        }
                    }
                    _ => {}
                }
                // Choosing something else outranks reselecting a renamed item.
                if matches!(hit, Hit::Row(_) | Hit::Space(_) | Hit::List) {
                    self.tab_mut().wanted.clear();
                }
            }
            WM_LBUTTONUP => {
                // Still an item press means the pointer never dragged it.
                let clicked = matches!(self.drag, Drag::Items { .. });
                let dragged = self.finish_drag();
                let hit = self.hit(point);
                if hit == std::mem::take(&mut self.pressed) {
                    if !dragged {
                        self.release(hit, &mut out);
                    } else if clicked
                        && self.look.single_click
                        && !ctrl
                        && !shift
                        && matches!(hit, Hit::Row(_))
                    {
                        self.open(&mut out);
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if l as HWND != self.hwnd {
                    KillTimer(self.hwnd, BOX_TIMER);
                    self.drag = Drag::None;
                }
            }
            WM_MBUTTONUP => match self.hit(point) {
                Hit::Tab(i) | Hit::TabClose(i) => self.close_tab(i, &mut out),
                Hit::Row(at) | Hit::Space(at) => {
                    if let Some(path) = self.entry(at).filter(|e| e.dir).map(|e| e.path.clone()) {
                        self.new_tab(Location::Folder(path), false);
                    }
                }
                Hit::Place(i) => {
                    if let Some(to) = self.places.get(i).map(|p| p.to.clone()) {
                        self.new_tab(to, false);
                    }
                }
                _ => {}
            },
            WM_RBUTTONDOWN => {
                out = self.end_edit(true);
                SetFocus(self.hwnd);
                match self.hit(point) {
                    Hit::Row(at) | Hit::Space(at) => {
                        if !self.entry(at).is_some_and(|e| e.selected) {
                            self.click_row(at, false, false);
                        }
                        self.tab_mut().focus = Some(at);
                    }
                    Hit::List => self.clear_selection(),
                    _ => {}
                }
            }
            WM_RBUTTONUP => {
                let kind = match self.hit(point) {
                    Hit::Row(_) | Hit::Space(_) => Some(MenuAt::Items),
                    Hit::List => Some(MenuAt::Background),
                    Hit::Place(i) => Some(MenuAt::Place(i)),
                    Hit::Tab(i) | Hit::TabClose(i) => Some(MenuAt::Tab(i)),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let mut at = point;
                    ClientToScreen(self.hwnd, &mut at);
                    out.push(Effect::Menu(kind, at));
                }
            }
            // The mouse's own back and forward buttons.
            WM_XBUTTONUP => {
                if (w >> 16) & 0xffff == 1 {
                    self.back();
                } else {
                    self.forward();
                }
            }
            WM_MOUSEWHEEL => {
                out = self.end_edit(true);
                let notches = i32::from((w >> 16) as u16 as i16);
                let mut at = point;
                ScreenToClient(self.hwnd, &mut at);
                if ctrl {
                    self.zoom(notches > 0);
                } else if at.x < self.grid.side() {
                    self.side_scroll = (self.side_scroll - notches * self.grid.px(30.) / 120)
                        .clamp(0, self.most_side_scroll());
                } else {
                    let step = if self.grid.view == ViewKind::Details {
                        self.grid.row() * 3
                    } else {
                        self.grid.px(90.)
                    };
                    self.scroll(-notches * step / 120);
                }
                self.hover = Hit::None;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.key(
                    w as u16,
                    msg == WM_SYSKEYDOWN && l & (1 << 29) != 0,
                    &mut out,
                ) {
                    return None;
                }
            }
            WM_CHAR => {
                let c = char::from_u32(w as u32).filter(|c| !c.is_control());
                if let Some(c) = c
                    && GetKeyState(VK_CONTROL as i32) >= 0
                {
                    self.jump(c);
                }
            }
            WM_EDIT => {
                let current = self.editing.as_ref().is_some_and(|e| e.1 as isize == l);
                if !current {
                    return Some(out);
                }
                match w as u32 {
                    EN_KILLFOCUS => {
                        // Leaving a name keeps what was typed, as Windows does.
                        let keep = !matches!(self.editing, Some((Editing::Address, _)));
                        out = self.end_edit(keep);
                    }
                    EN_CHANGE => {
                        let Some((Editing::Search, edit)) = &self.editing else {
                            return Some(out);
                        };
                        let text = Self::typed_text(*edit);
                        // In search results the box starts a new search.
                        if matches!(self.location(), Location::Search { .. }) {
                            return Some(out);
                        }
                        self.tab_mut().filter = text;
                        self.tab_mut().scroll = 0;
                        self.arrange();
                    }
                    key if key == VK_RETURN as u32 => {
                        if matches!(self.editing, Some((Editing::Search, _))) {
                            self.search_deeper();
                        } else {
                            out = self.end_edit(true);
                        }
                    }
                    key if key == VK_ESCAPE as u32 => {
                        if matches!(self.editing, Some((Editing::Search, _))) {
                            self.tab_mut().filter.clear();
                            self.arrange();
                        }
                        self.end_edit(false);
                    }
                    _ => return Some(out),
                }
            }
            WM_LISTED => self.arrive(),
            WM_PREVIEWED => self.receive_previews(),
            WM_ICONS => {
                while let Ok((path, icon)) = self.icon_results.try_recv() {
                    let icon = icon as HICON;
                    let image = paint::icon_image(icon, self.grid.px(32.));
                    if !icon.is_null() {
                        DestroyIcon(icon);
                    }
                    self.icons
                        .insert(path.to_string_lossy().into_owned(), image);
                }
            }
            WM_DONE => {
                self.finished();
                if self.closing && self.working == 0 {
                    out.push(Effect::Destroy);
                    return Some(out);
                }
            }
            WM_TIMER if w == BOX_TIMER => {
                // Scrolls while a box is pulled past the top or bottom.
                let mut at: POINT = zeroed();
                GetCursorPos(&mut at);
                ScreenToClient(self.hwnd, &mut at);
                let list = self.grid.list();
                let past = if at.y < list[1] {
                    at.y - list[1]
                } else {
                    (at.y - list[1] - list[3]).max(0)
                };
                if past == 0 || !matches!(self.drag, Drag::Box { .. }) {
                    return Some(out);
                }
                self.scroll(past.clamp(-self.grid.px(30.), self.grid.px(30.)));
                self.stretch_box(at);
            }
            WM_TIMER => {
                if self.watch != INVALID_HANDLE_VALUE
                    && WaitForSingleObject(self.watch, 0) == WAIT_OBJECT_0
                {
                    FindNextChangeNotification(self.watch);
                    self.changed = true;
                }
                if !self.changed || self.editing.is_some() || self.tab().loading || self.working > 0
                {
                    return Some(out);
                }
                self.load();
                return Some(out);
            }
            WM_ACTIVATE => {
                if w & 0xffff != 0 {
                    self.refresh_places();
                    // Drives that aren't watched are read again on return.
                    if self.watch == INVALID_HANDLE_VALUE
                        && !self.tab().loading
                        && self.location().path().is_some()
                    {
                        self.load();
                    }
                    self.redraw();
                }
                return None;
            }
            WM_CLOSE => {
                self.end_edit(false);
                self.remember();
                if self.working > 0 {
                    // Let the copy or move finish; its own window stays up.
                    self.closing = true;
                    ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    out.push(Effect::Destroy);
                }
                return Some(out);
            }
            _ => return None,
        }
        self.redraw();
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_name(path: &Path) -> PathBuf {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
        let short: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut long = [0u16; 1024];
        let n = unsafe { GetLongPathNameW(short.as_ptr(), long.as_mut_ptr(), 1024) } as usize;
        assert!(n > 0 && n < long.len());
        PathBuf::from(String::from_utf16_lossy(&long[..n]))
    }

    // Everything a drop does, short of Windows carrying the drag itself.
    #[test]
    fn files_dropped_on_a_folder_move_into_it() {
        let root = std::env::temp_dir().join(format!("prism-drop-{}", std::process::id()));
        std::fs::create_dir_all(root.join("into")).unwrap();
        std::fs::write(root.join("a b.txt"), "x").unwrap();
        // Dropped files come back with full names, so the folder needs them too:
        // a temp path can be in the short form, such as RUNNER~1.
        let root = long_name(&root);
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
            let data = shell::data_object(&[root.join("a b.txt")]).unwrap();
            let paths = shell::dragged(&data);
            assert_eq!(paths.len(), 1);
            let mut f = Files::new(
                Settings::default(),
                Rc::new(paint::Fonts::load()),
                null_mut(),
                1.,
                Location::Folder(root.clone()),
            );
            (f.grid.w, f.grid.h) = (1040, 640);
            f.grid.view = ViewKind::Details;
            f.grid.preview = false;
            (f.group, f.sort, f.descending) = (None, Column::Name, false);
            f.tab_mut().entries = model::list(&root).unwrap();
            f.arrange();
            let row = f.item_rect(0);
            let on_folder = POINT {
                x: row[0] + 60,
                y: row[1] + row[3] / 2,
            };
            f.dropping = paths.clone();
            // A source that only allows copying is copied from.
            assert_eq!(f.drag_over(on_folder, false, false, 1), 1);
            assert_eq!(f.drag_over(on_folder, false, false, 7), 2);
            let (effect, out) = f.dropped(on_folder, false, false, 7);
            assert_eq!(effect, 2);
            let [Effect::Start(ops::Op::Move { from, to })] = out.as_slice() else {
                panic!("expected a move");
            };
            assert!(from.len() == 1 && to.ends_with("into"));
            // On its own folder's empty space there is nothing to move.
            f.dropping = paths.clone();
            let below = POINT { x: 600, y: 500 };
            assert_eq!(f.drag_over(below, false, false, 7), 0);
            assert_eq!(f.drag_over(below, true, false, 7), 1);
            // In the Recycle Bin a drop on a deleted folder is a delete, never
            // a move into it.
            f.tab_mut().location = Location::RecycleBin;
            f.dropping = paths;
            assert_eq!(f.drag_over(on_folder, false, false, 7), 2);
            let (_, out) = f.dropped(on_folder, false, false, 7);
            assert!(matches!(
                out.as_slice(),
                [Effect::Start(ops::Op::Delete { forever: false, .. })]
            ));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn windows_menu_commands_act_on_what_was_clicked() {
        let root = std::env::temp_dir().join(format!("prism-menu-{}", std::process::id()));
        std::fs::create_dir_all(root.join("pinned")).unwrap();
        std::fs::write(root.join("chosen.txt"), "x").unwrap();
        unsafe {
            let mut f = Files::new(
                Settings::default(),
                Rc::new(paint::Fonts::load()),
                null_mut(),
                1.,
                Location::Folder(root.clone()),
            );
            f.tab_mut().entries = model::list(&root).unwrap();
            f.arrange();
            f.select_all();
            // Something else is chosen in the list while the sidebar is used.
            // Nothing in the sidebar is cut or deleted, the home folder least
            // of all, and the chosen file is left out of it.
            let side = [root.join("pinned")];
            let home = [PathBuf::from(std::env::var_os("USERPROFILE").unwrap())];
            for verb in ["delete", "cut"] {
                assert!(f.handed_back(verb, &side, None, false).is_empty());
                assert!(f.handed_back(verb, &home, None, false).is_empty());
            }
            match f.handed_back("copy", &side, None, false).as_slice() {
                [Effect::Clip(items, false)] => assert_eq!(items, &side),
                _ => panic!("expected the pinned folder to be copied"),
            }
            match f.handed_back("paste", &side, None, false).as_slice() {
                [Effect::Paste(to)] => assert_eq!(to, &side[0]),
                _ => panic!("expected a paste into the pinned folder"),
            }
            // Opened on the list, the same commands act on those items.
            match f.handed_back("delete", &side, None, true).as_slice() {
                [Effect::Start(ops::Op::Delete { items, .. })] => assert_eq!(items, &side),
                _ => panic!("expected a delete"),
            }
            assert!(f.handed_back("rename", &side, None, false).is_empty());
            let drive = [PathBuf::from(r"C:\")];
            assert!(f.handed_back("delete", &drive, None, true).is_empty());
            assert!(f.handed_back("delete", &[], Some(&root), false).is_empty());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_drop_moves_on_the_same_drive_and_copies_across() {
        let from = [PathBuf::from(r"C:\a\file")];
        let effect = |to: &str, ctrl, shift| drop_effect(&from, Path::new(to), ctrl, shift, 7);
        assert_eq!(effect(r"C:\b", false, false), 2);
        assert_eq!(effect(r"D:\b", false, false), 1);
        assert_eq!(effect(r"D:\b", false, true), 2);
        assert_eq!(effect(r"C:\b", true, false), 1);
        // Where it already is, or inside itself.
        assert_eq!(effect(r"C:\a", false, false), 0);
        assert_eq!(effect(r"C:\a", true, false), 1);
        assert_eq!(effect(r"C:\a\file\deeper", false, false), 0);
        // A source that won't have its files moved is copied from, and one
        // that only allows moving is never turned into a copy by mistake.
        let limited = |to: &str, allowed| drop_effect(&from, Path::new(to), false, false, allowed);
        assert_eq!(limited(r"C:\b", 5), 1);
        assert_eq!(limited(r"D:\b", 2), 0);
    }
}
