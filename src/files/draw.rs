// The explorer's picture: where everything sits, and how it is painted.
use super::*;
use flow::Shape;
use paint::{Image, readable};

// The colours everything is painted in.
#[derive(Clone, Copy)]
pub struct Palette {
    pub light: bool,
    pub text: [u8; 3],
    pub muted: [u8; 3],
    pub back: [u8; 3],
    pub field: [u8; 3],
    // Laid thinly over the background for buttons, lines and highlights.
    pub ink: [u8; 3],
    // A button that can't be used.
    pub off: [u8; 3],
    pub accent: [u8; 3],
}
pub fn luma(c: [u8; 3]) -> u32 {
    (u32::from(c[0]) * 21 + u32::from(c[1]) * 72 + u32::from(c[2]) * 7) / 100
}
// Theme 0 is dark, 1 black and 2 light.
pub fn palette(theme: u8, accent: [u8; 3]) -> Palette {
    if theme == 2 {
        // A pale accent is deepened until it shows on white.
        let mut accent = accent;
        while luma(accent) > 120 {
            accent = accent.map(|v| (u32::from(v) * 9 / 10) as u8);
        }
        return Palette {
            light: true,
            text: [28, 29, 34],
            muted: [94, 96, 108],
            back: [247, 247, 250],
            field: [255, 255, 255],
            ink: [0, 0, 0],
            off: [178, 179, 188],
            accent,
        };
    }
    let black = theme == 1;
    Palette {
        light: false,
        text: [243, 242, 247],
        muted: [160, 160, 174],
        back: if black { [0, 0, 0] } else { [22, 23, 28] },
        field: if black { [24, 24, 27] } else { [37, 38, 43] },
        ink: [255; 3],
        off: [88, 89, 100],
        accent: readable(accent),
    }
}
const CLOUD: [u8; 3] = [110, 170, 240];
const KEPT: [u8; 3] = [110, 200, 130];

// Rectangles are x, y, width, height.
pub fn inside(r: Rect, p: POINT) -> bool {
    p.x >= r[0] && p.x < r[0] + r[2] && p.y >= r[1] && p.y < r[1] + r[3]
}
// The box with two points at opposite corners.
pub fn between(a: (i32, i32), b: (i32, i32)) -> Rect {
    [
        a.0.min(b.0),
        a.1.min(b.1),
        (a.0 - b.0).abs().max(1),
        (a.1 - b.1).abs().max(1),
    ]
}
// Which saved width a column has.
pub fn width_of(column: Column) -> usize {
    match column {
        Column::Modified | Column::Name => 0,
        Column::Kind => 1,
        Column::Size => 2,
    }
}

