use super::hub::{self, ACTIVITY, BLUETOOTH, DISPLAY, HOME, MIXER, NETWORK, PLAYER, START};
use super::hub::{APPS, DEVICES};
use super::*;
mod files_page;
mod interaction;
const W: i32 = 726;
const H: i32 = 540;
const COLORS: [[u8; 3]; 6] = [
    [24, 41, 70],
    [25, 25, 32],
    [65, 32, 89],
    [12, 66, 61],
    [91, 39, 55],
    [83, 58, 27],
];
const SWATCH: [[u8; 3]; 6] = [
    [72, 144, 238],
    [99, 107, 124],
    [165, 105, 234],
    [40, 185, 158],
    [233, 106, 144],
    [236, 166, 63],
];
const SLIDERS: [(i32, &str, u32, u32); 12] = [
    (248, "Size", 26, 96),
    (291, "Edge gap", 0, 64),
    (291, "Opacity", 20, 100),
    (332, "Zoom", 0, 50),
    (375, "Speed", 50, 160),
    (332, "Blur", 0, 100),
    (291, "Icon size", 55, 120),
    (334, "Spacing", 0, 24),
    (375, "Reflection", 0, 100),
    (420, "Refraction", 0, 100),
    (463, "Colour", 0, 100),
    (248, "Clear to tinted", 0, 100),
];
enum Transition {
    Enter,
    Change(Image, Image),
    Exit,
}
struct Animation {
    start: std::time::Instant,
    layout: Layout,
    kind: Transition,
}
#[derive(Default)]
pub struct Preferences {
    hwnd: HWND,
    media: media::Data,
    hub: hub::Hub,
    player_base: Option<Image>,
    // Start and Home's glass, and where on the screen they opened.
    still: Option<std::rc::Rc<liquid::Still>>,
    still_at: (i32, i32),
    left_anchor: bool,
    last_minute: u16,
    slide_dir: i32,
    // Which player slider is held: true for the playing app's.
    dragging_volume: Option<bool>,
    home: Option<(i32, i32)>,
    page: usize,
    zoomed: bool,
    normal: f32,
    scale: f32,
    drag: Option<usize>,
    dirty: bool,
    failed: bool,
    opening: Option<Animation>,
    current: Option<Image>,
    feedback: interaction::Feedback,
    // What Files has saved, and which part of its page is showing.
    files: crate::files::store::Saved,
    files_tab: usize,
}
unsafe extern "system" fn window(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ACTIVATEAPP if w == 0 => {
            PostMessageW(h, WM_APP + 65, 0, 0);
            DefWindowProcW(h, m, w, l)
        }
        WM_CLOSE => {
            ShowWindow(h, SW_HIDE);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
fn values(s: &Settings) -> [u32; 12] {
    [
        s.height,
        s.gap,
        (s.effective_opacity() as u32 * 100 + 127) / 255,
        s.zoom,
        s.speed,
        s.diffusion,
        s.style.scale,
        s.style.spacing,
        s.reflection_strength(),
        s.style.refraction,
        s.style.colour,
        tinted(s),
    ]
}
fn slide(s: &mut Settings, i: usize, x: i32) {
    let (_, _, lo, hi) = SLIDERS[i];
    let value = lo + ((x - 402).clamp(0, 218) as u32 * (hi - lo) + 109) / 218;
    match i {
        0 => s.height = value,
        1 => s.gap = value,
        2 => s.set_opacity(((value * 255 + 50) / 100) as u8),
        3 => s.zoom = value,
        4 => s.speed = value,
        5 => s.diffusion = value,
        8 if s.rose => s.style.reflection = value,
        8 => s.reflection = value,
        9 => s.style.refraction = value,
        10 => s.style.colour = value,
        // Like Apple's one slider: clearer and sharper, or frosted and tinted.
        11 => {
            s.set_opacity((((20 + value * 80 / 100) * 255 + 50) / 100) as u8);
            s.diffusion = 8 + value * 92 / 100;
        }
        6 => s.style.scale = value,
        _ => {
            s.sync_sections();
            s.style.spacing = value;
            s.style.custom = true;
        }
    }
}
const PAGES: [&str; 9] = [
    "Dock",
    "Appearance",
    "Motion",
    "Control Center",
    "Layout",
    "Media",
    "Behavior",
    "Files",
    "Glass",
];
const BEHAVIOR: usize = 6;
const FILES: usize = 7;
const GLASS: usize = 8;
// Where the Clear to tinted slider sits, read back from the opacity.
fn tinted(s: &Settings) -> u32 {
    let opacity = (s.effective_opacity() as u32 * 100 + 127) / 255;
    (opacity.saturating_sub(20) * 100 + 40) / 80
}
const SIDE: i32 = 31;
type Switch = fn(&mut Settings) -> &mut bool;
// The switches that have no place on the other pages.
const BEHAVIORS: [(&str, Switch); 18] = [
    ("Automatically hide the taskbar", |s| &mut s.auto_hide),
    ("Show seconds in the clock", |s| &mut s.seconds),
    ("Show tooltips", |s| &mut s.tooltips),
    ("Show window previews on hover", |s| &mut s.thumbnails),
    ("Left-align standard layout", |s| &mut s.align_left),
    ("Show battery when available", |s| &mut s.show_battery),
    ("Show a bar on every display", |s| &mut s.multiple_displays),
    ("Running windows on their own display only", |s| {
        &mut s.local_windows
    }),
    ("Notification badges", |s| &mut s.badges),
    ("Transfer progress", |s| &mut s.progress),
    ("Float over maximized apps", |s| &mut s.overlay),
    ("Stay visible over full-screen apps", |s| {
        &mut s.over_fullscreen
    }),
    ("Windows key opens Prism Start", |s| &mut s.win_key),
    ("Show Prism in screenshots", |s| &mut s.show_in_captures),
    ("Windows blur (experimental)", |s| &mut s.blur),
    ("Keep clipboard history", |s| &mut s.clipboard_history),
    ("Prism volume pop-up", |s| &mut s.volume_popup),
    ("Start Prism when you sign in", |s| &mut s.autostart),
];
// Rows are this many logical pixels tall, starting here.
const ROW: i32 = 23;
const FIRST: i32 = 63;
fn behavior_row(y: i32) -> Option<usize> {
    (FIRST..FIRST + ROW * BEHAVIORS.len() as i32)
        .contains(&y)
        .then(|| ((y - FIRST) / ROW) as usize)
}
// The vertical centre of a row.
fn behavior_centre(row: usize) -> i32 {
    FIRST + ROW / 2 + ROW * row as i32
}
// Dim switches that cannot change anything with the other current settings.
fn behavior_applies(s: &Settings, row: usize) -> bool {
    match row {
        4 => !s.rose && !s.style.custom,
        7 => s.multiple_displays,
        10 => s.replace && !s.auto_hide,
        12 => s.replace,
        13 => s.glass_enabled() && !s.native_blur(),
        14 => s.glass_enabled() && !s.rose,
        _ => true,
    }
}
// The window's buttons: x, y, then the size of each, side by side.
const CAPTION: [i32; 4] = [W - 116, 12, 36, 30];
// Which of minimise, maximise and close is at a point.
fn caption_button(x: i32, y: i32) -> Option<i32> {
    let [left, top, w, h] = CAPTION;
    ((left..left + 3 * w).contains(&x) && (top..top + h).contains(&y)).then(|| (x - left) / w)
}
// A click on the Behavior page. Returns whether a setting changed.
fn click_behavior(s: &mut Settings, x: i32, y: i32) -> bool {
    let Some(row) = behavior_row(y) else {
        return false;
    };
    if !(640..690).contains(&x) || !behavior_applies(s, row) {
        return false;
    }
    let value = (BEHAVIORS[row].1)(s);
    *value = !*value;
    true
}
fn enabled(s: &Settings, i: usize) -> bool {
    match i {
        1 => !s.full,
        3 => s.animate && s.magnify,
        4 => s.animate,
        2 | 8 | 11 => s.glass_enabled(),
        5 | 9 | 10 => s.glass_enabled() && !s.native_blur(),
        _ => true,
    }
}
fn page_of(i: usize) -> usize {
    [0, 0, GLASS, 2, 2, GLASS, 1, 1, GLASS, GLASS, GLASS, GLASS][i]
}
fn background(k: f32, page: usize, glass: bool, surface: [u8; 3]) -> Image {
    let px = |n: i32| (n as f32 * k).round() as i32;
    let mut image = Image::blank(px(W), px(H));
    let frame = |im: &mut Image, x, y, w, h, r, c, a, g| {
        im.panel(px(x), px(y), px(w), px(h), k * r, c, a, g)
    };
    frame(
        &mut image,
        0,
        0,
        W,
        H,
        26.,
        surface,
        if glass { 0.88 } else { 1. },
        glass,
    );
    // The sidebar is a card like Home's rail.
    frame(&mut image, 10, 10, 181, H - 20, 16., [255; 3], 0.05, false);
    image.lit_edge([px(10), px(10), px(181), px(H - 20)], k * 16.);
    if page == 3 {
        for i in 0..24 {
            frame(
                &mut image,
                216 + i % 4 * 123,
                54 + i / 4 * 77,
                115,
                69,
                18.,
                [255; 3],
                0.09,
                false,
            );
        }
    } else if page == 4 {
        frame(&mut image, 211, 79, 496, 397, 17., [8, 9, 13], 0.27, false);
    } else if page == FILES {
        frame(&mut image, 218, 54, 484, 432, 18., [7, 8, 11], 0.33, false);
    } else if page == BEHAVIOR {
        frame(&mut image, 218, 54, 484, 432, 18., [7, 8, 11], 0.33, false);
        for i in 1..BEHAVIORS.len() as i32 {
            let y = FIRST + i * ROW;
            frame(&mut image, 236, y, 447, 1, 0., [255; 3], 0.09, false);
        }
    } else {
        // A fixed swatch lets the preview demonstrate transmission on every desktop.
        for j in 0..px(112) {
            for i in 0..px(484) {
                let x = i as f32 / k;
                let y = j as f32 / k;
                let dx = (22. - x.min(484. - x)).max(0.);
                let dy = (22. - y.min(112. - y)).max(0.);
                let mask = (22. - dx.hypot(dy)).clamp(0., 1.);
                let u = x / 484.;
                let v = y / 112.;
                let band = v - 0.7 + 0.38 * (u * 6.2 - 0.7).sin();
                let blue = (-4. * band.powi(2) - 12. * (u - 0.25).powi(2)).exp();
                let rose = (-3. * (band + 0.36).powi(2) - 11. * (u - 0.8).powi(2)).exp();
                let c = [
                    (23. + 32. * blue + 155. * rose) as u8,
                    (32. + 118. * blue + 61. * rose) as u8,
                    (56. + 152. * blue + 97. * rose) as u8,
                ];
                image.pixel(px(218) + i, px(54) + j, c, mask);
            }
        }
        frame(&mut image, 218, 181, 484, 305, 18., [7, 8, 11], 0.33, false);
        for i in 1..7 {
            frame(
                &mut image,
                236,
                184 + i * 43,
                447,
                1,
                0.,
                [255; 3],
                0.09,
                false,
            );
        }
    }
    image
}
thread_local! {
    static SURFACE:std::cell::RefCell<Option<(f32,usize,bool,[u8;3],Image)>>=const{std::cell::RefCell::new(None)};
}
fn render(s: &Settings, f: &Fonts, k: f32, failed: bool, page: usize) -> Image {
    let px = |n: i32| (n as f32 * k).round() as i32;
    let mut img = SURFACE.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|(scale, p, glass, surface, _)| {
            (*scale, *p, *glass, *surface) != (k, page, s.glass_enabled(), s.surface())
        }) {
            *cache = Some((
                k,
                page,
                s.glass_enabled(),
                s.surface(),
                background(k, page, s.glass_enabled(), s.surface()),
            ));
        }
        cache.as_ref().unwrap().4.clone()
    });
    let rect = |im: &mut Image, x, y, w, h, r: i32, c, alpha| {
        im.panel(px(x), px(y), px(w), px(h), r as f32 * k, c, alpha, false)
    };
    let dark = [255; 3];
    let muted = [202, 205, 215];
    let white = [255; 3];
    let label = |im: &mut Image, t: &str, x, y, size: f32, c, center: bool| {
        let font = f.0.as_scaled(size * k);
        let width: f32 = t.chars().map(|c| font.h_advance(font.glyph_id(c))).sum();
        im.ink(
            &f.0,
            t,
            px(x)
                + if center {
                    0
                } else {
                    (width / 2.).round() as i32
                },
            px(y),
            size * k,
            1.,
            c,
        )
    };
    // Minimise, maximise and close, where Windows puts them.
    for (i, symbol) in ["\u{e921}", "\u{e922}", "\u{e8bb}"].into_iter().enumerate() {
        let x = CAPTION[0] + i as i32 * CAPTION[2] + CAPTION[2] / 2;
        let y = CAPTION[1] + CAPTION[3] / 2;
        img.ink(&f.1, symbol, px(x), px(y), 10. * k, 1., white);
    }
    img.ink(&f.1, "\u{e713}", px(40), px(64), 26. * k, 1., white);
    label(&mut img, "Prism", 73, 54, 21., white, false);
    label(&mut img, "Settings", 73, 73, 15., muted, false);
    for (i, name) in PAGES.iter().enumerate() {
        let y = 123 + SIDE / 2 + i as i32 * SIDE;
        if page == i {
            img.panel(
                px(17),
                px(y - 15),
                px(167),
                px(30),
                16. * k,
                s.style.accent,
                0.28,
                false,
            );
        }
        img.ink(
            &f.1,
            [
                "\u{e7f4}", "\u{e790}", "\u{e945}", "\u{e9e9}", "\u{e8a9}", "\u{e8d6}", "\u{e762}",
                "\u{e8b7}", "\u{e81e}",
            ][i],
            px(32),
            px(y),
            15. * k,
            1.,
            if i == page {
                readable(s.style.accent)
            } else {
                white
            },
        );
        label(&mut img, name, 54, y, 17., white, false);
    }
    img.ink(&f.1, "\u{e7e8}", px(32), px(505), k * 16., 1., dark);
    label(&mut img, "Quit Prism", 52, 505, 17., dark, false);
    label(&mut img, PAGES[page], 219, 29, 23., dark, false);
    if page == 4 {
        for (t, x) in [
            ("Section", 267),
            ("Position", 463),
            ("Order", 613),
            ("Show", 678),
        ] {
            label(&mut img, t, x, 62, 15., muted, true);
        }
        for (row, &i) in s.style.order.iter().enumerate() {
            let y = 93 + 26 * row as i32;
            label(
                &mut img,
                style::NAMES[i],
                228,
                y,
                16.,
                if s.style.zones[i] < 3 { white } else { muted },
                false,
            );
            for (j, name) in ["Left", "Center", "Right"].into_iter().enumerate() {
                let x = 393 + 70 * j as i32;
                if s.style.zones[i] == j as u8 {
                    rect(&mut img, x - 31, y - 11, 62, 22, 10, s.style.accent, 0.28);
                }
                label(&mut img, name, x, y, 15., white, true);
            }
            for (x, g) in [(598, "\u{e70e}"), (628, "\u{e70d}")] {
                img.ink(&f.1, g, px(x), px(y), k * 13., 1., muted);
            }
            let on = s.style.zones[i] < 3;
            rect(
                &mut img,
                664,
                y - 8,
                28,
                16,
                8,
                if on { s.style.accent } else { [85, 85, 96] },
                1.,
            );
            rect(
                &mut img,
                if on { 678 } else { 666 },
                y - 6,
                12,
                12,
                6,
                white,
                1.,
            );
        }
        label(&mut img, "Reset layout", 278, 506, 17., white, true);
        label(&mut img, "Done", 660, 506, 17., white, true);
        return img;
    }
    if page == 3 {
        for (i, &(name, icon)) in tools::ACTIONS.iter().enumerate() {
            let x = 273 + i as i32 % 4 * 123;
            let y = 75 + i as i32 / 4 * 77;

            img.ink(&f.1, icon, px(x), px(y), k * 20., 1., white);
            label(&mut img, name, x, y + 29, 15., white, true);
        }
        return img;
    }
    let footer = |img: &mut Image| {
        label(
            img,
            if failed {
                "Could not save settings"
            } else {
                "Changes save automatically"
            },
            220,
            511,
            15.,
            muted,
            false,
        );
        label(img, "Reset", 562, 511, 16., white, true);
        rect(img, 613, 497, 88, 28, 14, s.style.accent, 0.37);
        label(img, "Done", 657, 511, 16., white, true);
    };
    // The Files page draws itself over this.
    if page == FILES {
        footer(&mut img);
        return img;
    }
    if page == BEHAVIOR {
        let mut current = s.clone();
        for (row, (name, switch)) in BEHAVIORS.into_iter().enumerate() {
            let y = behavior_centre(row);
            let on = *switch(&mut current);
            let applies = behavior_applies(s, row);
            let alpha = if applies { 1. } else { 0.32 };
            label(
                &mut img,
                name,
                236,
                y,
                17.,
                if applies { white } else { muted },
                false,
            );
            let track = if on { s.style.accent } else { [78, 100, 119] };
            rect(&mut img, 650, y - 9, 34, 18, 9, track, alpha);
            let knob = if on { 668 } else { 652 };
            rect(&mut img, knob, y - 7, 14, 14, 7, white, alpha);
        }
        footer(&mut img);
        return img;
    }
    let mut sample = s.clone();
    sample.windows_pins_imported = false;
    sample.height = if s.rose { 27 } else { 48 };
    let l = Layout::new(
        &sample,
        RECT {
            left: 0,
            top: 0,
            right: 744,
            bottom: 400,
        },
        120,
        0,
    );
    let time = SYSTEMTIME {
        wHour: 9,
        wMinute: 41,
        wMonth: 6,
        wDay: 12,
        ..Default::default()
    };
    let mut m = motion::Motion::default();
    if page == 2 {
        for _ in 0..18 {
            m.step(
                &l,
                s,
                POINT {
                    x: l.x
                        + l.buttons[1.min(l.buttons.len() - 1)].1
                        + l.buttons[1.min(l.buttons.len() - 1)].2 / 2,
                    y: l.y + 15,
                },
                0.016,
            );
        }
    }
    let mut preview = Renderer::default();
    let height = px(31 + s.height as i32 / 3).min(px(463) * l.h / l.w);
    let width = height * l.w / l.h;
    let offset = if s.full {
        0
    } else {
        px((s.gap.min(32) as i32 - 16) / 2) * if s.top { 1 } else { -1 }
    };
    for row in 0..light::ROWS as i32 {
        for col in 0..96 {
            let x = px(460) - width / 2 + (2 * col + 1) * width / 192;
            let y =
                px(112) - height / 2 + offset + (2 * row + 1) * height / (2 * light::ROWS as i32);
            let i = ((y * img.w + x) * 4) as usize;
            preview
                .colors
                .push([img.data[i + 2], img.data[i + 1], img.data[i]]);
        }
    }
    // Live glass bends the swatch the way it bends the desktop.
    if sample.glass_enabled() && !sample.show_in_captures && !sample.native_blur() {
        let left = px(460) - width / 2;
        let top = px(112) - height / 2 + offset;
        let mut pixels = Vec::with_capacity((l.w * l.h) as usize);
        for j in 0..l.h {
            for i in 0..l.w {
                let x = left + i * width / l.w;
                let y = top + j * height / l.h;
                let at = ((y * img.w + x) * 4) as usize;
                pixels.push([img.data[at + 2], img.data[at + 1], img.data[at]]);
            }
        }
        let blur = liquid::frost_radius(&sample, l.h);
        preview.backdrop = Some(std::sync::Arc::new(liquid::Backdrop::new(
            pixels, l.w, l.h, 0, 0, blur,
        )));
    }
    let mini = preview.draw(&l, &sample, &[], &m, null_mut(), time, f);
    img.blit(
        &mini,
        px(460) - width / 2,
        px(112) - height / 2 + offset
            - if s.top {
                0
            } else {
                height * l.headroom(s) / l.h
            },
        width,
        height * mini.h / l.h,
    );
    let toggle = |im: &mut Image, name: &str, y, on: bool| {
        label(im, name, 236, y, 18., dark, false);
        rect(
            im,
            648,
            y - 11,
            38,
            22,
            11,
            if on { s.style.accent } else { [78, 100, 119] },
            1.,
        );
        rect(im, if on { 666 } else { 650 }, y - 9, 18, 18, 9, white, 1.);
    };
    let segment = |im: &mut Image, name: &str, y, items: &[&str], sel: usize| {
        label(im, name, 236, y, 18., dark, false);
        rect(im, 392, y - 14, 294, 28, 14, [0, 8, 18], 0.41);
        let w = 294 / items.len() as i32;
        for (i, text) in items.iter().enumerate() {
            let x = 392 + w * i as i32;
            if i == sel {
                im.panel(
                    px(x + 2),
                    px(y - 12),
                    px(w - 4),
                    px(24),
                    12. * k,
                    s.style.accent,
                    0.34,
                    false,
                );
            }
            label(im, text, x + w / 2, y, 16., dark, true);
        }
    };
    match page {
        0 => {
            segment(
                &mut img,
                "Style",
                205,
                &["Floating", "Full width", "Rose"],
                if s.rose { 2 } else { s.full as usize },
            );
            segment(
                &mut img,
                "Position",
                334,
                &["Top", "Bottom"],
                (!s.top) as usize,
            );
            toggle(&mut img, "Group windows by app", 377, s.group);
            toggle(&mut img, "Replace Windows taskbar", 420, s.replace);
            toggle(&mut img, "Magnification", 463, s.magnify);
        }
        1 => {
            segment(
                &mut img,
                "Shape",
                205,
                &["Square", "Rounded", "Pill"],
                if s.radius == 0 {
                    0
                } else if s.radius == 50 {
                    2
                } else {
                    1
                },
            );
            label(&mut img, "Tint", 236, 248, 17., dark, false);
            for i in 0..6 {
                let x = 416 + 49 * i as i32;
                if s.tint == COLORS[i] {
                    rect(&mut img, x - 15, 233, 30, 30, 15, s.style.accent, 1.);
                    rect(&mut img, x - 13, 235, 26, 26, 13, white, 1.);
                }
                rect(&mut img, x - 10, 238, 20, 20, 10, SWATCH[i], 1.);
            }
        }
        GLASS => {
            toggle(
                &mut img,
                "Liquid Glass across Prism",
                205,
                s.glass_enabled(),
            );
        }
        _ => {
            toggle(&mut img, "Animations", 205, s.animate);
            toggle(&mut img, "Magnification", 248, s.magnify);
        }
    }
    for (i, (y, name, lo, hi)) in SLIDERS.into_iter().enumerate() {
        if page_of(i) != page {
            continue;
        }
        let value = values(s)[i];
        let distance = ((value.clamp(lo, hi) - lo) * 218 / (hi - lo)) as i32;
        let a = if enabled(s, i) { 1. } else { 0.32 };
        label(
            &mut img,
            name,
            236,
            y,
            18.,
            if enabled(s, i) { dark } else { muted },
            false,
        );
        rect(&mut img, 402, y - 2, 218, 5, 2, [238, 250, 255], 0.29);
        rect(&mut img, 402, y - 2, distance, 5, 2, white, a);
        rect(
            &mut img,
            392 + distance,
            y - 9,
            20,
            20,
            10,
            [162, 167, 180],
            0.7,
        );
        rect(&mut img, 393 + distance, y - 9, 18, 18, 9, white, 1.);
        label(
            &mut img,
            &format!("{}{}", value, if i < 2 || i == 7 { " px" } else { "%" }),
            659,
            y,
            15.,
            muted,
            true,
        );
    }
    if page == 2 {
        toggle(
            &mut img,
            "App icons in Rose",
            420,
            if s.rose {
                s.style.app_icons
            } else {
                s.alternate.style.app_icons
            },
        );
        toggle(&mut img, "Audio visualizer", 463, s.style.meter);
    }
    label(&mut img, "Accent", 42, 424, 16., white, true);
    label(&mut img, "Tint", 33, 460, 16., white, true);
    for (i, y) in [(0, 424), (1, 460)] {
        let color = if i == 0 { s.style.accent } else { s.tint };
        rect(&mut img, 123, y - 13, 45, 26, 13, white, 0.4);
        rect(&mut img, 125, y - 11, 41, 22, 11, color, 1.);
    }
    footer(&mut img);
    img
}
fn slide_frame(
    from: &Image,
    img: &Image,
    frame: &mut Image,
    smooth: f32,
    direction: i32,
    scale: f32,
) {
    let mix = (smooth * 256.).round() as u16;
    let stride = (img.w * 4) as usize;
    let shift = (direction as f32 * scale * 24.) as i32;
    let out = (shift as f32 * smooth).round() as i32;
    let fixed = (66. * scale).round() as usize * 4;
    for (j, row) in frame.data.chunks_exact_mut(stride).enumerate() {
        let at = |dy: i32| ((j as i32 + dy).clamp(0, img.h - 1) as usize) * stride;
        let content = shift != 0 && j as f32 > 50. * scale && (j as f32) < 432. * scale;
        let a = at(if content { out } else { 0 });
        let b = at(if content { out - shift } else { 0 });
        let fixed_row = if content { fixed } else { 0 };
        let blend = |dest: &mut [u8], p: usize, q: usize| {
            for ((d, &x), &y) in dest.iter_mut().zip(&from.data[p..]).zip(&img.data[q..]) {
                *d = ((x as u16 * (256 - mix) + y as u16 * mix + 128) >> 8) as u8;
            }
        };
        blend(&mut row[..fixed_row], at(0), at(0));
        blend(&mut row[fixed_row..], a + fixed_row, b + fixed_row);
    }
}
fn demo_pages(s: &Settings, f: &Fonts) {
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(fs::File::create("prism-pages.png").unwrap()),
        452,
        452,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_animated(144, 0).unwrap();
    enc.set_frame_delay(1, 40).unwrap();
    let mut out = enc.write_header().unwrap();
    let mut data = media::Data {
        volume: Some(54),
        ..Default::default()
    };
    let mut pages = Vec::new();
    for tab in [HOME, PLAYER, MIXER, START] {
        let h = hub::Hub {
            tab,
            ..Default::default()
        };
        pages.push(hub::render(s, f, 1., &data, &h));
    }
    let mut frame = Image::blank(452, 452);
    let mut h = hub::Hub {
        tab: PLAYER,
        volume: 0.54,
        ..Default::default()
    };
    let mut rgb = vec![0u8; frame.data.len()];
    for i in 0..144 {
        // Silent UI demonstration with synthetic meter readings, no captured audio.
        data.levels = (0..42)
            .map(|j| {
                let x = j as f32 * 0.24 + i as f32 * 0.14;
                (0.03 + 0.65 * x.sin().powi(2) * (x * 1.7).cos().powi(2))
                    * if (27..70).contains(&i) { 1. } else { 0. }
            })
            .collect();
        h.last = Some(std::time::Instant::now() - std::time::Duration::from_millis(25));
        h.tick(s, &data);
        let mut player = pages[1].clone();
        h.overlay(&mut player, s, 1., f, &data);
        let page = |n: usize| if n == 1 { &player } else { &pages[n] };
        let (a, b, start) = if i < 68 {
            (0, 1, 20)
        } else if i < 92 {
            (1, 2, 68)
        } else if i < 128 {
            (2, 3, 92)
        } else {
            (3, 0, 128)
        };
        let t = ((i as f32 - start as f32) / 11.).clamp(0., 1.);
        slide_frame(
            page(a),
            page(b),
            &mut frame,
            t * t * (3. - 2. * t),
            if a > b { -1 } else { 1 },
            1.,
        );
        for (c, p) in rgb.chunks_exact_mut(4).zip(frame.data.chunks_exact(4)) {
            let a = p[3].max(1) as u32;
            for k in 0..3 {
                c[k] = (p[2 - k] as u32 * 255 / a).min(255) as u8;
            }
            c[3] = p[3];
        }
        out.write_image_data(&rgb).unwrap();
    }
    out.finish().unwrap();
}
impl Preferences {
    pub unsafe fn needs_media(&self) -> bool {
        self.page == 5 && !self.hwnd.is_null() && IsWindowVisible(self.hwnd) != 0
    }
    pub unsafe fn watch(&self) -> usize {
        if self.needs_media() {
            self.hub.tab
        } else {
            usize::MAX
        }
    }
    pub unsafe fn update_media(&mut self, s: &Settings, f: &Fonts, data: &media::Data) -> bool {
        if !self.needs_media() {
            self.media = data.clone();
            return false;
        }
        if self.opening.is_some() {
            return false;
        }
        let tab = self.hub.tab;
        let mut refresh = false;
        if let Some(rx) = &self.hub.pending
            && let Ok(list) = rx.try_recv()
        {
            self.hub.list = list;
            self.hub.loaded = Some(std::time::Instant::now());
            self.hub.pending = None;
            refresh = tab == START;
        }
        if let Some(rx) = &self.hub.scanning
            && let Ok(files) = rx.try_recv()
        {
            self.hub.files = files;
            self.hub.scanned = Some(std::time::Instant::now());
            self.hub.scanning = None;
            self.hub.search();
            refresh |= tab == START;
        }
        let track = self.media.title != data.title
            || self.media.artist != data.artist
            || self.media.playing != data.playing
            || self.media.timeline.is_some() != data.timeline.is_some()
            || self.media.art.is_some() != data.art.is_some()
            || self.media.app != data.app;
        let audio = self.media.volume != data.volume || self.media.muted != data.muted;
        if tab == HOME {
            let mut t = SYSTEMTIME::default();
            GetLocalTime(&mut t);
            refresh |= self.last_minute != t.wMinute || track || audio;
            self.last_minute = t.wMinute;
        }
        if matches!(tab, HOME | NETWORK | BLUETOOTH | MIXER | ACTIVITY) {
            refresh |= self.media.info != data.info || (tab == MIXER && audio);
        }
        if tab == MIXER {
            let (len, shown) = mixer_list(&self.hub, &data.info);
            self.hub.offset = self.hub.offset.min(len.saturating_sub(shown));
        }
        if tab == BLUETOOTH {
            self.hub.offset = self
                .hub
                .offset
                .min(data.info.paired.len().saturating_sub(4));
        }
        let muted = self.media.muted != data.muted;
        self.media = data.clone();
        if tab == PLAYER {
            let moving = self.hub.tick(s, data);
            if track || muted {
                self.present(s, f, false, true);
                return true;
            }
            if moving && let Some(base) = &self.player_base {
                let mut frame = base.clone();
                self.hub.overlay(&mut frame, s, self.scale, f, &self.media);
                let mut r = RECT::default();
                GetWindowRect(self.hwnd, &mut r);
                display(
                    self.hwnd,
                    &Layout {
                        x: r.left,
                        y: r.top,
                        w: frame.w,
                        h: frame.h,
                        buttons: vec![],
                    },
                    &frame,
                );
                self.current = Some(frame);
                self.feedback.dirty = true;
            }
            return moving && s.animate;
        }
        if refresh {
            self.present(s, f, false, track && tab == HOME);
        }
        refresh
    }
    unsafe fn navigate(&mut self, s: &Settings, f: &Fonts, tab: usize) {
        if self.hub.tab == tab {
            return;
        }
        self.slide_dir = if tab > self.hub.tab { 1 } else { -1 };
        self.hub.select(tab);
        self.present(s, f, false, true);
    }
    unsafe fn panel(&mut self, s: &Settings, f: &Fonts, tab: usize) {
        if self.needs_media()
            && self.hub.tab == tab
            && !self
                .opening
                .as_ref()
                .is_some_and(|a| matches!(a.kind, Transition::Exit))
        {
            self.dismiss(s);
            return;
        }
        self.left_anchor = tab == START;
        self.page = 5;
        self.hub.select(tab);
        self.show(s, f)
    }
    pub unsafe fn start(&mut self, s: &Settings, f: &Fonts, search: bool) {
        if search && self.needs_media() && self.hub.tab == START {
            self.hub.all = true;
            self.hub.focus = true;
            self.redraw(s, f);
            return;
        }
        self.panel(s, f, START);
        if search {
            self.hub.all = true;
            self.hub.focus = true;
            self.present(s, f, true, true);
        }
    }
    pub unsafe fn music(&mut self, s: &Settings, f: &Fonts) {
        self.panel(s, f, PLAYER)
    }
    pub unsafe fn mixer(&mut self, s: &Settings, f: &Fonts) {
        self.panel(s, f, MIXER)
    }
    pub unsafe fn network(&mut self, s: &Settings, f: &Fonts) {
        self.panel(s, f, NETWORK)
    }
    pub unsafe fn dashboard(&mut self, s: &Settings, f: &Fonts) {
        self.panel(s, f, HOME)
    }
    pub unsafe fn activity(&mut self, s: &Settings, f: &Fonts) {
        self.panel(s, f, ACTIVITY)
    }
    fn image(&mut self, s: &Settings, f: &Fonts) -> Image {
        self.player_base = None;
        if self.page == 5 {
            let mut frame = liquid::behind(self.still.as_ref(), self.still_at, || {
                hub::render(s, f, self.scale, &self.media, &self.hub)
            });
            if self.hub.tab == PLAYER {
                self.player_base = Some(frame.clone());
                self.hub.tick(s, &self.media);
                self.hub.overlay(&mut frame, s, self.scale, f, &self.media);
            }
            frame
        } else {
            let mut frame = render(s, f, self.scale, self.failed, self.page);
            if self.page == FILES {
                // Read again, since a Files window may have changed it.
                self.files = crate::files::store::read();
                files_page::draw(&mut frame, s, f, self.scale, &self.files, self.files_tab);
            }
            frame
        }
    }
    unsafe fn position(&mut self, s: &Settings, r: &mut RECT) {
        if self.page == 5 {
            self.home.get_or_insert((r.left, r.top));
            let size = (452. * self.scale) as i32;
            let screen = screens::bounds();
            let gap = ((s.height + s.gap + 12) * screens::dpi() / 96) as i32;
            r.left = if self.left_anchor {
                screen.left + 16
            } else {
                (screen.right - size - 16).max(screen.left)
            };
            let limit = (screen.bottom - screen.top - size).max(0);
            r.top = screen.top
                + if s.top {
                    gap.min(limit)
                } else {
                    (limit - gap).max(0)
                };
        } else if let Some((x, y)) = self.home.take() {
            r.left = x;
            r.top = y;
        }
    }

