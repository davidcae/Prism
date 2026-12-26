// A scrolling list in the style of Prism's menus, used for notifications and the
// clipboard.
use super::menu::fit;
use super::popup::{self, View};
use super::*;
// Sizes before display scaling.
const WIDTH: f32 = 340.;
const PAD: f32 = 8.;
const TITLE: f32 = 34.;
const ROW: f32 = 64.;
const FOOT: f32 = 32.;
const SHOWN: usize = 6;

pub struct Row {
    // Which app, or what kind of thing.
    pub head: String,
    pub lines: Vec<String>,
    pub picture: Option<Image>,
}

pub struct Content {
    pub title: &'static str,
    pub empty: &'static str,
    pub footer: &'static str,
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Pick(usize),
    Drop(usize),
    Clear,
    Footer,
    // Asked while the panel waits: is there anything new to show?
    Tick,
}

fn visible(rows: usize) -> usize {
    rows.clamp(1, SHOWN)
}

fn size(rows: usize, k: f32) -> (i32, i32) {
    let px = |n: f32| (n * k).round() as i32;
    (
        px(WIDTH),
        2 * px(PAD) + px(TITLE) + px(ROW) * visible(rows) as i32 + px(FOOT),
    )
}

// What is under a point, with the list scrolled down by `first` rows.
fn act(rows: usize, first: usize, x: i32, y: i32, k: f32) -> Option<Act> {
    let px = |n: f32| (n * k).round() as i32;
    let (w, h) = size(rows, k);
    if x < px(PAD) || x >= w - px(PAD) || y < px(PAD) || y >= h - px(PAD) {
        return None;
    }
    let top = px(PAD) + px(TITLE);
    if y < top {
        return (rows > 0 && x >= w - px(96.)).then_some(Act::Clear);
    }
    if y >= h - px(PAD) - px(FOOT) {
        return Some(Act::Footer);
    }
    let at = first + ((y - top) / px(ROW)) as usize;
    let within = (y - top) % px(ROW);
    (at < rows).then(|| {
        if x >= w - px(40.) && within < px(28.) {
            Act::Drop(at)
        } else {
            Act::Pick(at)
        }
    })
}

fn draw(c: &Content, first: usize, hover: Option<Act>, s: &Settings, f: &Fonts, k: f32) -> Image {
    let px = |n: f32| (n * k).round() as i32;
    let (w, h) = size(c.rows.len(), k);
    let glass = s.glass_enabled();
    let white = [255; 3];
    let muted = [160, 163, 176];
    let mut im = Image::blank(w, h);
    let alpha = if glass { 0.9 } else { 1. };
    im.panel(0, 0, w, h, 18. * k, [22, 23, 28], alpha, glass);
    // Text from the left edge; `ink` itself centres.
    let text = |im: &mut Image, t: &str, x: i32, y: i32, size: f32, colour, room: i32| {
        let font = &f.0;
        let shown = fit(font, size * k, t, room as f32);
        let face = font.as_scaled(size * k);
        let wide: f32 = shown
            .chars()
            .map(|c| face.h_advance(face.glyph_id(c)))
            .sum();
        let centre = x + (wide / 2.).round() as i32;
        im.ink(font, &shown, centre, y, size * k, 1., colour);
    };
    let title_at = px(PAD) + px(TITLE) / 2;
    text(&mut im, c.title, px(20.), title_at, 18., white, px(200.));
    if !c.rows.is_empty() {
        let colour = if hover == Some(Act::Clear) {
            white
        } else {
            muted
        };
        text(
            &mut im,
            "Clear all",
            w - px(82.),
            title_at,
            14.,
            colour,
            px(70.),
        );
    }
    let top = px(PAD) + px(TITLE);
    if c.rows.is_empty() {
        im.ink(&f.0, c.empty, w / 2, top + px(ROW) / 2, 15. * k, 1., muted);
    }
    for (n, row) in c.rows.iter().enumerate().skip(first).take(SHOWN) {
        let y = top + px(ROW) * (n - first) as i32;
        let (x, rw, rh) = (px(PAD), w - 2 * px(PAD), px(ROW) - px(4.));
        let lit = matches!(hover, Some(Act::Pick(i) | Act::Drop(i)) if i == n);
        im.panel(x, y, rw, rh, 11. * k, white, 0.05, false);
        if lit {
            im.panel(x, y, rw, rh, 11. * k, s.style.accent, 0.25, false);
        }
        let mut left = px(20.);
        if let Some(picture) = &row.picture {
            let side = px(44.);
            let pw = (picture.w * side / picture.h.max(1)).clamp(1, px(80.));
            let ph = picture.h * pw / picture.w.max(1);
            im.blit(picture, left, y + (rh - ph) / 2, pw, ph);
            left += pw + px(10.);
        }
        let room = w - left - px(36.);
        text(&mut im, &row.head, left, y + px(12.), 13., muted, room);
        for (i, line) in row.lines.iter().take(2).enumerate() {
            let ly = y + px(29.) + px(18.) * i as i32;
            text(&mut im, line, left, ly, 15., white, room);
        }
        if lit {
            let colour = if hover == Some(Act::Drop(n)) {
                white
            } else {
                muted
            };
            im.ink(
                &f.1,
                "\u{e8bb}",
                w - px(24.),
                y + px(14.),
                9. * k,
                1.,
                colour,
            );
        }
    }
    let y = h - px(PAD) - px(FOOT) / 2;
    let colour = if hover == Some(Act::Footer) {
        white
    } else {
        muted
    };
    im.ink(&f.0, c.footer, w / 2, y, 14. * k, 1., colour);
    im
}