#[derive(Clone, Copy)]
pub struct Grid {
    pub w: i32,
    pub h: i32,
    pub k: f32,
    pub view: ViewKind,
    pub preview: bool,
    pub widths: [u32; 3],
    pub row_height: f32,
    pub side_width: f32,
    // Which of the date, type and size columns are wanted.
    pub shown: [bool; 3],
    pub status: bool,
    // How far corners are rounded, against the usual.
    pub round: f32,
}
impl Grid {
    // The parts of the chosen look that change where things sit.
    pub fn fit(&mut self, look: &store::Look) {
        self.row_height = custom::ROWS[usize::from(look.rows).min(2)];
        self.side_width = custom::SIDES[usize::from(look.side).min(2)];
        self.shown = look.columns;
        self.status = look.status;
        self.round = custom::CORNERS[usize::from(look.corners).min(2)];
    }
    pub fn px(&self, n: f32) -> i32 {
        (n * self.k).round() as i32
    }
    pub fn side(&self) -> i32 {
        self.px(self.side_width)
    }
    pub fn row(&self) -> i32 {
        self.px(self.row_height)
    }
    // The strip under the list.
    pub fn foot(&self) -> i32 {
        self.px(if self.status { 28. } else { 6. })
    }
    // Minimise, maximise and close, where Windows puts them.
    pub fn button_at(&self, i: usize) -> Rect {
        [
            self.w - self.px(8. + 36. * (3 - i) as f32),
            self.px(8.),
            self.px(36.),
            self.px(30.),
        ]
    }
    pub fn tab_rect(&self, i: usize, count: usize) -> Rect {
        let x = self.side() + self.px(8.);
        let room = self.button_at(0)[0] - x - self.px(44.);
        let width = (room / count.max(1) as i32).min(self.px(190.));
        [
            x + i as i32 * width,
            self.px(8.),
            width - self.px(4.),
            self.px(30.),
        ]
    }
    pub fn tab_close(&self, tab: Rect) -> Rect {
        [
            tab[0] + tab[2] - self.px(24.),
            tab[1] + self.px(5.),
            self.px(20.),
            self.px(20.),
        ]
    }
    pub fn new_tab(&self, count: usize) -> Rect {
        let last = self.tab_rect(count, count);
        [last[0], last[1] + self.px(2.), self.px(28.), self.px(26.)]
    }
    fn button(&self, x: f32) -> Rect {
        [
            self.side() + self.px(x),
            self.px(44.),
            self.px(32.),
            self.px(32.),
        ]
    }
    pub fn back(&self) -> Rect {
        self.button(8.)
    }
    pub fn forward(&self) -> Rect {
        self.button(42.)
    }
    pub fn up(&self) -> Rect {
        self.button(84.)
    }
    pub fn more(&self) -> Rect {
        [
            self.w - self.px(40.),
            self.px(44.),
            self.px(32.),
            self.px(32.),
        ]
    }
    pub fn gear(&self) -> Rect {
        [
            self.more()[0] - self.px(36.),
            self.px(44.),
            self.px(32.),
            self.px(32.),
        ]
    }
    pub fn search(&self) -> Rect {
        let width = ((self.w - self.side()) / 4).clamp(self.px(110.), self.px(220.));
        [
            self.gear()[0] - self.px(6.) - width,
            self.px(44.),
            width,
            self.px(32.),
        ]
    }
    pub fn address(&self) -> Rect {
        let x = self.side() + self.px(124.);
        [
            x,
            self.px(44.),
            self.search()[0] - self.px(8.) - x,
            self.px(32.),
        ]
    }
    // The preview beside the list, when it is on and there is room for it.
    pub fn pane(&self) -> Option<Rect> {
        let room = self.w - self.side();
        let width = self.px(270.);
        (self.preview && room - width >= self.px(330.)).then(|| {
            let y = self.px(84.);
            [self.w - width, y, width, (self.h - self.foot() - y).max(0)]
        })
    }
    fn list_width(&self) -> i32 {
        self.w - self.side() - self.pane().map_or(0, |p| p[2])
    }
    pub fn header(&self) -> Rect {
        [self.side(), self.px(84.), self.list_width(), self.px(30.)]
    }
    pub fn list(&self) -> Rect {
        let y = self.px(if self.view == ViewKind::Details {
            116.
        } else {
            84.
        });
        [
            self.side(),
            y,
            self.list_width(),
            (self.h - self.foot() - y).max(0),
        ]
    }
    // Where the first item's top left corner is before scrolling.
    pub fn origin(&self) -> (i32, i32) {
        let l = self.list();
        (l[0] + self.px(6.), l[1] + self.px(2.))
    }
    pub fn shape(&self) -> Shape {
        let width = self.list_width() - self.px(18.);
        let (cell, grid) = match self.view {
            ViewKind::Details => ((width, self.row()), false),
            ViewKind::Icons => ((self.px(104.), self.px(100.)), true),
            ViewKind::Large => ((self.px(160.), self.px(156.)), true),
        };
        Shape {
            width,
            cell,
            heading: self.px(30.),
            grid,
        }
    }
    // Columns from the left. A narrow window drops the type, then the date.
    pub fn columns(&self) -> Vec<(Column, i32, i32)> {
        let x = self.origin().0;
        let width = self.list_width() - self.px(18.);
        let [date, kind, size] = self.widths.map(|w| self.px(w as f32));
        let [with_date, with_kind, with_size] = self.shown;
        let mut left = width - self.px(180.) - if with_size { size } else { 0 };
        let mut fixed = Vec::new();
        if with_date && left >= date {
            fixed.push((Column::Modified, date));
            left -= date;
        }
        // The type goes before the date does.
        if with_kind && left >= kind && (!with_date || !fixed.is_empty()) {
            fixed.push((Column::Kind, kind));
        }
        if with_size {
            fixed.push((Column::Size, size));
        }
        let name = width - fixed.iter().map(|c| c.1).sum::<i32>();
        let mut out = vec![(Column::Name, x, name)];
        let mut at = x + name;
        for (column, width) in fixed {
            out.push((column, at, width));
            at += width;
        }
        out
    }
    pub fn scrollbar(&self, scroll: i32, content: i32) -> Option<(Rect, Rect)> {
        let l = self.list();
        let content = content + self.px(4.);
        if content <= l[3] || l[3] <= 0 {
            return None;
        }
        let track = [l[0] + l[2] - self.px(11.), l[1], self.px(8.), l[3]];
        let size = (i64::from(l[3]) * i64::from(l[3]) / i64::from(content)) as i32;
        let size = size.max(self.px(28.)).min(l[3]);
        let most = content - l[3];
        let at = i64::from(track[3] - size) * i64::from(scroll.clamp(0, most)) / i64::from(most);
        Some((track, [track[0], track[1] + at as i32, track[2], size]))
    }
}

// Names are drawn by Windows itself, so every script and symbol a file name
// can hold has a font. GDI leaves no transparency, so it draws white on black
// and that becomes the coverage for the real colour.
pub struct Writer {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    w: i32,
    h: i32,
    pub font: HFONT,
    pub small: HFONT,
}
unsafe fn face(size: i32, weight: u32, name: &str) -> HFONT {
    CreateFontW(
        -size,
        0,
        0,
        0,
        weight as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as _,
        OUT_DEFAULT_PRECIS as _,
        CLIP_DEFAULT_PRECIS as _,
        ANTIALIASED_QUALITY as _,
        0,
        wide(name).as_ptr(),
    )
}
impl Writer {
    pub unsafe fn new(k: f32) -> Self {
        Self {
            dc: CreateCompatibleDC(null_mut()),
            bitmap: null_mut(),
            bits: null_mut(),
            w: 0,
            h: 0,
            font: face((14. * k).round() as i32, FW_NORMAL, "Segoe UI"),
            small: face((12. * k).round() as i32, FW_SEMIBOLD, "Segoe UI"),
        }
    }
    unsafe fn room(&mut self, w: i32, h: i32) {
        if w <= self.w && h <= self.h {
            return;
        }
        let (w, h) = (w.max(self.w), h.max(self.h));
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            return;
        }
        SelectObject(self.dc, bitmap);
        if !self.bitmap.is_null() {
            DeleteObject(self.bitmap);
        }
        (self.bitmap, self.bits, self.w, self.h) = (bitmap, bits.cast(), w, h);
    }
    pub unsafe fn width(&mut self, text: &str, font: HFONT) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        SelectObject(self.dc, font);
        let mut size = zeroed();
        GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut size);
        size.cx
    }
    unsafe fn paint(
        &mut self,
        im: &mut Image,
        r: Rect,
        text: &str,
        font: HFONT,
        color: [u8; 3],
        format: u32,
    ) {
        let [x, y, w, h] = r;
        if w <= 0 || h <= 0 || text.is_empty() {
            return;
        }
        self.room(w, h);
        if self.bits.is_null() {
            return;
        }
        let stride = self.w as usize * 4;
        let used = std::slice::from_raw_parts_mut(self.bits, stride * h as usize);
        used.fill(0);
        SelectObject(self.dc, font);
        SetTextColor(self.dc, 0x00ff_ffff);
        SetBkMode(self.dc, TRANSPARENT as _);
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        DrawTextW(
            self.dc,
            text.as_ptr(),
            text.len() as i32,
            &mut bounds,
            DT_NOPREFIX | DT_END_ELLIPSIS | format,
        );
        GdiFlush();
        for j in 0..h {
            for i in 0..w {
                let cover = used[j as usize * stride + i as usize * 4 + 1];
                if cover > 0 {
                    im.pixel(x + i, y + j, color, cover as f32 / 255.);
                }
            }
        }
    }
    // Draws one line, centred up and down, cut off with an ellipsis.
    pub unsafe fn line(
        &mut self,
        im: &mut Image,
        r: Rect,
        text: &str,
        font: HFONT,
        color: [u8; 3],
        right: bool,
    ) {
        let align = if right { DT_RIGHT } else { DT_LEFT };
        self.paint(im, r, text, font, color, DT_SINGLELINE | DT_VCENTER | align);
    }
    pub unsafe fn centred(
        &mut self,
        im: &mut Image,
        r: Rect,
        text: &str,
        font: HFONT,
        color: [u8; 3],
    ) {
        self.paint(
            im,
            r,
            text,
            font,
            color,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER,
        );
    }
    // Several lines, for the start of a text file.
    pub unsafe fn block(
        &mut self,
        im: &mut Image,
        r: Rect,
        text: &str,
        font: HFONT,
        color: [u8; 3],
    ) {
        let format = DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_EXPANDTABS;
        self.paint(im, r, text, font, color, format);
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            for object in [self.bitmap, self.font, self.small] {
                if !object.is_null() {
                    DeleteObject(object);
                }
            }
        }
    }
}