    pub fn preview(s: &Settings, f: &Fonts) {
        render(s, f, 1., false, 4).save("target/layout.png");
        let mut sample = s.clone();
        sample.pins = [
            "explorer.exe",
            "System32\\notepad.exe",
            "System32\\cmd.exe",
            "System32\\Taskmgr.exe",
        ]
        .iter()
        .map(|p| format!("C:\\Windows\\{p}"))
        .collect();
        sample.launchers.clear();
        if std::env::args().any(|a| a == "--panel-preview") {
            demo_pages(&sample, f);
        }
        let data = media::Data::default();
        for (tab, name) in [
            "home",
            "media",
            "mixer",
            "display",
            "network",
            "bluetooth",
            "activity",
            "start",
        ]
        .iter()
        .enumerate()
        {
            let mut h = hub::Hub {
                tab,
                ..Default::default()
            };
            let mut frame = hub::render(&sample, f, 1., &data, &h);
            if tab == PLAYER {
                h.tick(s, &data);
                h.overlay(&mut frame, s, 1., f, &data);
            }
            frame.save(&format!("target/{name}.png"));
        }
        // The mixer with made-up devices and apps, closed and picking.
        let device = |name: &str, current| crate::devices::Device {
            id: name.into(),
            name: name.into(),
            current,
        };
        let mut sound = media::Data {
            volume: Some(66),
            app: Some(("brave".into(), 40, false)),
            ..Default::default()
        };
        sound.info = std::sync::Arc::new(media::Info {
            outputs: vec![
                device("Speakers (Sample audio)", true),
                device("Headphones (a long device name that is cut)", false),
            ],
            inputs: vec![device("Microphone (Sample camera)", true)],
            channels: ["Music", "Browser", "Game", "Chat", "System sounds"]
                .map(|name| media::Channel {
                    id: name.into(),
                    name: name.into(),
                    level: 70,
                    muted: false,
                })
                .into(),
            ..Default::default()
        });
        // Every highlight drawn over the page it belongs to.
        let views = [
            ("home", HOME, None, false),
            ("display", DISPLAY, None, false),
            ("network", NETWORK, None, false),
            ("activity", ACTIVITY, None, false),
            ("start", START, None, false),
            ("power", START, None, true),
            ("search", START, None, false),
            ("player", PLAYER, None, false),
            ("mixer-devices", MIXER, None, false),
            ("mixer-picking", MIXER, Some(false), false),
        ];
        for (name, tab, picking, power) in views {
            let mut p = Preferences {
                page: 5,
                media: sound.clone(),
                ..Default::default()
            };
            p.hub.tab = tab;
            p.hub.picking = picking;
            p.hub.power = power;
            if name == "search" {
                p.hub.query = "trip".into();
                p.hub.focus = true;
                p.hub.found = [
                    ("Trip photos  \u{b7}  Pictures", "a"),
                    ("trip plan.docx  \u{b7}  Documents", "b"),
                ]
                .map(|(a, b)| (a.into(), b.into()))
                .into();
                p.hub.found_dirs = vec![true, false];
            }
            let mut frame = hub::render(s, f, 1., &p.media, &p.hub);
            frame.clone().save(&format!("target/{name}.png"));
            let mut found = Vec::new();
            for y in 46..452 {
                for x in 66..452 {
                    if let Some(r) = p.target(s, x, y)
                        && !found.contains(&r)
                    {
                        found.push(r);
                    }
                }
            }
            for r in found {
                frame.highlight(r, 15., readable(s.style.accent), 1., 0., 0., false);
            }
            frame.save(&format!("target/hot-{name}.png"));
        }
        render(s, f, 1., false, 0).save("settings-preview.png");
        render(s, f, 1., false, 1).save("target/glass.png");
        render(s, f, 1., false, 2).save("target/motion.png");
        render(s, f, 1., false, 3).save("controls-preview.png");
        render(s, f, 1., false, BEHAVIOR).save("target/behavior.png");
        render(s, f, 1., false, GLASS).save("target/glass-page.png");
        for tab in 0..3 {
            let mut frame = render(s, f, 1., false, FILES);
            let saved = Default::default();
            files_page::draw(&mut frame, s, f, 1., &saved, tab);
            frame.save(&format!("target/files-page-{tab}.png"));
        }
    }
    pub unsafe fn controls(&mut self, s: &Settings, f: &Fonts) {
        self.page = 3;
        self.show(s, f);
    }
    pub unsafe fn settings(&mut self, s: &Settings, f: &Fonts) {
        if self.page >= 3 {
            self.page = 0;
        }
        self.show(s, f);
    }
    pub unsafe fn behavior(&mut self, s: &Settings, f: &Fonts) {
        self.page = BEHAVIOR;
        self.show(s, f);
    }
    pub unsafe fn files_settings(&mut self, s: &Settings, f: &Fonts) {
        self.page = FILES;
        self.files_tab = 0;
        self.show(s, f);
    }
    unsafe fn show(&mut self, s: &Settings, f: &Fonts) {
        if self.hwnd.is_null() {
            let class = wide("PrismPreferences");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(window),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            let work = screens::info().unwrap_or_default().rcWork;
            self.scale = (screens::dpi() as f32 / 96.)
                .min((work.bottom - work.top - 32) as f32 / H as f32)
                .min((work.right - work.left - 20) as f32 / W as f32);
            self.normal = self.scale;
            let x = (work.right + work.left - (W as f32 * self.scale) as i32) / 2;
            let y = (work.bottom + work.top - (H as f32 * self.scale) as i32) / 2;
            self.hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_APPWINDOW,
                class.as_ptr(),
                wide("Prism Settings").as_ptr(),
                WS_POPUP,
                x,
                y,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
        }
        if IsIconic(self.hwnd) != 0 {
            ShowWindow(self.hwnd, SW_RESTORE);
        }
        let entering = IsWindowVisible(self.hwnd) == 0;
        self.slide_dir = 0;
        self.present(s, f, entering, true);
        ShowWindow(self.hwnd, SW_SHOW);
        SetForegroundWindow(self.hwnd);
        SetFocus(self.hwnd);
    }
    unsafe fn dismiss(&mut self, s: &Settings) {
        if !s.animate || self.current.is_none() {
            self.opening = None;
            ShowWindow(self.hwnd, SW_HIDE);
            return;
        }
        let mut r = zeroed();
        GetWindowRect(self.hwnd, &mut r);
        let layout = Layout {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
            buttons: vec![],
        };
        self.opening = Some(Animation {
            start: std::time::Instant::now(),
            layout,
            kind: Transition::Exit,
        });
    }
    pub unsafe fn advance(&mut self, s: &Settings) -> bool {
        let (Some(anim), Some(img)) = (self.opening.as_mut(), self.current.as_ref()) else {
            return false;
        };
        let duration = match anim.kind {
            Transition::Enter if self.page == 5 => 0.34,
            Transition::Enter => 0.265,
            Transition::Change(..) if self.slide_dir != 0 => 0.26,
            Transition::Change(..) => 0.165,
            Transition::Exit => 0.135,
        };
        let t = if s.animate {
            (anim.start.elapsed().as_secs_f32() * s.speed as f32 / (100. * duration)).min(1.)
        } else {
            1.
        };
        let smooth = t * t * (3. - 2. * t);
        let layout = &mut anim.layout;
        match &mut anim.kind {
            Transition::Enter => {
                let rest = (1. - t).powi(3) * (1. - 1.85 * t);
                let y = layout.y;
                let direction = if self.page == 5 && s.top { -1. } else { 1. };
                layout.y += (direction * rest * self.scale * if self.page == 5 { 46. } else { 21. })
                    .round() as i32;
                display_alpha(
                    self.hwnd,
                    layout,
                    img,
                    (255. - 234. * (1. - t).powi(3)) as u8,
                );
                layout.y = y;
            }
            Transition::Exit => {
                if t >= 1. {
                    ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    let y = layout.y;
                    if self.page == 5 {
                        layout.y += (if s.top { -1. } else { 1. } * smooth * 16. * self.scale)
                            .round() as i32;
                    }
                    display_alpha(self.hwnd, layout, img, (255. * (1. - smooth)) as u8);
                    layout.y = y;
                }
            }
            Transition::Change(from, frame) => {
                slide_frame(from, img, frame, smooth, self.slide_dir, self.scale);
                display(self.hwnd, layout, frame);
            }
        }
        if t >= 1. {
            self.slide_dir = 0;
            self.opening = None;
        }
        true
    }
    unsafe fn present(&mut self, s: &Settings, f: &Fonts, entering: bool, transition: bool) {
        if self.hwnd.is_null() {
            return;
        }
        let mut r = zeroed();
        GetWindowRect(self.hwnd, &mut r);
        if let Some(anim) = self.opening.take() {
            r.left = anim.layout.x;
            r.top = anim.layout.y;
        }
        self.position(s, &mut r);
        let label = if self.page == 5 {
            hub::NAMES[self.hub.tab]
        } else {
            PAGES[self.page]
        };
        SetWindowTextW(self.hwnd, wide(&format!("Prism - {label}")).as_ptr());
        if self.page != 5 {
            self.still = None;
        } else if IsWindowVisible(self.hwnd) == 0 {
            let side = (452. * self.scale) as i32;
            let window = RECT {
                left: r.left,
                top: r.top,
                right: r.left + side,
                bottom: r.top + side,
            };
            self.still = liquid::Still::take(window, self.scale, s);
            self.still_at = (r.left, r.top);
        }
        let img = self.image(s, f);
        let layout = Layout {
            x: r.left,
            y: r.top,
            w: img.w,
            h: img.h,
            buttons: vec![],
        };
        if transition || entering {
            self.feedback = Default::default();
        }
        self.feedback.dirty = true;
        let old = self.current.replace(img);
        let img = self.current.as_ref().unwrap();
        if !s.animate || !transition {
            self.slide_dir = 0;
        }
        if s.animate && transition {
            let kind = match old {
                Some(prev) if !entering && prev.w == img.w && prev.h == img.h => {
                    Transition::Change(prev, Image::blank(img.w, img.h))
                }
                _ => Transition::Enter,
            };
            self.opening = Some(Animation {
                start: std::time::Instant::now(),
                layout,
                kind,
            });
            self.advance(s);
        } else {
            display(self.hwnd, &layout, img);
        }
    }
    pub unsafe fn redraw(&mut self, s: &Settings, f: &Fonts) {
        self.present(s, f, false, false);
    }
    pub unsafe fn owns(&self, h: HWND) -> bool {
        !h.is_null() && self.hwnd == h
    }
    unsafe fn hub_event(
        &mut self,
        msg: &MSG,
        s: &mut Settings,
        f: &Fonts,
        feed: Option<&media::Feed>,
        x: i32,
        y: i32,
    ) -> bool {
        let h = self.hwnd;
        let tab = self.hub.tab;
        if msg.message == WM_APP + 65 {
            if GetForegroundWindow() != h && self.needs_media() && self.opening.is_none() {
                self.dismiss(s);
            }
            return false;
        }
        let width = if s.style.meter { 260 } else { 376 };
        let all = self.hub.all || !self.hub.query.is_empty();
        let data = &self.media;
        let key = msg.wParam as u16;
        let press = msg.message == WM_LBUTTONDOWN;
        let drag = msg.message == WM_MOUSEMOVE && GetCapture() == h;
        if msg.message == WM_LBUTTONUP
            && (self.dragging_volume.is_some() || self.hub.mixer_drag.is_some())
        {
            self.dragging_volume = None;
            self.hub.mixer_drag = None;
            ReleaseCapture();
            return false;
        }
        if msg.message == WM_KEYDOWN && key == VK_ESCAPE || press && y < 45 && x >= 404 {
            self.dismiss(s);
            return false;
        }
        if press && (10..56).contains(&x) && (48..440).contains(&y) {
            self.navigate(s, f, ((y - 48) / 49) as usize);
            return false;
        }
        if press && y < 45 && (363..404).contains(&x) {
            self.settings(s, f);
            return false;
        }
        // While something is typed in Start, the arrows don't change pages.
        if msg.message == WM_KEYDOWN
            && (key == VK_LEFT || key == VK_RIGHT)
            && (tab != START || self.hub.query.is_empty())
        {
            self.navigate(s, f, (tab + if key == VK_LEFT { 7 } else { 1 }) % 8);
            return false;
        }
        if msg.message == WM_MOUSEWHEEL {
            let up = (msg.wParam >> 16) as i16 > 0;
            let (len, cap, step) = match tab {
                START if all => (self.hub.results().len(), 6, 1),
                START => (s.pins.len(), 8, 4),
                MIXER => {
                    let (len, shown) = mixer_list(&self.hub, &data.info);
                    (len, shown, 1)
                }
                BLUETOOTH => (data.info.paired.len(), 4, 1),
                _ => (0, 0, 1),
            };
            let max = len.saturating_sub(cap).div_ceil(step) * step;
            if max > 0 {
                self.hub.offset = if up {
                    self.hub.offset.saturating_sub(step)
                } else {
                    (self.hub.offset + step).min(max)
                };
                self.hub.index = self.hub.offset;
                self.redraw(s, f);
            }
            return false;
        }
        if tab == START && self.hub.power {
            if press && (82..426).contains(&x) {
                if (54..90).contains(&y) {
                    self.hub.power = false;
                    self.feedback = Default::default();
                    self.redraw(s, f);
                } else if (96..336).contains(&y)
                    && let Some(&(action, ..)) = crate::power::ALL.get(((y - 96) / 48) as usize)
                {
                    self.dismiss(s);
                    crate::power::run(action);
                }
            }
            return false;
        }
        if tab == START {
            // Ctrl with Alt is AltGr, which types characters.
            if msg.message == WM_KEYDOWN
                && GetKeyState(VK_CONTROL as i32) < 0
                && GetKeyState(VK_MENU as i32) >= 0
                && matches!(key as u8, b'A' | b'C' | b'X' | b'V')
            {
                let had = self.hub.query.clone();
                match key as u8 {
                    b'A' => self.hub.selected = !had.is_empty(),
                    b'C' => clipboard_write(h, &had),
                    b'X' => {
                        clipboard_write(h, &had);
                        self.hub.query.clear();
                        self.hub.selected = false;
                    }
                    _ => {
                        if let Some(text) = clipboard_read(h) {
                            self.hub.insert(&text);
                        }
                    }
                }
                self.hub.focus = true;
                if self.hub.query != had {
                    self.hub.offset = 0;
                    self.hub.index = 0;
                    self.hub.search();
                }
                self.redraw(s, f);
                return false;
            }
            if msg.message == WM_CHAR {
                if key == VK_BACK {
                    self.hub.erase();
                } else if let Some(ch) = char::from_u32(msg.wParam as u32)
                    && !ch.is_control()
                {
                    self.hub.insert(ch.encode_utf8(&mut [0; 4]));
                } else {
                    return false;
                }
                self.hub.focus = true;
                self.hub.offset = 0;
                self.hub.index = 0;
                self.hub.search();
                self.redraw(s, f);
                return false;
            }
            if msg.message == WM_KEYDOWN && (key == VK_UP || key == VK_DOWN) {
                self.hub.all = true;
                let count = self.hub.results().len();
                let next = if key == VK_DOWN {
                    self.hub.index + 1
                } else {
                    self.hub.index.saturating_sub(1)
                };
                self.hub.index = next.min(count.saturating_sub(1));
                self.hub.offset = self
                    .hub
                    .offset
                    .min(self.hub.index)
                    .max(self.hub.index.saturating_sub(5));
                self.redraw(s, f);
                return false;
            }
            if press && (82..426).contains(&x) && (62..105).contains(&y) {
                self.hub.all = true;
                self.hub.focus = true;
                self.hub.selected = false;
                self.hub.offset = 0;
                self.hub.index = 0;
                self.redraw(s, f);
                return false;
            }
            if press && (315..427).contains(&x) && (116..153).contains(&y) {
                self.hub.query.clear();
                self.hub.selected = false;
                self.hub.search();
                self.hub.all = !all;
                self.hub.offset = 0;
                self.hub.index = 0;
                self.present(s, f, false, true);
                return false;
            }
            if press && (383..420).contains(&y) && (82..426).contains(&x) {
                if x >= 373 {
                    self.hub.power = true;
                    self.feedback = Default::default();
                    self.redraw(s, f);
                } else if x >= 303 {
                    self.navigate(s, f, HOME);
                } else {
                    self.dismiss(s);
                    launch(if x < 189 {
                        "shell:Personal"
                    } else {
                        "shell:Downloads"
                    });
                }
                return false;
            }
            let enter = msg.message == WM_KEYDOWN && key == VK_RETURN;
            if enter || press && (82..426).contains(&x) && (161..365).contains(&y) {
                let i = if enter {
                    self.hub.index
                } else if all {
                    self.hub.offset + ((y - 161) / 34) as usize
                } else {
                    self.hub.offset
                        + (((y - 161) / 99).min(1) * 4 + ((x - 83) / 85).clamp(0, 3)) as usize
                };
                if all {
                    if let Some(path) = self.hub.results().get(i).map(|p| p.1.clone()) {
                        self.dismiss(s);
                        launch(&path);
                    }
                } else if let Some(path) = s.pins.get(i) {
                    self.dismiss(s);
                    open_pin(path);
                }
                return false;
            }
        }
        if tab == PLAYER {
            let center = 66 + width / 2;
            if press
                && (301..327).contains(&y)
                && (132..width + 1).contains(&x)
                && data.timeline.as_ref().is_some_and(|t| t.seek)
                && let Some(feed) = feed
            {
                feed.command(media::Command::Seek(
                    (x - 135) as f64 / (width - 138) as f64,
                    data.title.clone(),
                ));
                return false;
            }
            if press && (69..104).contains(&x) && (328..368).contains(&y) {
                tools::action(5);
                return false;
            }
            if press && (370..422).contains(&y) {
                for (dx, id) in [(-69, 8), (0, 9), (69, 10)] {
                    if (x - center - dx).abs() < 26 {
                        self.hub.pulse = Some((std::time::Instant::now(), center + dx));
                        tools::action(id);
                        if let Some(source) = feed {
                            source.command(media::Command::Refresh);
                        }
                        break;
                    }
                }
                return false;
            }
            let over = |rows: std::ops::Range<i32>| {
                press && (104..width + 52).contains(&x) && rows.contains(&y)
            };
            let slider = if over(328..368) {
                Some(false)
            } else if data.app.is_some() && over(420..442) {
                Some(true)
            } else {
                self.dragging_volume.filter(|_| drag)
            };
            if let Some(app) = slider {
                if let Some(feed) = feed {
                    self.dragging_volume = Some(app);
                    SetCapture(h);
                    let value = ((x - 110) * 100 / (width - 66)).clamp(0, 100) as u32;
                    if app {
                        feed.command(media::Command::AppVolume(value));
                    } else {
                        feed.volume(value);
                    }
                }
                return false;
            }
        }
        if tab == MIXER
            && (press || drag)
            && let Some(feed) = feed
        {
            if let Some(input) = self.hub.picking {
                if press && (54..88).contains(&y) && (82..426).contains(&x) {
                    self.hub.picking = None;
                    self.feedback = Default::default();
                    self.hub.offset = 0;
                    self.redraw(s, f);
                } else if press && (96..376).contains(&y) && (82..426).contains(&x) {
                    let found = if input {
                        &data.info.inputs
                    } else {
                        &data.info.outputs
                    };
                    if let Some(d) = found.get(self.hub.offset + ((y - 96) / 40) as usize) {
                        feed.command(media::Command::Device(d.id.clone()));
                        self.hub.picking = None;
                        self.feedback = Default::default();
                        self.hub.offset = 0;
                        self.redraw(s, f);
                    }
                }
                return false;
            }
            if press && (55..126).contains(&y) && (82..426).contains(&x) {
                self.hub.picking = Some(y >= 90);
                self.feedback = Default::default();
                self.hub.offset = 0;
                self.redraw(s, f);
                return false;
            }
            if press {
                let target = if (129..170).contains(&y) {
                    Some(String::new())
                } else if (198..386).contains(&y) {
                    data.info
                        .channels
                        .get(self.hub.offset + ((y - 198) / 47) as usize)
                        .map(|c| c.id.clone())
                } else {
                    None
                };
                if let Some(id) = target {
                    if (80..125).contains(&x) {
                        if id.is_empty() {
                            tools::action(5);
                        } else {
                            feed.command(media::Command::Mixer(id, None));
                        }
                    } else if (232..377).contains(&x) {
                        self.hub.mixer_drag = Some(id);
                        SetCapture(h);
                    }
                }
            }
            if let Some(id) = &self.hub.mixer_drag {
                let value = ((x - 239) * 100 / 130).clamp(0, 100) as u32;
                if id.is_empty() {
                    feed.volume(value);
                } else {
                    feed.command(media::Command::Mixer(id.clone(), Some(value)));
                }
            }
            return false;
        }
        if press && (82..426).contains(&x) {
            match tab {
                HOME if (157..305).contains(&y) => {
                    let row = (y - 157) / 76;
                    let col = (x - 82) / 176;
                    if (y - 157) % 76 < 68 && (x - 82) % 176 < 168 {
                        self.navigate(
                            s,
                            f,
                            [NETWORK, BLUETOOTH, MIXER, ACTIVITY][(row * 2 + col) as usize],
                        );
                    }
                }
                HOME if (310..368).contains(&y) => self.navigate(s, f, PLAYER),
                HOME if (383..420).contains(&y) => {
                    if x < 254 {
                        self.navigate(s, f, START)
                    } else {
                        self.settings(s, f)
                    }
                }
                DISPLAY if (239..275).contains(&y) || (294..330).contains(&y) => {
                    if y < 280 {
                        s.height =
                            (s.height as i32 + if x < 254 { -2 } else { 2 }).clamp(26, 96) as u32;
                    } else {
                        s.top = x < 254;
                    }
                    self.failed = s.save().is_err();
                    self.present(s, f, false, true);
                    return true;
                }
                DISPLAY if (130..380).contains(&x) && (382..418).contains(&y) => tools::action(3),
                NETWORK | BLUETOOTH if (382..418).contains(&y) => {
                    if x < 218 {
                        if let Some(source) = feed {
                            source.command(media::Command::Refresh);
                        }
                        self.present(s, f, false, true);
                    } else if x >= 228 {
                        tools::action(if tab == NETWORK { 0 } else { 1 });
                    }
                }
                ACTIVITY if (147..361).contains(&x) && (378..414).contains(&y) => {
                    self.navigate(s, f, MIXER)
                }
                _ => {}
            }
            return false;
        }
        TranslateMessage(msg);
        DispatchMessageW(msg);
        false
    }
    pub unsafe fn event(
        &mut self,
        msg: &MSG,
        s: &mut Settings,
        f: &Fonts,
        feed: Option<&media::Feed>,
    ) -> bool {
        let h = self.hwnd;
        let mut pt = msg.pt;
        ScreenToClient(h, &mut pt);
        let x = (pt.x as f32 / self.scale).round() as i32;
        let y = (pt.y as f32 / self.scale).round() as i32;
        if msg.message == WM_LBUTTONDOWN && s.animate {
            self.feedback.tap = self
                .target(s, x, y)
                .map(|rect| (rect, std::time::Instant::now()));
        }
        if self.page == 5 {
            return self.hub_event(msg, s, f, feed, x, y);
        }
        let mut changed = false;
        match msg.message {
            WM_KEYDOWN if msg.wParam == VK_ESCAPE as usize => {
                self.dismiss(s);
            }
            WM_LBUTTONDOWN => {
                if let Some(anim) = self.opening.take()
                    && let Some(img) = self.current.as_ref()
                {
                    display(h, &anim.layout, img);
                }
                if y < 50 {
                    let button = caption_button(x, y);
                    if button == Some(2) {
                        self.dismiss(s);
                    } else if button == Some(0) {
                        ShowWindow(h, SW_MINIMIZE);
                    } else if button == Some(1) {
                        self.zoomed = !self.zoomed;
                        let r = screens::info().unwrap_or_default().rcWork;
                        self.scale = if self.zoomed {
                            ((r.right - r.left - 32) as f32 / W as f32)
                                .min((r.bottom - r.top - 32) as f32 / H as f32)
                        } else {
                            self.normal
                        };
                        SetWindowPos(
                            h,
                            null_mut(),
                            (r.right + r.left - (W as f32 * self.scale) as i32) / 2,
                            (r.bottom + r.top - (H as f32 * self.scale) as i32) / 2,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER,
                        );
                        self.redraw(s, f);
                    } else {
                        let screen =
                            ((msg.pt.y as u32 & 0xffff) << 16) | (msg.pt.x as u32 & 0xffff);
                        SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, screen as isize);
                    }
                } else if x < 194 {
                    if (123..123 + SIDE * PAGES.len() as i32).contains(&y) {
                        let page = ((y - 123) / SIDE) as usize;
                        if self.page != page {
                            self.page = page;
                            if page == 5 {
                                self.left_anchor = false;
                                self.hub.select(PLAYER);
                            }
                            self.present(s, f, false, true);
                        }
                    }
                    if (self.page < 3 || self.page == GLASS)
                        && (115..180).contains(&x)
                        && (406..478).contains(&y)
                    {
                        use windows_sys::Win32::UI::Controls::Dialogs::*;
                        let c = if y < 442 {
                            &mut s.style.accent
                        } else {
                            &mut s.tint
                        };
                        let mut colors = [0u32; 16];
                        let mut dlg: CHOOSECOLORW = zeroed();
                        dlg.lStructSize = size_of::<CHOOSECOLORW>() as u32;
                        dlg.hwndOwner = h;
                        dlg.lpCustColors = colors.as_mut_ptr();
                        dlg.rgbResult = u32::from_le_bytes([c[0], c[1], c[2], 0]);
                        dlg.Flags = CC_FULLOPEN | CC_RGBINIT;
                        if ChooseColorW(&mut dlg) != 0 {
                            c.copy_from_slice(&dlg.rgbResult.to_le_bytes()[..3]);
                            changed = true;
                        }
                    }
                    if y >= 482 {
                        screens::quit();
                    }
                } else if self.page == 4 {
                    if (80..470).contains(&y) {
                        let row = ((y - 80) / 26) as usize;
                        let i = s.style.order[row];
                        let zone = &mut s.style.zones[i];
                        changed = true;
                        match x {
                            358..=567 => *zone = ((x - 358) / 70) as u8,
                            580..=612 if row > 0 => s.style.order.swap(row, row - 1),
                            613..=645 if row + 1 < style::N => s.style.order.swap(row, row + 1),
                            653..=704 => *zone = if *zone == 3 { 2 } else { 3 },
                            _ => changed = false,
                        }
                        s.style.custom |= changed;
                    } else if y >= 490 && x >= 610 {
                        self.dismiss(s);
                    } else if y >= 490 && (210..360).contains(&x) {
                        let def = style::Style::default();
                        s.style.order = def.order;
                        s.style.zones = def.zones;
                        s.style.custom = false;
                        s.sync_sections();
                        changed = true;
                    }
                } else if self.page == 3 {
                    if (216..708).contains(&x)
                        && (54..516).contains(&y)
                        && (x - 216) % 123 < 115
                        && (y - 54) % 77 < 69
                    {
                        let id = (((y - 54) / 77) * 4 + (x - 216) / 123) as usize;
                        if !matches!(id,4..=6|8..=10) {
                            ShowWindow(h, SW_HIDE);
                        }
                        tools::action(id);
                    }
                } else if y >= 493 && x >= 610 {
                    self.dismiss(s);
                } else if y >= 493 && x >= 520 && self.page == FILES {
                    // Only Files goes back to its defaults from its own page.
                    self.change_files(s, f, crate::files::custom::Set::Reset);
                } else if self.page == FILES {
                    match files_page::hit(&self.files, self.files_tab, x, y) {
                        Some(files_page::Hit::Tab(tab)) if tab != self.files_tab => {
                            self.files_tab = tab;
                            self.present(s, f, false, true);
                        }
                        Some(files_page::Hit::Set(set)) => self.change_files(s, f, set),
                        _ => {}
                    }
                } else if y >= 493 && x >= 520 {
                    *s = Settings {
                        windows_pins_imported: s.windows_pins_imported,
                        pins: s.pins.clone(),
                        launchers: s.launchers.clone(),
                        replace: s.replace,
                        ..Settings::default()
                    };
                    changed = true;
                } else if self.page == BEHAVIOR {
                    changed = click_behavior(s, x, y);
                } else if let Some(i) = SLIDERS
                    .iter()
                    .enumerate()
                    .position(|(i, row)| page_of(i) == self.page && (row.0 - y).abs() <= 16)
                    && (389..635).contains(&x)
                    && enabled(s, i)
                {
                    self.drag = Some(i);
                    SetCapture(h);
                    slide(s, i, x);
                    changed = true;
                } else if (185..485).contains(&y) && (390..690).contains(&x) {
                    let row = (y - 184) / 43;
                    changed = true;
                    match (self.page, row) {
                        (0, 0) => s.select_style(((x - 392) / 98).clamp(0, 2) as usize),
                        (0, 3) => s.top = x < 539,
                        (0, 4) if x >= 640 => s.group = !s.group,
                        (0, 5) if x >= 640 => s.replace = !s.replace,
                        (0, 6) | (2, 1) if x >= 640 => s.magnify = !s.magnify,
                        (1, 0) => s.radius = [0, 23, 50][((x - 392) / 98).clamp(0, 2) as usize],
                        (1, 1) => s.tint = COLORS[((x - 392) / 49).clamp(0, 5) as usize],
                        (GLASS, 0) if x >= 640 => s.set_glass(!s.glass_enabled()),
                        (2, 0) if x >= 640 => s.animate = !s.animate,
                        (2, 5) if x >= 640 => {
                            let style = if s.rose {
                                &mut s.style
                            } else {
                                &mut s.alternate.style
                            };
                            style.app_icons = !style.app_icons;
                        }
                        (2, 6) if x >= 640 => s.style.meter = !s.style.meter,
                        _ => changed = false,
                    }
                }
            }
            WM_MOUSEMOVE if self.drag.is_some() => {
                let old = values(s);
                slide(s, self.drag.unwrap(), x);
                changed = old != values(s);
            }
            WM_LBUTTONUP => {
                self.drag = None;
                ReleaseCapture();
            }
            _ => {
                TranslateMessage(msg);
                DispatchMessageW(msg);
            }
        }
        if GetCapture() != h {
            self.drag = None;
        }
        if changed {
            s.sync_sections();
        }
        self.dirty |= changed;
        let commit = self.dirty && self.drag.is_none();
        if commit {
            self.failed = s.save().is_err();
            self.dirty = false;
        }
        if changed || commit {
            self.present(s, f, false, changed && self.drag.is_none());
        }
        changed
    }
}
#[cfg(test)]
mod tests {