struct List<A: FnMut(Act) -> Option<Content>> {
    content: Content,
    first: usize,
    hover: Option<Act>,
    // Where the pointer last was, and the scale it was measured at.
    pointer: (i32, i32, f32),
    // Carries out what was chosen; None closes the panel.
    answer: A,
    chosen: Option<Act>,
}

impl<A: FnMut(Act) -> Option<Content>> List<A> {
    fn under(&self, (x, y, k): (i32, i32, f32)) -> Option<Act> {
        act(self.content.rows.len(), self.first, x, y, k)
    }

    fn replace(&mut self, content: Content) {
        self.first = self.first.min(content.rows.len().saturating_sub(SHOWN));
        self.content = content;
        self.hover = None;
    }

    fn choose(&mut self, chosen: Act) -> bool {
        match (self.answer)(chosen) {
            Some(content) => {
                self.replace(content);
                true
            }
            None => {
                self.chosen = Some(chosen);
                false
            }
        }
    }

    fn select(&mut self, row: usize) {
        if row < self.first {
            self.first = row;
        } else if row >= self.first + SHOWN {
            self.first = row + 1 - SHOWN;
        }
        self.hover = Some(Act::Pick(row));
    }
}

impl<A: FnMut(Act) -> Option<Content>> View for List<A> {
    fn title(&self) -> &'static str {
        self.content.title
    }

    fn size(&self, k: f32) -> (i32, i32) {
        size(self.content.rows.len(), k)
    }

    fn draw(&self, s: &Settings, f: &Fonts, k: f32) -> Image {
        draw(&self.content, self.first, self.hover, s, f, k)
    }

    fn point(&mut self, x: i32, y: i32, k: f32) -> bool {
        self.pointer = (x, y, k);
        let under = self.under(self.pointer);
        let changed = under != self.hover;
        self.hover = under;
        changed
    }

    fn click(&mut self, x: i32, y: i32, k: f32) -> bool {
        match self.under((x, y, k)) {
            Some(chosen) => self.choose(chosen),
            None => true,
        }
    }

    fn key(&mut self, key: u16) -> bool {
        let rows = self.content.rows.len();
        let row = match self.hover {
            Some(Act::Pick(i) | Act::Drop(i)) => Some(i),
            _ => None,
        };
        match key {
            VK_DOWN if rows > 0 => self.select(row.map_or(0, |i| (i + 1).min(rows - 1))),
            VK_UP if rows > 0 => self.select(row.map_or(0, |i| i.saturating_sub(1))),
            VK_RETURN => return row.is_none_or(|i| self.choose(Act::Pick(i))),
            VK_DELETE => return row.is_none_or(|i| self.choose(Act::Drop(i))),
            _ => {}
        }
        true
    }

    fn wheel(&mut self, up: bool) {
        let most = self.content.rows.len().saturating_sub(SHOWN);
        self.first = if up {
            self.first.saturating_sub(1)
        } else {
            (self.first + 1).min(most)
        };
        self.hover = self.under(self.pointer);
    }

    fn tick(&mut self) -> bool {
        let new = (self.answer)(Act::Tick);
        let changed = new.is_some();
        if let Some(content) = new {
            self.replace(content);
        }
        changed
    }
}

// Shows the list until it is dismissed, and returns what closed it, if a choice
// did.
pub unsafe fn track(
    owner: HWND,
    at: POINT,
    s: &Settings,
    f: &Fonts,
    content: Content,
    answer: impl FnMut(Act) -> Option<Content>,
) -> Option<Act> {
    let mut list = List {
        content,
        first: 0,
        hover: None,
        pointer: (-1, -1, 1.),
        answer,
        chosen: None,
    };
    popup::run(owner, at, s, f, &mut list);
    list.chosen
}

// Offscreen check with made-up rows.
pub fn preview(s: &Settings, f: &Fonts, path: &str) {
    let row = |head: &str, a: &str, b: &str| Row {
        head: head.into(),
        lines: vec![a.into(), b.into()],
        picture: None,
    };
    let content = Content {
        title: "Notifications",
        empty: "Nothing new",
        footer: "Open Windows notification centre",
        rows: vec![
            row(
                "Sample chat  ·  2 min",
                "A friend",
                "Are you free on Saturday? This line is long enough to be cut short at the edge.",
            ),
            row(
                "Sample mail  ·  1 h",
                "Weekly summary",
                "Three things happened",
            ),
            row("Sample app  ·  yesterday", "Update ready", ""),
        ],
    };
    draw(&content, 0, Some(Act::Pick(1)), s, f, 1.).save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_their_crosses_and_the_edges_are_told_apart() {
        let k = 1.;
        let top = 8 + 34;
        assert_eq!(act(3, 0, 100, top + 5, k), Some(Act::Pick(0)));
        assert_eq!(act(3, 0, 320, top + 5, k), Some(Act::Drop(0)));
        assert_eq!(act(3, 0, 320, top + 40, k), Some(Act::Pick(0)));
        assert_eq!(act(9, 2, 100, top + 64 + 5, k), Some(Act::Pick(3)));
        assert_eq!(act(3, 0, 300, 20, k), Some(Act::Clear));
        assert_eq!(act(0, 0, 300, 20, k), None);
        let h = size(3, k).1;
        assert_eq!(act(3, 0, 100, h - 20, k), Some(Act::Footer));
        assert_eq!(act(3, 0, 2, 100, k), None);
    }
}