pub(super) fn fill(im: &mut Image, r: Rect, radius: f32, color: [u8; 3], alpha: f32) {
    im.panel(r[0], r[1], r[2], r[3], radius, color, alpha, false);
}
pub(super) fn glyph(im: &mut Image, f: &paint::Fonts, c: char, r: Rect, size: f32, color: [u8; 3]) {
    let (x, y) = (r[0] + r[2] / 2, r[1] + r[3] / 2);
    im.icon_glyph(f, c, x, y, size, color);
}

// An opaque rectangle, written straight in: the large backgrounds are most of
// the window.
fn solid(im: &mut Image, width: i32, r: Rect, c: [u8; 3]) {
    let [x, y, w, h] = r;
    let pixel = [c[2], c[1], c[0], 255];
    for j in y.max(0)..y + h {
        let start = (j * width + x.max(0)) as usize * 4;
        let end = (j * width + (x + w).min(width)) as usize * 4;
        let Some(row) = im.data.get_mut(start..end) else {
            break;
        };
        row.chunks_exact_mut(4)
            .for_each(|p| p.copy_from_slice(&pixel));
    }
}

// Lays one picture over another at a whole pixel, premultiplied.
pub(super) fn over(dst: &mut Image, dst_width: i32, src: &Image, width: i32, x: i32, y: i32) {
    if width <= 0 {
        return;
    }
    let row = width as usize * 4;
    for (j, line) in src.data.chunks_exact(row).enumerate() {
        let start = ((y + j as i32) * dst_width + x) as usize * 4;
        let Some(under) = dst.data.get_mut(start..start + row) else {
            break;
        };
        for (d, s) in under.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
            match s[3] {
                0 => {}
                255 => d.copy_from_slice(s),
                a => {
                    let remain = 255 - u16::from(a);
                    for k in 0..4 {
                        d[k] = (u16::from(s[k]) + (u16::from(d[k]) * remain + 127) / 255).min(255)
                            as u8;
                    }
                }
            }
        }
    }
}

// Draws a picture as large as fits in a square, keeping its shape.
fn fitted(im: &mut Image, picture: &(Image, i32, i32), r: Rect) {
    let (source, w, h) = picture;
    let scale = (r[2] as f32 / *w as f32)
        .min(r[3] as f32 / *h as f32)
        .min(1.);
    let (w, h) = (
        (*w as f32 * scale).round() as i32,
        (*h as f32 * scale).round() as i32,
    );
    im.blit(source, r[0] + (r[2] - w) / 2, r[1] + (r[3] - h) / 2, w, h);
}

// How full a drive is. Nearly full turns warm, as a warning.
fn bar(im: &mut Image, track: Rect, full: f32, accent: [u8; 3], ink: [u8; 3]) {
    let [x, y, w, h] = track;
    fill(im, track, h as f32 / 2., ink, 0.14);
    let used = ((w as f32 * full).round() as i32).max(h).min(w);
    let color = if full > 0.9 { [232, 104, 88] } else { accent };
    fill(im, [x, y, used, h], h as f32 / 2., color, 1.);
}

// The mark for a file's place in OneDrive or another cloud folder.
fn cloud_mark(entry: &Entry) -> Option<(char, [u8; 3], &'static str)> {
    if entry.online_only() {
        Some(('\u{e753}', CLOUD, "Online only"))
    } else if entry.kept_offline() {
        Some(('\u{e73e}', KEPT, "Always kept on this device"))
    } else {
        None
    }
}

const TEXT_KINDS: [&str; 22] = [
    "txt", "md", "log", "json", "toml", "yaml", "yml", "xml", "csv", "ini", "cfg", "rs", "py",
    "js", "ts", "html", "css", "lua", "luau", "c", "cpp", "ps1",
];