    use super::*;
    #[test]
    fn the_clear_to_tinted_slider_reads_back() {
        let mut s = Settings::default();
        for (x, value) in [(402, 0), (511, 50), (620, 100)] {
            slide(&mut s, 11, x);
            assert!(tinted(&s).abs_diff(value) <= 1);
        }
        assert_eq!(s.diffusion, 100);
        assert!(!s.style.custom);
    }
    #[test]
    fn behavior_switches_change_only_their_own_setting() {
        let saved = |s: &Settings| serde_json::to_value(s).unwrap();
        for (row, &(name, switch)) in BEHAVIORS.iter().enumerate() {
            let y = behavior_centre(row);
            let mut s = Settings::default();
            let before = saved(&s);
            assert!(!click_behavior(&mut s, 600, y), "{name}");
            assert!(click_behavior(&mut s, 665, y), "{name}");
            let after = saved(&s);
            let changed = before
                .as_object()
                .unwrap()
                .iter()
                .filter(|(key, value)| after[key.as_str()] != **value)
                .count();
            assert_eq!(changed, 1, "{name}");
            let mut expected = Settings::default();
            *switch(&mut expected) = !*switch(&mut expected);
            assert_eq!(after, saved(&expected), "{name}");
        }
        assert_eq!(behavior_row(FIRST - 1), None);
        assert_eq!(behavior_row(FIRST + ROW * BEHAVIORS.len() as i32), None);
    }
    #[test]
    fn inapplicable_behavior_switches_ignore_clicks() {
        let mut s = Settings {
            multiple_displays: false,
            ..Settings::default()
        };
        s.select_style(2);
        s.auto_hide = true;
        for row in [4, 7, 10] {
            assert!(!click_behavior(&mut s, 665, behavior_centre(row)));
        }
        assert!(!s.align_left && s.local_windows && !s.overlay);
        s.replace = false;
        assert!(!click_behavior(&mut s, 665, behavior_centre(12)));
        assert!(s.win_key);
    }
    #[test]
    fn hover_targets_follow_the_sidebar_and_swatches() {
        let s = Settings::default();
        let mut p = Preferences::default();
        for row in 0..PAGES.len() as i32 {
            let y = 123 + SIDE / 2 + SIDE * row;
            let expected = [17, 123 + SIDE * row, 167, SIDE - 1];
            assert_eq!(p.target(&s, 100, y), Some(expected));
        }
        // The pages end above the accent and tint swatches.
        assert!(123 + SIDE * PAGES.len() as i32 <= 406);
        assert_eq!(p.target(&s, 145, 424), Some([115, 406, 65, 35]));
        assert_eq!(p.target(&s, 145, 460), Some([115, 442, 65, 35]));
        p.page = BEHAVIOR;
        assert_eq!(p.target(&s, 665, 75), Some([640, FIRST, 50, ROW]));
        assert_eq!(p.target(&s, 400, 75), None);
    }
    #[test]
    fn slide_has_exact_endpoints() {
        let mut a = Image::blank(452, 452);
        let mut b = a.clone();
        let mut result = a.clone();
        a.panel(100, 50, 253, 201, 23., [255, 50, 0], 1., false);
        b.panel(20, 66, 253, 201, 23., [0, 50, 255], 1., false);
        for dir in [-1, 1] {
            slide_frame(&a, &b, &mut result, 0., dir, 1.);
            assert_eq!(result.data, a.data);
            slide_frame(&a, &b, &mut result, 1., dir, 1.);
            assert_eq!(result.data, b.data);
        }
    }
    #[test]
    fn sliders_clamp_and_round_trip() {
        let mut s = Settings::default();
        for (i, &(_, _, lo, hi)) in SLIDERS.iter().enumerate() {
            slide(&mut s, i, -30);
            assert_eq!(values(&s)[i], lo);
            slide(&mut s, i, 800);
            assert_eq!(values(&s)[i], hi);
            slide(&mut s, i, 511);
            assert_eq!(values(&s)[i], (lo + hi).div_ceil(2));
        }
    }
}

