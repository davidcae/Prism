// The Files page of Prism Settings: the one place Files is changed. The controls
// themselves come from Files, so the window and this page cannot disagree.
use super::*;
use crate::files::{
    self,
    custom::{self, Kind, SECTIONS, Set},
    store::{self, Saved},
};

// The area the controls of a section are laid out in.
const LEFT: i32 = 236;
const TOP: i32 = 100;
const WIDTH: i32 = 448;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hit {
    Tab(usize),
    Set(Set),
}

fn tab_rect(i: usize) -> [i32; 4] {
    [230 + 154 * i as i32, 62, 150, 28]
}

// Everything that can be clicked, where it is on the page.
fn targets(saved: &Saved, tab: usize) -> Vec<([i32; 4], Hit)> {
    let tabs = (0..SECTIONS.len()).map(|i| (tab_rect(i), Hit::Tab(i)));
    let controls = custom::controls(tab, &saved.look, saved.preview, saved.hidden, WIDTH)
        .into_iter()
        .filter_map(|c| {
            let r = [c.r[0] + LEFT, c.r[1] + TOP, c.r[2], c.r[3]];
            Some((r, Hit::Set(c.set?)))
        });
    tabs.chain(controls).collect()
}

fn find(saved: &Saved, tab: usize, x: i32, y: i32) -> Option<([i32; 4], Hit)> {
    targets(saved, tab)
        .into_iter()
        .find(|(r, _)| (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y))
}

pub(super) fn hit(saved: &Saved, tab: usize, x: i32, y: i32) -> Option<Hit> {
    find(saved, tab, x, y).map(|t| t.1)
}

// What lights up under the pointer.
pub(super) fn bounds(saved: &Saved, tab: usize, x: i32, y: i32) -> Option<[i32; 4]> {
    find(saved, tab, x, y).map(|t| t.0)
}

pub(super) fn draw(img: &mut Image, s: &Settings, f: &Fonts, k: f32, saved: &Saved, tab: usize) {
    let px = |n: i32| (n as f32 * k).round() as i32;
    let white = [255; 3];
    let muted = [202, 205, 215];
    // Lightened, so a dark accent still marks what is chosen.
    let chosen = crate::paint::readable(s.style.accent);
    let fill = |im: &mut Image, r: [i32; 4], radius: i32, c, alpha| {
        im.panel(
            px(r[0]),
            px(r[1]),
            px(r[2]),
            px(r[3]),
            radius as f32 * k,
            c,
            alpha,
            false,
        )
    };
    let text = |im: &mut Image, t: &str, x: i32, y: i32, size: f32, c, centre: bool| {
        let font = f.0.as_scaled(size * k);
        let width: f32 = t.chars().map(|c| font.h_advance(font.glyph_id(c))).sum();
        let shift = if centre {
            0
        } else {
            (width / 2.).round() as i32
        };
        im.ink(&f.0, t, px(x) + shift, px(y), size * k, 1., c)
    };

    for (i, name) in SECTIONS.iter().enumerate() {
        let r = tab_rect(i);
        let (colour, strength) = if i == tab {
            (chosen, 0.55)
        } else {
            (white, 0.07)
        };
        fill(img, r, 14, colour, strength);
        text(img, name, r[0] + r[2] / 2, r[1] + 14, 15., white, true);
    }

    for c in custom::controls(tab, &saved.look, saved.preview, saved.hidden, WIDTH) {
        let r = [c.r[0] + LEFT, c.r[1] + TOP, c.r[2], c.r[3]];
        let middle = r[1] + r[3] / 2;
        match c.kind {
            Kind::Label => text(img, c.label, r[0], middle, 15., muted, false),
            Kind::Choice => {
                let (colour, strength) = if c.on { (chosen, 0.55) } else { (white, 0.08) };
                fill(img, r, 9, colour, strength);
                let ink = if c.on { white } else { muted };
                text(img, c.label, r[0] + r[2] / 2, middle, 15., ink, true);
            }
            Kind::Swatch => {
                if c.on {
                    fill(img, r, r[2] / 2, white, 0.9);
                }
                let dot = [r[0] + 3, r[1] + 3, r[2] - 6, r[3] - 6];
                let Some(Set::Accent(accent)) = c.set else {
                    continue;
                };
                fill(img, dot, dot[2] / 2, accent.unwrap_or(s.style.accent), 1.);
                // The one that follows Prism's own accent.
                if accent.is_none() {
                    text(img, "P", r[0] + r[2] / 2, middle, 14., white, true);
                }
            }
            Kind::Switch => {
                text(img, c.label, r[0], middle, 17., white, false);
                let track = [r[0] + r[2] - 38, middle - 11, 38, 22];
                let colour = if c.on { s.style.accent } else { [78, 100, 119] };
                fill(img, track, 11, colour, 1.);
                let knob = track[0] + if c.on { 18 } else { 2 };
                fill(img, [knob, middle - 9, 18, 18], 9, white, 1.);
            }
        }
    }
}

impl Preferences {
    // Saves a Files choice, shows it here and in every open Files window.
    pub(super) unsafe fn change_files(&mut self, s: &Settings, f: &Fonts, set: Set) {
        store::update(|saved| match set {
            Set::Preview => saved.preview = !saved.preview,
            Set::Hidden => saved.hidden = !saved.hidden,
            _ => custom::apply(&mut saved.look, set),
        });
        files::reload_all();
        self.present(s, f, false, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_controls_stay_inside_the_page_and_apart() {
        let saved = Saved::default();
        for tab in 0..SECTIONS.len() {
            let all = targets(&saved, tab);
            assert!(all.len() > SECTIONS.len(), "section {tab} is empty");
            for (i, &(r, hit_at)) in all.iter().enumerate() {
                // Below the window buttons and above the footer.
                assert!(r[0] >= 218 && r[0] + r[2] <= 702, "{hit_at:?} {r:?}");
                assert!(r[1] >= 54 && r[1] + r[3] <= 486, "{hit_at:?} {r:?}");
                for &(o, other) in &all[i + 1..] {
                    let apart = r[0] + r[2] <= o[0]
                        || o[0] + o[2] <= r[0]
                        || r[1] + r[3] <= o[1]
                        || o[1] + o[3] <= r[1];
                    assert!(apart, "{hit_at:?} covers {other:?}");
                }
                assert_eq!(hit(&saved, tab, r[0] + 1, r[1] + 1), Some(hit_at));
            }
        }
    }
}