impl Files {
    // Where each sidebar place sits, and the headings between them.
    pub fn side_rects(&self) -> (Vec<Rect>, Vec<(Rect, &'static str)>) {
        let g = self.grid;
        let mut y = g.px(42.) - self.side_scroll;
        let mut section = "";
        let mut places = Vec::new();
        let mut headings = Vec::new();
        for place in &self.places {
            if place.section != section {
                section = place.section;
                y += g.px(4.);
                headings.push((
                    [g.px(22.), y, g.side() - g.px(36.), g.px(22.)],
                    place.section,
                ));
                y += g.px(23.);
            }
            places.push([g.px(14.), y, g.side() - g.px(24.), g.px(28.)]);
            y += g.px(29.);
        }
        (places, headings)
    }
    pub fn most_side_scroll(&self) -> i32 {
        let bottom = self.side_rects().0.last().map_or(0, |r| r[1] + r[3]);
        (bottom + self.side_scroll - (self.grid.h - self.grid.px(14.))).max(0)
    }

    pub unsafe fn draw(&mut self) -> Image {
        let pal = self.palette();
        let g = self.grid;
        let k = g.k;
        let accent = pal.accent;
        let glass = self.glass_wanted();
        let side = g.side();
        let mut im = Image::blank(g.w, g.h);
        // In glass mode the desktop shows through the sidebar only.
        if glass {
            // Nearly solid, so the sidebar keeps the bar's colour.
            fill(&mut im, [0, 0, side, g.h], 0., pal.field, 0.92);
        } else {
            solid(&mut im, g.w, [0, 0, side, g.h], pal.back);
        }
        solid(&mut im, g.w, [side, 0, g.w - side, g.h], pal.back);
        let panel = [g.px(8.), g.px(8.), side - g.px(12.), g.h - g.px(16.)];
        fill(&mut im, panel, 14. * k * g.round, pal.ink, 0.055);
        // The files sit on a card of their own, like the large card in Home.
        let top = g.px(82.);
        let files = [
            side + g.px(2.),
            top,
            g.w - side - g.px(10.),
            g.h - top - g.px(8.),
        ];
        fill(&mut im, files, 14. * k * g.round, pal.ink, 0.04);
        if !pal.light {
            im.lit_edge(panel, 14. * k * g.round);
            im.lit_edge(files, 14. * k * g.round);
        }
        self.draw_side(&mut im, accent);
        self.draw_tabs(&mut im, accent);
        self.draw_toolbar(&mut im);
        if g.view == ViewKind::Details {
            self.draw_header(&mut im);
        }
        self.draw_items(&mut im, accent);
        if let Some(pane) = g.pane() {
            self.draw_pane(&mut im, pane);
        }

        let scroll = self.tab().scroll;
        if let Some((_, thumb)) = g.scrollbar(scroll, self.flow.height) {
            let strong = if self.hover == Hit::Scroll || matches!(self.drag, Drag::Scroll(_)) {
                0.34
            } else {
                0.2
            };
            fill(&mut im, thumb, thumb[2] as f32 / 2., pal.ink, strong);
        }

        let status = [
            side + g.px(18.),
            g.h - g.px(33.),
            g.w - side - g.px(36.),
            g.px(24.),
        ];
        if g.status {
            if let Some(room) = self.tab().room {
                let drive = self
                    .location()
                    .path()
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|p| p.get(1..2) == Some(":"))
                    .map_or_else(String::new, |p| format!("{}   ", &p[..2]));
                let text = format!(
                    "{drive}{} free of {}",
                    model::size_text(room.free),
                    model::size_text(room.total)
                );
                self.writer
                    .line(&mut im, status, &text, self.writer.small, pal.muted, true);
            }
            let text = self.status();
            let color = if self.tab().message.is_some() {
                accent
            } else {
                pal.muted
            };
            self.writer
                .line(&mut im, status, &text, self.writer.small, color, false);
        } else if let Some(message) = self.tab().message.clone() {
            // A message still has to be seen.
            let wide = self.writer.width(&message, self.writer.small) + g.px(20.);
            let note = [side + g.px(10.), g.h - g.px(36.), wide, g.px(28.)];
            fill(&mut im, note, 8. * k * g.round, pal.field, 0.97);
            self.writer.line(
                &mut im,
                [note[0] + g.px(10.), note[1], wide, note[3]],
                &message,
                self.writer.small,
                pal.accent,
                false,
            );
        }

        // The box behind whatever is being typed.
        if let Some((editing, _)) = &self.editing
            && let Some(r) = self.edit_rect(editing)
        {
            let pad = g.px(2.);
            let around = [r[0] - pad, r[1] - pad, r[2] + 2 * pad, r[3] + 2 * pad];
            fill(&mut im, around, 6. * k * g.round, accent, 0.9);
            let inner = [around[0] + 1, around[1] + 1, around[2] - 2, around[3] - 2];
            fill(&mut im, inner, 5. * k * g.round, pal.field, 1.);
        }
        let corner = self.corner();
        if corner > 0 {
            if !pal.light {
                im.lit_edge([0, 0, g.w, g.h], corner as f32);
            }
            im.round_corners(corner);
        }
        im
    }