// How long the mixer's scrolling list is, and how much of it shows.
fn mixer_list(hub: &hub::Hub, info: &media::Info) -> (usize, usize) {
    match hub.picking {
        Some(true) => (info.inputs.len(), DEVICES),
        Some(false) => (info.outputs.len(), DEVICES),
        None => (info.channels.len(), APPS),
    }
}

// The text on the clipboard, for pasting into Start's search box.
unsafe fn clipboard_read(owner: HWND) -> Option<String> {
    use windows_sys::Win32::System::{DataExchange::*, Memory::*};
    const UNICODE: u32 = 13;
    if !crate::history::open(owner) {
        return None;
    }
    let mut out = None;
    let handle = GetClipboardData(UNICODE);
    if !handle.is_null() {
        let data = GlobalLock(handle).cast::<u16>();
        if !data.is_null() {
            let most = GlobalSize(handle) / 2;
            let units = std::slice::from_raw_parts(data, most.min(4096));
            let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            out = Some(String::from_utf16_lossy(&units[..end]));
            GlobalUnlock(handle);
        }
    }
    CloseClipboard();
    out
}

// Copying nothing leaves the clipboard as it was.
unsafe fn clipboard_write(owner: HWND, text: &str) {
    use windows_sys::Win32::System::{DataExchange::*, Memory::*};
    const UNICODE: u32 = 13;
    if text.is_empty() || !crate::history::open(owner) {
        return;
    }
    let units = wide(text);
    let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2);
    if !memory.is_null() {
        let data = GlobalLock(memory);
        if !data.is_null() {
            std::ptr::copy_nonoverlapping(units.as_ptr(), data.cast(), units.len());
            GlobalUnlock(memory);
            EmptyClipboard();
            if SetClipboardData(UNICODE, memory).is_null() {
                GlobalFree(memory);
            }
        } else {
            GlobalFree(memory);
        }
    }
    CloseClipboard();
}