    unsafe fn draw_side(&mut self, im: &mut Image, accent: [u8; 3]) {
        let pal = self.palette();
        let g = self.grid;
        let k = g.k;
        let (top, bottom) = (g.px(40.), g.h - g.px(12.));
        let (rects, headings) = self.side_rects();
        for (r, label) in headings {
            if r[1] >= top && r[1] + r[3] <= bottom {
                self.writer
                    .line(im, r, label, self.writer.small, pal.muted, false);
            }
        }
        for (i, r) in rects.into_iter().enumerate() {
            if r[1] < top || r[1] + r[3] > bottom {
                continue;
            }
            let here = self.places[i].to == *self.location();
            if self.drop == Some(Hit::Place(i)) {
                fill(im, r, 8. * k * g.round, accent, 0.45);
            } else if here {
                fill(im, r, 8. * k * g.round, accent, 0.24);
            } else if self.hover == Hit::Place(i) {
                fill(im, r, 8. * k * g.round, pal.ink, 0.07);
            }
            let icon = [r[0], r[1], g.px(32.), r[3]];
            let color = if here { accent } else { pal.text };
            glyph(im, &self.fonts, self.places[i].glyph, icon, 15. * k, color);
            let drive = self.places[i]
                .to
                .path()
                .and_then(|root| self.fixed.get(root).copied());
            let mut text = [r[0] + g.px(34.), r[1], r[2] - g.px(38.), r[3]];
            // Built-in drives show how full they are under the name.
            if let Some(full) = drive
                .filter(|_| self.look.drive_bars)
                .and_then(|d| model::used(d.free, d.total))
            {
                text[1] -= g.px(3.);
                let y = r[1] + r[3] - g.px(5.);
                bar(
                    im,
                    [text[0], y, text[2] - g.px(4.), g.px(3.)],
                    full,
                    accent,
                    pal.ink,
                );
            }
            let label = &self.places[i].label;
            self.writer
                .line(im, text, label, self.writer.font, pal.text, false);
        }
    }

    unsafe fn draw_tabs(&mut self, im: &mut Image, accent: [u8; 3]) {
        let pal = self.palette();
        let g = self.grid;
        let k = g.k;
        let zoomed = !self.hwnd.is_null() && IsZoomed(self.hwnd) != 0;
        let restore = if zoomed { '\u{e923}' } else { '\u{e922}' };
        for (i, symbol) in ['\u{e921}', restore, '\u{e8bb}'].into_iter().enumerate() {
            let r = g.button_at(i);
            if self.hover == Hit::Button(i) {
                fill(im, r, 8. * k * g.round, pal.ink, 0.1);
            }
            glyph(im, &self.fonts, symbol, r, 10. * k, pal.text);
        }
        let count = self.tabs.len();
        for i in 0..count {
            let r = g.tab_rect(i, count);
            let active = i == self.current;
            let pointed = matches!(self.hover, Hit::Tab(n) | Hit::TabClose(n) if n == i);
            if self.drop == Some(Hit::Tab(i)) {
                fill(im, r, 9. * k * g.round, accent, 0.45);
            } else if active {
                fill(im, r, 9. * k * g.round, pal.ink, 0.11);
            } else if pointed {
                fill(im, r, 9. * k * g.round, pal.ink, 0.06);
            }
            let title = self.tabs[i].location.title();
            let text = [r[0] + g.px(11.), r[1], r[2] - g.px(36.), r[3]];
            let color = if active { pal.text } else { pal.muted };
            self.writer
                .line(im, text, &title, self.writer.font, color, false);
            if (active || pointed) && r[2] > g.px(60.) {
                let close = g.tab_close(r);
                if self.hover == Hit::TabClose(i) {
                    fill(im, close, 6. * k * g.round, pal.ink, 0.14);
                }
                glyph(im, &self.fonts, '\u{e8bb}', close, 8. * k, pal.muted);
            }
        }
        let plus = g.new_tab(count);
        if self.hover == Hit::NewTab {
            fill(im, plus, 8. * k * g.round, pal.ink, 0.09);
        }
        glyph(im, &self.fonts, '\u{e710}', plus, 11. * k, pal.muted);
    }

    unsafe fn draw_toolbar(&mut self, im: &mut Image) {
        let pal = self.palette();
        let g = self.grid;
        let k = g.k;
        let (back, forward) = self.tab().history.can();
        let pair = [
            g.back()[0],
            g.back()[1],
            g.forward()[0] + g.forward()[2] - g.back()[0],
            g.back()[3],
        ];
        fill(im, pair, 10. * k * g.round, pal.ink, 0.06);
        for r in [g.up(), g.more(), g.gear(), g.address(), g.search()] {
            fill(im, r, 10. * k * g.round, pal.ink, 0.06);
        }
        let parent = self.location().parent().is_some();
        for (hit, r, c, enabled) in [
            (Hit::Back, g.back(), '\u{e72b}', back),
            (Hit::Forward, g.forward(), '\u{e72a}', forward),
            (Hit::Up, g.up(), '\u{e74a}', parent),
            (Hit::More, g.more(), '\u{e712}', true),
            (Hit::Gear, g.gear(), '\u{e713}', true),
        ] {
            if enabled && self.hover == hit {
                fill(im, r, 10. * k * g.round, pal.ink, 0.09);
            }
            let color = if enabled { pal.text } else { pal.off };
            glyph(im, &self.fonts, c, r, 14. * k, color);
        }

        self.draw_path(im);

        let s = g.search();
        let lens = [s[0] + g.px(2.), s[1], g.px(28.), s[3]];
        glyph(im, &self.fonts, '\u{e721}', lens, 13. * k, pal.muted);
        if !matches!(self.editing, Some((Editing::Search, _))) {
            let text = [s[0] + g.px(32.), s[1], s[2] - g.px(40.), s[3]];
            let filter = &self.tab().filter;
            let (label, color) = if filter.is_empty() {
                ("Search".to_string(), pal.muted)
            } else {
                (filter.clone(), pal.text)
            };
            self.writer
                .line(im, text, &label, self.writer.font, color, false);
        }
    }

    unsafe fn draw_header(&mut self, im: &mut Image) {
        let pal = self.palette();
        let g = self.grid;
        let header = g.header();
        let location = self.location().clone();
        let computer = location == Location::Computer;
        for (column, x, w) in g.columns() {
            let label = match column {
                Column::Name => "Name",
                Column::Modified if computer => "Used",
                Column::Modified if location == Location::RecycleBin => "Date deleted",
                Column::Modified => "Date modified",
                Column::Kind if computer => "Free space",
                Column::Kind => match location {
                    Location::RecycleBin => "Deleted from",
                    Location::Search { .. } => "Found in",
                    Location::Recent => "In",
                    _ => "Type",
                },
                Column::Size => "Size",
            };
            let right = column == Column::Size;
            let text = [x + g.px(8.), header[1], w - g.px(16.), header[3]];
            let sorted = !computer && location != Location::Recent && column == self.sort;
            let color = if sorted { pal.text } else { pal.muted };
            self.writer
                .line(im, text, label, self.writer.small, color, right);
            if column != Column::Name {
                let mark = [x, header[1] + g.px(7.), 1, header[3] - g.px(14.)];
                let strong = if self.hover == Hit::Divider(width_of(column)) {
                    0.4
                } else {
                    0.09
                };
                fill(im, mark, 0., pal.ink, strong);
            }
            if sorted {
                let wide = self.writer.width(label, self.writer.small);
                let at = if right {
                    text[0] + text[2] - wide - g.px(16.)
                } else {
                    text[0] + wide + g.px(4.)
                };
                let arrow = if self.descending {
                    '\u{e70d}'
                } else {
                    '\u{e70e}'
                };
                let r = [at, header[1], g.px(12.), header[3]];
                glyph(im, &self.fonts, arrow, r, 8. * g.k, pal.muted);
            }
        }
        let rule = [header[0] + g.px(8.), g.px(114.), header[2] - g.px(16.), 1];
        fill(im, rule, 0., pal.ink, 0.09);
    }

    // The path as steps you can click, dropping the oldest when space runs out.
    unsafe fn draw_path(&mut self, im: &mut Image) {
        let pal = self.palette();
        let g = self.grid;
        let a = g.address();
        self.crumbs.clear();
        if matches!(self.editing, Some((Editing::Address, _))) {
            return;
        }
        let steps = self.location().crumbs();
        let arrow = g.px(18.);
        let widths: Vec<i32> = steps
            .iter()
            .map(|(label, _)| self.writer.width(label, self.writer.font) + g.px(14.))
            .collect();
        let room = a[2] - g.px(12.);
        let mut first = steps.len() - 1;
        let mut used = widths[first];
        while first > 0 && used + widths[first - 1] + arrow <= room - arrow {
            first -= 1;
            used += widths[first] + arrow;
        }
        let mut x = a[0] + g.px(6.);
        if first > 0 {
            glyph(
                im,
                &self.fonts,
                '\u{e712}',
                [x, a[1], arrow, a[3]],
                10. * g.k,
                pal.muted,
            );
            x += arrow;
        }
        for i in first..steps.len() {
            let w = widths[i].min(a[0] + a[2] - g.px(6.) - x);
            let r = [x, a[1] + g.px(3.), w, a[3] - g.px(6.)];
            if self.drop == Some(Hit::Crumb(self.crumbs.len()))
                || self.hover == Hit::Crumb(self.crumbs.len())
            {
                fill(im, r, 7. * g.k * g.round, pal.ink, 0.09);
            }
            let text = [x + g.px(7.), r[1], w - g.px(12.), r[3]];
            let color = if i + 1 == steps.len() {
                pal.text
            } else {
                pal.muted
            };
            self.writer
                .line(im, text, &steps[i].0, self.writer.font, color, false);
            self.crumbs.push((r, steps[i].1.clone()));
            x += w;
            if i + 1 < steps.len() {
                let at = [x, a[1], arrow, a[3]];
                glyph(im, &self.fonts, '\u{e76c}', at, 8. * g.k, pal.muted);
                x += arrow;
            }
        }
    }

    // The list is painted on its own, so scrolled items are cut off cleanly.
    unsafe fn draw_items(&mut self, im: &mut Image, accent: [u8; 3]) {
        let pal = self.palette();
        let g = self.grid;
        let list = g.list();
        if list[2] <= 0 || list[3] <= 0 {
            return;
        }
        let tab = self.tab();
        let empty = if let Some(error) = &tab.error {
            Some(error.clone())
        } else if tab.view.is_empty() {
            Some(if tab.loading {
                "Loading…".into()
            } else if !tab.filter.is_empty() {
                "Nothing here matches. Press Enter in the search box to look in folders.".into()
            } else {
                match tab.location {
                    Location::Search { .. } => "Nothing found.".into(),
                    Location::RecycleBin => "The Recycle Bin is empty.".into(),
                    Location::Recent => "Folders you visit will show up here.".into(),
                    Location::Network => "No computers found on the network.".into(),
                    Location::Server(_) => "No shared folders.".into(),
                    _ => "This folder is empty.".into(),
                }
            })
        } else {
            None
        };
        if let Some(note) = empty {
            let at = [
                list[0] + g.px(12.),
                list[1] + g.px(36.),
                list[2] - g.px(24.),
                g.px(24.),
            ];
            self.writer
                .centred(im, at, &note, self.writer.font, pal.muted);
        }

        let mut layer = Image::blank(list[2], list[3]);
        let origin = g.origin();
        let scroll = self.tab().scroll;
        let (x0, y0) = (origin.0 - list[0], origin.1 - list[1] - scroll);
        let shown = |y: i32, h: i32| y0 + y + h > 0 && y0 + y < list[3];
        for (r, label) in &self.flow.headers {
            if !shown(r[1], r[3]) {
                continue;
            }
            let text = [
                x0 + r[0] + g.px(10.),
                y0 + r[1] + g.px(4.),
                r[2],
                r[3] - g.px(6.),
            ];
            self.writer
                .line(&mut layer, text, label, self.writer.small, pal.text, false);
            let wide = self.writer.width(label, self.writer.small);
            let rule = [
                text[0] + wide + g.px(10.),
                text[1] + text[3] / 2,
                (r[2] - wide - g.px(30.)).max(0),
                1,
            ];
            fill(&mut layer, rule, 0., pal.ink, 0.09);
        }
        let visible: Vec<(usize, Rect)> = self
            .flow
            .items
            .iter()
            .enumerate()
            .filter(|(_, r)| shown(r[1], r[3]))
            .map(|(at, r)| (at, [x0 + r[0], y0 + r[1], r[2], r[3]]))
            .collect();
        for (at, r) in visible {
            if g.view == ViewKind::Details {
                self.draw_row(&mut layer, accent, at, r);
            } else {
                self.draw_tile(&mut layer, accent, at, r);
            }
        }
        if let Drag::Box { from, to, .. } = &self.drag {
            let [x, y, w, h] = between(*from, *to);
            let area = [x0 + x, y0 + y, w, h];
            fill(&mut layer, area, 3. * g.k * g.round, accent, 0.16);
            for edge in [
                [area[0], area[1], w, 1],
                [area[0], area[1] + h - 1, w, 1],
                [area[0], area[1], 1, h],
                [area[0] + w - 1, area[1], 1, h],
            ] {
                fill(&mut layer, edge, 0., accent, 0.8);
            }
        }
        over(im, g.w, &layer, list[2], list[0], list[1]);
    }

    fn marked(&mut self, im: &mut Image, accent: [u8; 3], at: usize, mark: Rect, selected: bool) {
        let pal = self.palette();
        let g = self.grid;
        let target = matches!(self.drop, Some(Hit::Row(n) | Hit::Space(n)) if n == at)
            && self.entry(at).is_some_and(|e| e.dir);
        if target {
            fill(im, mark, 8. * g.k * g.round, accent, 0.5);
        } else if selected {
            fill(im, mark, 8. * g.k * g.round, accent, 0.3);
        } else if matches!(self.hover, Hit::Row(n) | Hit::Space(n) if n == at) {
            fill(im, mark, 8. * g.k * g.round, pal.ink, 0.06);
        }
        if self.tab().focus == Some(at) && !selected {
            fill(
                im,
                [mark[0], mark[1], g.px(3.), mark[3]],
                1.5 * g.k * g.round,
                accent,
                0.9,
            );
        }
    }

    unsafe fn draw_row(&mut self, im: &mut Image, accent: [u8; 3], at: usize, row: Rect) {
        let pal = self.palette();
        let g = self.grid;
        let index = self.tab().view[at];
        let selected = self.tab().entries[index].selected;
        let mark = [row[0], row[1] + 1, row[2], row[3] - 2];
        self.marked(im, accent, at, mark, selected);
        let side = g.px(18.);
        let (icon, kind) = self.looks(index);
        if let Some(icon) = icon {
            let place = [row[0] + g.px(9.), row[1] + (row[3] - side) / 2];
            im.blit(&icon, place[0], place[1], side, side);
        }
        let entry = self.tabs[self.current].entries[index].clone();
        let location = self.location().clone();
        let full = entry.free.and_then(|free| model::used(free, entry.size));
        let faded = self.cut.contains(&entry.path) || entry.hidden;
        let name = if faded { pal.muted } else { pal.text };
        let columns = g.columns();
        // Columns are given in window terms; the layer starts at the list.
        let shift = row[0] - columns[0].1;
        for &(column, x, w) in &columns {
            let x = x + shift;
            if column == Column::Modified
                && let Some(full) = full
            {
                let y = row[1] + row[3] / 2 - g.px(3.);
                bar(
                    im,
                    [x + g.px(8.), y, w - g.px(62.), g.px(6.)],
                    full,
                    accent,
                    pal.ink,
                );
                let r = [x + w - g.px(48.), row[1], g.px(44.), row[3]];
                let percent = format!("{:.0}%", full * 100.);
                self.writer
                    .line(im, r, &percent, self.writer.font, pal.muted, true);
                continue;
            }
            let (text, color, inset) = match column {
                Column::Name => (self.shown_name(&entry), name, 34.),
                Column::Modified => (when(entry.modified), pal.muted, 8.),
                Column::Kind => (
                    match (&entry.note, &location) {
                        (Some(note), _) => note.clone(),
                        _ => kind.clone(),
                    },
                    pal.muted,
                    8.,
                ),
                Column::Size => (
                    if entry.dir && entry.size == 0 {
                        String::new()
                    } else {
                        model::size_text(entry.size)
                    },
                    pal.muted,
                    8.,
                ),
            };
            // The name being typed replaces the drawn one.
            if column == Column::Name
                && matches!(&self.editing, Some((Editing::Rename(p), _)) if *p == entry.path)
            {
                continue;
            }
            let mut r = [x + g.px(inset), row[1], w - g.px(inset + 8.), row[3]];
            if column == Column::Name
                && let Some((symbol, color, _)) = cloud_mark(&entry)
            {
                r[2] -= g.px(20.);
                let at = [x + w - g.px(24.), row[1], g.px(18.), row[3]];
                let color = if pal.light {
                    color.map(|v| (u32::from(v) * 7 / 10) as u8)
                } else {
                    color
                };
                glyph(im, &self.fonts, symbol, at, 11. * g.k, color);
            }
            let right = column == Column::Size;
            self.writer
                .line(im, r, &text, self.writer.font, color, right);
        }
    }

    unsafe fn draw_tile(&mut self, im: &mut Image, accent: [u8; 3], at: usize, cell: Rect) {
        let pal = self.palette();
        let g = self.grid;
        let index = self.tab().view[at];
        let entry = self.tabs[self.current].entries[index].clone();
        let inset = g.px(4.);
        let mark = [
            cell[0] + inset,
            cell[1] + inset / 2,
            cell[2] - 2 * inset,
            cell[3] - inset,
        ];
        self.marked(im, accent, at, mark, entry.selected);
        let size = g.px(if g.view == ViewKind::Large { 104. } else { 52. });
        let square = [
            cell[0] + (cell[2] - size) / 2,
            cell[1] + g.px(9.),
            size,
            size,
        ];
        // Network places would each have to be asked for over the network.
        let remote = matches!(self.location(), Location::Network | Location::Server(_));
        let picture = (!remote)
            .then(|| self.picture(&entry.path, size, entry.online_only(), entry.modified))
            .flatten();
        match picture {
            Some(picture) => fitted(im, &picture, square),
            None => {
                if let (Some(icon), _) = self.looks(index) {
                    let small = size.min(g.px(48.));
                    im.blit(
                        &icon,
                        square[0] + (size - small) / 2,
                        square[1] + (size - small) / 2,
                        small,
                        small,
                    );
                }
            }
        }
        if let Some((symbol, color, _)) = cloud_mark(&entry) {
            let at = [
                mark[0] + mark[2] - g.px(22.),
                mark[1] + g.px(3.),
                g.px(18.),
                g.px(18.),
            ];
            let color = if pal.light {
                color.map(|v| (u32::from(v) * 7 / 10) as u8)
            } else {
                color
            };
            glyph(im, &self.fonts, symbol, at, 11. * g.k, color);
        }
        let mut label_y = cell[1] + cell[3] - g.px(40.);
        if let Some(full) = entry.free.and_then(|free| model::used(free, entry.size)) {
            let track = [
                mark[0] + g.px(10.),
                label_y + g.px(24.),
                mark[2] - g.px(20.),
                g.px(4.),
            ];
            bar(im, track, full, accent, pal.ink);
        } else {
            label_y += g.px(4.);
        }
        if matches!(&self.editing, Some((Editing::Rename(p), _)) if *p == entry.path) {
            return;
        }
        let text = [mark[0] + g.px(4.), label_y, mark[2] - g.px(8.), g.px(20.)];
        let color = if self.cut.contains(&entry.path) || entry.hidden {
            pal.muted
        } else {
            pal.text
        };
        // Centred when it fits; otherwise cut off at the end.
        let label = self.shown_name(&entry);
        if self.writer.width(&label, self.writer.font) < text[2] {
            self.writer
                .centred(im, text, &label, self.writer.font, color);
        } else {
            self.writer
                .line(im, text, &label, self.writer.font, color, false);
        }
    }

    unsafe fn draw_pane(&mut self, im: &mut Image, pane: Rect) {
        let pal = self.palette();
        let g = self.grid;
        let [x, y, w, h] = pane;
        fill(im, [x, y, 1, h], 0., pal.ink, 0.09);
        let tab = self.tab();
        let chosen: Vec<usize> = tab
            .view
            .iter()
            .copied()
            .filter(|&i| tab.entries[i].selected)
            .collect();
        let inner = [x + g.px(16.), y + g.px(8.), w - g.px(32.), h - g.px(16.)];
        let [index] = chosen[..] else {
            let text = if chosen.is_empty() {
                "Choose something to preview it.".to_string()
            } else {
                format!("{} items selected", chosen.len())
            };
            let r = [inner[0], inner[1] + g.px(60.), inner[2], g.px(24.)];
            self.writer
                .centred(im, r, &text, self.writer.font, pal.muted);
            return;
        };
        let entry = self.tabs[self.current].entries[index].clone();
        let size = inner[2]
            .min(g.px(224.))
            .min((h - g.px(150.)).max(g.px(64.)));
        let square = [inner[0] + (inner[2] - size) / 2, inner[1], size, size];
        let extension = entry.extension();
        let textual =
            !entry.dir && !entry.online_only() && TEXT_KINDS.contains(&extension.as_str());
        let mut text = None;
        if textual {
            let known = self.texts.get(&entry.path);
            let fresh = known.is_some_and(|k| k.0 == entry.modified);
            text = known.and_then(|k| k.1.clone());
            if !fresh {
                if self.texts.len() > 40 {
                    self.texts.clear();
                }
                self.texts
                    .insert(entry.path.clone(), (entry.modified, text.clone()));
                let _ = self
                    .previewer
                    .0
                    .send(shell::Wanted::Text(entry.path.clone()));
            }
            text = text.filter(|t| !t.is_empty());
        }
        if let Some(text) = text {
            fill(im, square, 10. * g.k * g.round, pal.ink, 0.05);
            let r = [
                square[0] + g.px(10.),
                square[1] + g.px(8.),
                square[2] - g.px(20.),
                square[3] - g.px(16.),
            ];
            let head: String = text.lines().take(60).collect::<Vec<_>>().join("\n");
            self.writer
                .block(im, r, &head, self.writer.small, pal.muted);
        } else {
            match self.picture(&entry.path, g.px(256.), entry.online_only(), entry.modified) {
                Some(picture) => fitted(im, &picture, square),
                None => {
                    if let (Some(icon), _) = self.looks(index) {
                        let small = g.px(64.);
                        im.blit(
                            &icon,
                            square[0] + (size - small) / 2,
                            square[1] + (size - small) / 2,
                            small,
                            small,
                        );
                    }
                }
            }
        }
        let kind = self.looks(index).1;
        let mut line = square[1] + size + g.px(14.);
        let r = [inner[0], line, inner[2], g.px(22.)];
        let label = self.shown_name(&entry);
        self.writer
            .line(im, r, &label, self.writer.font, pal.text, false);
        line += g.px(26.);
        let mut facts = vec![kind];
        if !entry.dir || entry.size > 0 {
            facts.push(model::size_text(entry.size));
        }
        if entry.modified > 0 {
            facts.push(when(entry.modified));
        }
        if let Some((_, _, status)) = cloud_mark(&entry) {
            facts.push(status.into());
        } else if std::env::var_os("OneDrive").is_some_and(|root| entry.path.starts_with(root)) {
            facts.push("In OneDrive, on this device".into());
        }
        for fact in facts {
            if line + g.px(20.) > y + h {
                break;
            }
            let r = [inner[0], line, inner[2], g.px(20.)];
            self.writer
                .line(im, r, &fact, self.writer.small, pal.muted, false);
            line += g.px(21.);
        }
    }
}
