use super::*;
use ab_glyph::{Font, FontArc, ScaleFont, point};
pub struct Fonts(FontArc, FontArc);
impl Fonts {
    pub fn load() -> Self {
        let read = |name: &str| {
            FontArc::try_from_vec(
                fs::read(
                    PathBuf::from(std::env::var_os("WINDIR").unwrap())
                        .join("Fonts")
                        .join(name),
                )
                .unwrap(),
            )
            .unwrap()
        };
        Self(
            read("seguisb.ttf"),
            if PathBuf::from(std::env::var_os("WINDIR").unwrap())
                .join("Fonts/SegoeIcons.ttf")
                .is_file()
            {
                read("SegoeIcons.ttf")
            } else {
                read("segmdl2.ttf")
            },
        )
    }
}
pub mod calendar_panel;
mod hub;
pub mod light;
pub mod liquid;
pub mod list_panel;
pub mod menu;
mod popup;
pub mod preferences;
mod rose;
pub mod tooltip;
pub mod tray_panel;
pub mod volume_popup;
// A dark accent vanishes into a dark panel, or under dark text on an accent
// fill, so lift it while keeping its hue.
pub(crate) fn readable(c: [u8; 3]) -> [u8; 3] {
    let luma = |c: [u8; 3]| c[0] as u32 * 21 + c[1] as u32 * 72 + c[2] as u32 * 7;
    let mut c = c;
    while luma(c) < 15_000 {
        c = c.map(|v| v + (255 - v).div_ceil(6));
    }
    c
}
#[derive(Clone)]
pub struct Image {
    pub data: Vec<u8>,
    w: i32,
    h: i32,
}
impl Image {
    #[allow(clippy::too_many_arguments)]
    pub fn indicators(
        &mut self,
        s: &Settings,
        l: &Layout,
        m: &motion::Motion,
        apps: &[App],
        feed: &status::Feed,
        f: &Fonts,
        keyboard: bool,
        inset: i32,
    ) {
        let h = l.h;
        let edge = if s.top { 0 } else { l.headroom(s) };
        for (i, &(item, x, w)) in l.buttons.iter().enumerate() {
            if keyboard && m.feedback(i).0 > 0.5 {
                self.highlight(
                    [x + 1, edge + 1, w - 2, h - 2],
                    h as f32 * 0.42,
                    [255; 3],
                    1.,
                    0.,
                    0.,
                    true,
                );
            }
            let Window(index) = item else {
                continue;
            };
            if !s.badges && !s.progress {
                continue;
            }
            let value = feed.for_app(&apps[index]);
            let z = h.min(w);
            let cx = x + w / 2 + (m.shift(i) * h as f32) as i32;
            if s.progress
                && let Some(v) = value.progress
            {
                let width = (z * 4 / 5).max(5);
                let height = (h / 11).max(3);
                let from_edge = if inset > 0 { inset + 1 } else { 2 };
                let y = if s.top {
                    edge + from_edge
                } else {
                    edge + h - height - from_edge
                };
                let start = cx - width / 2;
                self.panel(start, y, width, height, 1.5, [9, 15, 28], 0.97, false);
                self.panel(
                    start,
                    y,
                    (width * v as i32 / 100).max(2),
                    height,
                    1.,
                    [88, 236, 164],
                    1.,
                    false,
                );
            }
            if s.badges && (value.unread > 0 || value.attention) {
                let d = if value.unread > 0 {
                    (z * 46 / 100).max(13)
                } else {
                    (z / 4).max(7)
                };
                let width = if value.unread > 99 {
                    d * 16 / 10
                } else if value.unread > 9 {
                    d * 13 / 10
                } else {
                    d
                };
                let left = cx + w / 2 - width - 1;
                let top = edge
                    + if s.top && s.progress && value.progress.is_some() {
                        (h / 11).max(3) + 3
                    } else {
                        1
                    };
                self.panel(
                    left - 1,
                    top - 1,
                    width + 2,
                    d + 2,
                    d as f32 / 2. + 1.,
                    [30, 22, 32],
                    1.,
                    false,
                );
                self.panel(left, top, width, d, d as f32 / 2., [205, 38, 73], 1., false);
                if value.unread > 0 {
                    let text = if value.unread > 99 {
                        "99+".into()
                    } else {
                        value.unread.to_string()
                    };
                    self.ink(
                        &f.0,
                        &text,
                        left + width / 2,
                        top + d / 2,
                        d as f32 * 0.82,
                        1.,
                        [255; 3],
                    );
                }
            }
        }
    }
    fn reflect(&mut self, edge: i32, h: i32, motion: &motion::Motion) {
        let w = self.w;
        let z = h as f32;
        if motion.gleam > 0. {
            let focus = motion.focus;
            for x in ((focus - 2.5 * z) as i32).max(0)..((focus + 2.5 * z) as i32).min(w) {
                let t = (x as f32 - focus) / z;
                let weight = motion.gleam * (-1.6 * t * t).exp();
                for j in 0..h {
                    let y = edge + j;
                    let coverage = self.data[((y * w + x) * 4 + 3) as usize] as f32 / 255.;
                    if coverage == 0. {
                        continue;
                    }
                    let dy = (j as f32 + 0.5) / z - motion.focus_y;
                    let near = (-3.8 * dy * dy).exp();
                    let outline = j == 0
                        || j == h - 1
                        || x == 0
                        || x == w - 1
                        || [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                            .iter()
                            .any(|&(u, v)| self.data[((v * w + u) * 4 + 3) as usize] < 48);
                    let intensity = 0.11 * near + if outline { 0.19 + 0.43 * near } else { 0. };
                    self.pixel(x, y, [255; 3], weight * intensity * coverage.sqrt());
                }
            }
        }
    }

    pub(crate) fn pixel(&mut self, x: i32, y: i32, rgb: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = ((y * self.w + x) * 4) as usize;
        for (dst, src) in self.data[i..i + 4]
            .iter_mut()
            .zip([rgb[2], rgb[1], rgb[0], 255])
        {
            *dst = (*dst as f32 * (1. - a) + src as f32 * a + 0.5) as u8;
        }
    }
    // A soft fill with a single-pixel contour. Release expands the contour
    // back to the control bounds without resizing its hit target.
    fn highlight(
        &mut self,
        bounds: [i32; 4],
        radius: f32,
        accent: [u8; 3],
        hover: f32,
        press: f32,
        pulse: f32,
        // Keyboard focus needs a contour; the pointer only warms the glass.
        outline: bool,
    ) {
        let [x, y, w, h] = bounds;
        let press = press.max(0.);
        if hover + press + pulse <= 0. || w <= 0 || h <= 0 {
            return;
        }
        let tint = accent.map(|c| (c as u16 * 3 / 5 + 102) as u8);
        let half = w.min(h) as f32 * 0.5;
        let r = radius.min(half);
        let inset = half * 0.16 * (0.6 * press + 0.4 * pulse.powi(2));
        for j in 0..h {
            for i in 0..w {
                let dx = r - (i.min(w - 1 - i) as f32 + 0.5);
                let dy = r - (j.min(h - 1 - j) as f32 + 0.5);
                let d = r
                    - dx.max(dy).min(0.)
                    - (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt()
                    - inset;
                if d < -0.5 {
                    continue;
                }
                let edge = if outline { (1.5 - d).clamp(0., 1.) } else { 0. };
                let alpha = (0.22 * hover
                    + 0.2 * press
                    + 0.1 * pulse
                    + edge * (0.32 * hover + 0.42 * pulse))
                    .min(0.95);
                self.pixel(x + i, y + j, tint, alpha * (d + 0.5).min(1.));
            }
        }
    }
    // The lit border that sets a card or a sidebar apart, glass or solid.
    pub(crate) fn lit_edge(&mut self, [x, y, w, h]: [i32; 4], r: f32) {
        let (hw, hh) = (w as f32 / 2., h as f32 / 2.);
        for j in 0..h {
            for i in 0..w {
                // Nothing is lit this far in, and cards can be most of a window.
                if i > 24 && i < w - 24 && j > 24 && j < h - 24 {
                    continue;
                }
                let (d, nx, ny) = liquid::edge(
                    i as f32 + 0.5 - hw,
                    j as f32 + 0.5 - hh,
                    hw,
                    hh,
                    r.min(hw).min(hh),
                );
                let frame = (1.2 - d).clamp(0., 1.) * 0.14;
                let light = frame + liquid::rim(nx, ny, d, 1.3);
                if d > -0.5 && light > 0. {
                    self.pixel(x + i, y + j, [255; 3], light.min(1.) * (d + 0.5).min(1.));
                }
            }
        }
    }
    // Cuts the four corners round, leaving what is outside them see-through.
    pub(crate) fn round_corners(&mut self, r: i32) {
        // A window is drawn once before it has a size.
        let (w, h) = (self.w, self.data.len() as i32 / 4 / self.w.max(1));
        let r = r.min(w / 2).min(h / 2);
        for j in 0..r {
            for i in 0..r {
                let (dx, dy) = ((r - i) as f32 - 0.5, (r - j) as f32 - 0.5);
                let cover = (r as f32 - dx.hypot(dy) + 0.5).clamp(0., 1.);
                for (x, y) in [
                    (i, j),
                    (w - 1 - i, j),
                    (i, h - 1 - j),
                    (w - 1 - i, h - 1 - j),
                ] {
                    let at = ((y * w + x) * 4) as usize;
                    for v in &mut self.data[at..at + 4] {
                        *v = (*v as f32 * cover) as u8;
                    }
                }
            }
        }
    }
    pub(crate) fn panel(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: f32,
        c: [u8; 3],
        alpha: f32,
        glass: bool,
    ) {
        if glass && liquid::panel(self, x, y, w, h, r, c) {
            return;
        }
        for j in 0..h {
            for i in 0..w {
                let dx = (i as f32 + 0.5 - w as f32 / 2.).abs() - w as f32 / 2. + r;
                let dy = (j as f32 + 0.5 - h as f32 / 2.).abs() - h as f32 / 2. + r;
                let d = r - dx.max(dy).min(0.) - (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt();
                let coverage = (d + 0.5).clamp(0., 1.);
                if coverage == 0. {
                    continue;
                }
                self.pixel(x + i, y + j, c, alpha * coverage);
                if glass {
                    let (hw, hh) = (w as f32 / 2., h as f32 / 2.);
                    let (_, nx, ny) = liquid::edge(
                        i as f32 + 0.5 - hw,
                        j as f32 + 0.5 - hh,
                        hw,
                        hh,
                        r.min(hw).min(hh),
                    );
                    let v = (j as f32 + 0.5) / h as f32;
                    let frame = (1.2 - d).clamp(0., 1.) * 0.07;
                    let light = 0.03 * (1. - v).powi(4) + frame + liquid::rim(nx, ny, d, 1.);
                    self.pixel(x + i, y + j, [255; 3], light.min(1.) * coverage);
                }
            }
        }
    }
    fn battery(
        &mut self,
        s: &Settings,
        fonts: &Fonts,
        cx: i32,
        cy: i32,
        w: i32,
        h: i32,
        fg: [u8; 3],
    ) {
        let Some(power) = s.battery else {
            return;
        };
        let z = (h as f32 * if s.rose { 0.52 } else { 0.33 }).min(w as f32 / 4.15);
        let color = if power.plugged {
            [106, 230, 151]
        } else if power.percent <= 20 {
            [255, 139, 112]
        } else {
            fg
        };
        let size = (z * 1.04).round() as i32;
        let x = cx - (z * 1.65) as i32;
        let y = cy - size / 3;
        self.panel(x, y, size, size * 2 / 3, z * 0.15, fg, 0.42, false);
        self.panel(
            x + size + 1,
            cy - size / 7,
            2,
            (size * 2 / 7).max(1),
            1.,
            fg,
            0.8,
            false,
        );
        let fill = (size - 4) * power.percent as i32 / 100;
        if fill > 0 {
            self.panel(x + 2, y + 2, fill, size * 2 / 3 - 4, 1., color, 1., false);
        }
        self.ink(
            &fonts.0,
            &format!("{}%", power.percent),
            cx + (z * 0.74) as i32,
            cy,
            z,
            1.,
            fg,
        );
    }
    fn text(&mut self, font: &FontArc, t: &str, x: i32, y: i32, size: f32, alpha: f32) {
        self.ink(
            font,
            t,
            x,
            y + (size / 16.).max(1.) as i32,
            size,
            alpha * 0.68,
            [0; 3],
        );
        self.ink(font, t, x, y, size, alpha, [251, 254, 255]);
    }
    fn ink(
        &mut self,
        font: &FontArc,
        t: &str,
        x: i32,
        y: i32,
        size: f32,
        alpha: f32,
        color: [u8; 3],
    ) {
        let f = font.as_scaled(size);
        let width: f32 = t.chars().map(|c| f.h_advance(f.glyph_id(c))).sum();
        let mut pos = x as f32 - width / 2.;
        for c in t.chars() {
            let mut g = f.scaled_glyph(c);
            g.position = point(pos, (y as f32 + (f.ascent() + f.descent()) / 2.).round());
            pos += f.h_advance(g.id);
            if let Some(o) = f.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|i, j, v| {
                    self.pixel(
                        i as i32 + b.min.x as i32,
                        j as i32 + b.min.y as i32,
                        color,
                        alpha * v,
                    )
                });
            }
        }
    }
    // One symbol from Windows' icon font, centred on a point.
    pub(crate) fn icon_glyph(
        &mut self,
        fonts: &Fonts,
        symbol: char,
        x: i32,
        y: i32,
        size: f32,
        color: [u8; 3],
    ) {
        self.ink(&fonts.1, &symbol.to_string(), x, y, size, 1., color);
    }
    pub fn save(mut self, path: &str) {
        for p in self.data.chunks_exact_mut(4) {
            p.swap(0, 2);
            let a = p[3] as u32;
            if a > 0 {
                for c in &mut p[..3] {
                    *c = (*c as u32 * 255 / a).min(255) as u8
                }
            }
        }
        let mut enc = png::Encoder::new(
            fs::File::create(path).unwrap(),
            self.w as u32,
            self.h as u32,
        );
        enc.set_color(png::ColorType::Rgba);
        enc.write_header()
            .unwrap()
            .write_image_data(&self.data)
            .unwrap();
    }
}
#[derive(Default)]
pub struct Renderer {
    pub base: Option<Image>,
    pub usage: (u32, u32),
    pub media: media::Data,
    pub colors: Vec<[u8; 3]>,
    pub backdrop: Option<std::sync::Arc<liquid::Backdrop>>,
    icons: Vec<Option<Image>>,
    rose_icons: Vec<Option<rose::AppIcon>>,
}
impl Image {
    pub(crate) fn blank(w: i32, h: i32) -> Self {
        Self {
            w,
            h,
            data: vec![0; (w * h * 4) as usize],
        }
    }
    // Bilinear sampling in premultiplied BGRA prevents black edges during zoom.
    pub(crate) fn blit(&mut self, src: &Image, x: i32, y: i32, w: i32, h: i32) {
        self.sample(src, x as f32, y as f32, w as f32, h as f32);
    }
    fn sample(&mut self, src: &Image, x: f32, y: f32, w: f32, h: f32) {
        let coord = |i: f32, n: f32, extent: i32| {
            ((i + 0.5) * extent as f32 / n - 0.5).clamp(0., (extent - 1) as f32)
        };
        for j in (y.floor() as i32).max(0)..((y + h).ceil() as i32).min(self.h) {
            let v = coord(j as f32 - y, h, src.h);
            let dv = v.fract();
            for i in (x.floor() as i32).max(0)..((x + w).ceil() as i32).min(self.w) {
                let u = coord(i as f32 - x, w, src.w);
                let du = u.fract();
                let a = ((v as i32 * src.w + u as i32) * 4) as usize;
                let b = a + if u as i32 + 1 < src.w { 4 } else { 0 };
                let row = if v as i32 + 1 < src.h {
                    src.w as usize * 4
                } else {
                    0
                };
                let sample = |k: usize| {
                    let mix = |p: usize, q: usize| {
                        src.data[p + k] as f32 * (1. - du) + src.data[q + k] as f32 * du
                    };
                    mix(a, b) * (1. - dv) + mix(a + row, b + row) * dv
                };
                let idx = ((j * self.w + i) * 4) as usize;
                let remain = 1. - sample(3) / 255.;
                for k in 0..4 {
                    self.data[idx + k] =
                        (sample(k) + self.data[idx + k] as f32 * remain + 0.5) as u8;
                }
            }
        }
    }
}
impl Renderer {
    // How far live glass sits inside the bar, so marks and hover can follow it.
    pub fn inset(&self, s: &Settings, height: i32) -> i32 {
        if self.backdrop.is_none() {
            return 0;
        }
        let square = s.full && !s.rose;
        let radius = if square {
            0.
        } else {
            height as f32 * s.radius as f32 / 100.
        };
        liquid::inset(height, radius)
    }
    pub fn draw(
        &mut self,
        l: &Layout,
        s: &Settings,
        apps: &[App],
        motion: &motion::Motion,
        active: HWND,
        time: SYSTEMTIME,
        fonts: &Fonts,
    ) -> Image {
        if s.rose {
            return self.rose(l, s, apps, active, time, fonts, motion);
        }
        let (w, h) = (l.w, l.h);
        let z = h as f32;
        let extra = l.headroom(s);
        let edge = if s.top { 0 } else { extra };
        let inset = self.inset(s, h);
        if self
            .base
            .as_ref()
            .is_some_and(|im| im.w != w || im.h != h + extra)
        {
            self.base = None
        }
        let mut img = self
            .base
            .get_or_insert_with(|| {
                let mut bg = Image::blank(w, h + extra);
                let radius = if s.full {
                    0.
                } else {
                    z * s.radius as f32 / 100.
                };
                if let Some(backdrop) = &self.backdrop {
                    liquid::lens(&mut bg, backdrop, s, 0, edge, w, h, radius);
                } else if s.glass_enabled() {
                    light::Glass::new(s, &self.colors, h, w).lens(&mut bg, 0, edge, w, h, radius);
                } else {
                    bg.panel(0, edge, w, h, radius, s.tint, 1., false);
                }
                bg
            })
            .clone();
        if s.glass_enabled() {
            img.reflect(edge, h, motion);
        }
        self.icons.resize_with(l.buttons.len(), || None);
        for (i, &(id, left, bw)) in l.buttons.iter().enumerate() {
            let x = (left + bw / 2) as f32;
            let (hover, press, activity) = motion.feedback(i);
            img.highlight(
                [left + 2, edge + h / 10, bw - 4, h * 8 / 10],
                z * 0.28,
                readable(s.style.accent),
                hover,
                press,
                motion.pulse(i),
                false,
            );
            if id == Stats {
                let (cpu, ram) = self.usage;
                for (offset, name, num) in [(0.36, "CPU", cpu), (0.65, "RAM", ram)] {
                    img.text(
                        &fonts.0,
                        &format!("{name}  {num}%"),
                        x as i32,
                        edge + (offset * z) as i32,
                        z * 0.30,
                        1.,
                    );
                }
                continue;
            }
            if id == Battery {
                img.battery(s, fonts, x as i32, edge + h / 2, bw, h, [255; 3]);
                continue;
            }
            if id == Clock {
                img.panel(left, edge + h / 5, 1, h * 3 / 5, 0., [255; 3], 0.34, false);
                img.text(
                    &fonts.0,
                    &behavior::clock(s, time),
                    x as i32,
                    edge + h * 38 / 100,
                    z * 0.35,
                    1.,
                );
                img.text(
                    &fonts.0,
                    &format!("{:02} / {:02}", time.wMonth, time.wDay),
                    x as i32,
                    edge + h * 65 / 100,
                    z * 0.27,
                    0.82,
                );
                continue;
            }
            let (scale, lift) = motion.transform(i);
            let sign = if s.top { 1. } else { -1. };
            let x = x + z * motion.shift(i);
            let compact = s.native_blur();
            let y =
                edge as f32 + z * (0.5 + sign * if compact { lift * 0.48 } else { lift + 0.035 });
            let sz = z * if compact { 0.60 } else { 0.67 } * scale * s.style.scale as f32 / 95.;
            if let Window(n) = id
                && !apps[n].hwnd.is_null()
            {
                let d = (h / 15).max(3);
                let mut from_edge = h / 11;
                if inset > 0 {
                    from_edge = from_edge.max(inset + d / 2 + 1);
                }
                let cy = if s.top {
                    edge + from_edge
                } else {
                    edge + h - from_edge
                };
                let length = d + (activity * z * 0.17).round() as i32;
                img.panel(
                    x.round() as i32 - length / 2,
                    cy - d / 2,
                    length,
                    d,
                    d as f32 / 2.,
                    readable(s.style.accent),
                    0.62 + 0.38 * activity,
                    false,
                );
            }
            let src = self.icons[i].get_or_insert_with(|| {
                filtered(
                    (|| {
                        if let Window(n) = id {
                            if apps[n].explorer() {
                                return tile(Explorer, fonts);
                            }
                            let size = if h <= 96 { 128 } else { 256 };
                            let mut pixels = Image::blank(size + 4, size + 4);
                            if unsafe { icon(&mut pixels, &apps[n], 2, 2, size) } {
                                return pixels;
                            }
                        }
                        tile(id, fonts)
                    })(),
                    h,
                )
            });
            img.sample(src, x - sz / 2., y - sz / 2., sz, sz);
            if let Window(n) = id
                && !apps[n].others.is_empty()
            {
                let count = apps[n].others.len() + 1;
                let d = (z * 0.26).round().max(14.) as i32;
                let cx = (x + sz * 0.36).round() as i32;
                let cy = (y - sz * 0.33).round().max(d as f32 / 2.) as i32;
                let width = if count < 10 { d } else { d * 3 / 2 };
                img.panel(
                    cx - width / 2,
                    cy - d / 2,
                    width,
                    d,
                    d as f32 / 2.,
                    [245, 55, 66],
                    1.,
                    false,
                );
                img.text(&fonts.0, &count.to_string(), cx, cy, d as f32 * 0.89, 1.);
            }
        }
        img
    }
}
// Prefilter premultiplied pixels so a one-pixel detail does not blink as it crosses a pixel boundary.
fn filtered(mut src: Image, h: i32) -> Image {
    while src.w > h * 6 / 5 && src.w >= 4 {
        let mut out = Image::blank(src.w / 2, src.h / 2);
        for y in 0..out.h {
            for x in 0..out.w {
                let i = ((y * src.w + x) * 8) as usize;
                let row = (src.w * 4) as usize;
                for k in 0..4 {
                    let sum = [0, 4, row, row + 4]
                        .iter()
                        .map(|offset| src.data[i + k + offset] as u32)
                        .sum::<u32>();
                    out.data[((y * out.w + x) * 4) as usize + k] = ((sum + 2) / 4) as u8;
                }
            }
        }
        src = out;
    }
    src
}
fn tile(id: Item, fonts: &Fonts) -> Image {
    let mut im = Image::blank(128, 128);
    if id == Explorer {
        let path =
            PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("explorer.exe");
        let file = App {
            path: path.to_string_lossy().into_owned(),
            hwnd: null_mut(),
            title: String::new(),
            others: vec![],
        };
        if unsafe { icon(&mut im, &file, 4, 4, 120) } {
            return im;
        }
    }
    if id == Start {
        for i in 0..4 {
            im.panel(
                14 + i % 2 * 54,
                14 + i / 2 * 54,
                48,
                48,
                5.,
                [255; 3],
                1.,
                false,
            )
        }
        return im;
    }
    let glyph = match id {
        Music => "\u{e8d6}",
        Sound => "\u{e767}",
        Network => "\u{e701}",
        Clipboard => "\u{e77f}",
        Search => "\u{e721}",
        Explorer => "\u{e838}",
        Desktop => "\u{e7f4}",
        Options => "\u{e713}",
        More => "\u{e712}",
        Tasks => "\u{e7c4}",
        Controls => "\u{e9e9}",
        Tray => "\u{e70e}",
        Alerts => "\u{ea8f}",
        _ => "\u{e8a5}",
    };

    im.text(&fonts.1, glyph, 64, 64, 82., 1.);
    im
}
unsafe fn bitmap(dc: HDC, w: i32, h: i32) -> (HBITMAP, *mut u8) {
    let mut info: BITMAPINFO = zeroed();
    let b = &mut info.bmiHeader;
    b.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    b.biWidth = w;
    b.biHeight = -h;
    b.biPlanes = 1;
    b.biBitCount = 32;
    let mut ptr = null_mut();
    let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
    (bmp, ptr.cast())
}
unsafe fn icon(img: &mut Image, a: &App, x: i32, y: i32, n: i32) -> bool {
    let mut info: SHFILEINFOW = zeroed();
    let mut ico: HICON = null_mut();
    if !a.path.is_empty() && !a.path.starts_with(r"\\") {
        SHDefExtractIconW(
            wide(&a.path).as_ptr(),
            0,
            0,
            &mut info.hIcon,
            null_mut(),
            n as u32,
        );
        ico = info.hIcon;
    }
    if ico.is_null() && !a.hwnd.is_null() {
        let mut result = 0;
        SendMessageTimeoutW(
            a.hwnd,
            WM_GETICON,
            ICON_BIG as usize,
            0,
            SMTO_ABORTIFHUNG,
            15,
            &mut result,
        );
        if result == 0 {
            result = GetClassLongPtrW(a.hwnd, GCLP_HICON)
        }
        ico = result as HICON;
    }
    if ico.is_null() && !a.path.is_empty() {
        SHGetFileInfoW(
            wide(&a.path).as_ptr(),
            0,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON,
        );
        ico = info.hIcon;
    }
    if ico.is_null() {
        return false;
    }
    let ok = icon_pixels(img, ico, x, y, n);
    if !info.hIcon.is_null() {
        DestroyIcon(info.hIcon);
    }
    ok
}
// Draws a Windows icon, recovering the transparency GDI loses by drawing it
// over black and over white.
unsafe fn icon_pixels(img: &mut Image, ico: HICON, x: i32, y: i32, n: i32) -> bool {
    let dc = CreateCompatibleDC(null_mut());
    let (bmp, ptr) = bitmap(dc, n, n);
    let mut ok = false;
    if !ptr.is_null() {
        let prev = SelectObject(dc, bmp);
        let bytes = std::slice::from_raw_parts_mut(ptr, (n * n * 4) as usize);
        bytes.fill(0);
        DrawIconEx(dc, 0, 0, ico, n, n, 0, null_mut(), DI_NORMAL);
        GdiFlush();
        let black = bytes.to_vec();
        bytes.fill(255);
        DrawIconEx(dc, 0, 0, ico, n, n, 0, null_mut(), DI_NORMAL);
        GdiFlush();
        for j in 0..n {
            for i in 0..n {
                let k = ((j * n + i) * 4) as usize;
                let alpha = 255 - bytes[k].saturating_sub(black[k]);
                if alpha > 0 {
                    ok = true;
                    let c = |v: u8| (v as u32 * 255 / alpha as u32).min(255) as u8;
                    img.pixel(
                        x + i,
                        y + j,
                        [c(black[k + 2]), c(black[k + 1]), c(black[k])],
                        alpha as f32 / 255.,
                    );
                }
            }
        }
        SelectObject(dc, prev);
    }
    DeleteObject(bmp);
    DeleteDC(dc);
    ok
}
pub(crate) unsafe fn icon_image(ico: HICON, n: i32) -> Option<Image> {
    let mut image = Image::blank(n, n);
    (!ico.is_null() && icon_pixels(&mut image, ico, 0, 0, n)).then_some(image)
}
pub unsafe fn display(hwnd: HWND, l: &Layout, img: &Image) {
    display_alpha(hwnd, l, img, 255);
}
pub(super) unsafe fn display_alpha(hwnd: HWND, l: &Layout, img: &Image, alpha: u8) {
    let dc = CreateCompatibleDC(null_mut());
    let (bmp, ptr) = bitmap(dc, l.w, l.h);
    if !ptr.is_null() {
        let old = SelectObject(dc, bmp);
        ptr.copy_from_nonoverlapping(img.data.as_ptr(), img.data.len());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            &POINT { x: l.x, y: l.y },
            &SIZE { cx: l.w, cy: l.h },
            dc,
            &POINT { x: 0, y: 0 },
            0,
            &blend,
            ULW_ALPHA,
        );
        SelectObject(dc, old);
    }
    DeleteObject(bmp);
    DeleteDC(dc);
}

// Offscreen check of the bending glass over a busy synthetic desktop.
pub fn liquid_preview(fonts: &Fonts, s: &Settings, apps: &[App]) {
    let (w, row) = (1280, 48);
    let monitor = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: 1080,
    };
    // What is behind, the corner shape (None keeps the saved one), and glass.
    // The last flag hovers one button, presses another and marks apps running.
    let rows: [(u8, Option<u32>, bool, bool); 11] = [
        (0, None, false, false),
        (0, None, true, false),
        (0, Some(50), true, false),
        (1, None, true, false),
        (1, Some(50), true, false),
        (2, Some(50), true, false),
        (3, None, true, false),
        (3, Some(50), true, false),
        (0, None, true, true),
        (1, Some(50), true, true),
        // Text behind, to see it fold into the bevel.
        (4, Some(50), true, false),
    ];
    let mut sheet = Image::blank(w, row * rows.len() as i32);
    for (n, &(behind, radius, glass, busy)) in rows.iter().enumerate() {
        let mut s = s.clone();
        s.liquid_glass = Some(glass);
        if let Some(radius) = radius {
            s.radius = radius;
        }
        let s = &s;
        let l = Layout::new(s, monitor, 96, apps.len());
        let mut apps = apps.to_vec();
        let mut motion = motion::Motion::default();
        if busy {
            for app in &mut apps {
                app.hwnd = std::ptr::without_provenance_mut(1);
            }
            motion = motion::Motion::posed(l.buttons.len(), 1, 3);
        }
        let mut desktop = Image::blank(w, row);
        for j in 0..row {
            for i in 0..w {
                let c = match behind {
                    // Black, as on a dark wallpaper.
                    0 => [0, 0, 0],
                    // Broad patches of colour.
                    1 => {
                        let wave = |period: f32, shift: f32| {
                            ((i as f32 + j as f32 * 2.) / period + shift).sin() * 0.5 + 0.5
                        };
                        [
                            (20. + 225. * wave(97., 0.)) as u8,
                            (90. + 130. * wave(61., 2.)) as u8,
                            (120. + 135. * wave(143., 4.)) as u8,
                        ]
                    }
                    // Nearly white.
                    2 => [236, 238, 242],
                    // Dark, for the text below.
                    4 => [32, 31, 27],
                    // Hard edged stripes.
                    _ => [[40, 120, 230], [250, 190, 60], [40, 180, 120]]
                        [((i + j) / 14 % 3) as usize],
                };
                desktop.pixel(i, j, c, 1.);
            }
        }
        if behind == 4 {
            for y in [6, 26, 46] {
                let line = "Learn about the design and history of this place   ".repeat(4);
                desktop.text(&fonts.0, &line, w / 2, y, 17., 1.);
            }
        }
        let pixels = desktop
            .data
            .chunks_exact(4)
            .map(|p| [p[2], p[1], p[0]])
            .collect();
        let mut renderer = Renderer::default();
        if glass {
            let blur = liquid::frost_radius(s, l.h);
            renderer.backdrop = Some(std::sync::Arc::new(liquid::Backdrop::new(
                pixels, w, row, l.x, 0, blur,
            )));
        }
        let time = SYSTEMTIME {
            wHour: 9,
            wMinute: 41,
            ..Default::default()
        };
        let bar = renderer.draw(&l, s, &apps, &motion, null_mut(), time, fonts);
        desktop.blit(&bar, l.x, 0, bar.w, bar.h);
        sheet.blit(&desktop, 0, n as i32 * row, w, row);
    }
    sheet.save("target/liquid.png");
}

// Offscreen animation check. Uses a synthetic desktop and never reads the user's screen.
pub fn motion_preview(fonts: &Fonts, apps: &[App]) {
    let mut s = Settings::default();
    s.select_style(2);
    s.toggle_rose_glass();
    s.magnify = false;
    s.set_opacity(133);
    s.diffusion = 100;
    let w = 768;
    let h = 160;
    let l = Layout {
        x: 0,
        y: 48,
        w,
        h: 64,
        buttons: vec![
            (Search, 24, 76),
            (Tasks, 100, 76),
            (Explorer, 186, 64),
            (Window(0), 250, 64),
            (Window(1), 314, 64),
            (Window(2), 378, 64),
            (Clock, 452, 136),
            (Network, 592, 76),
            (Controls, 668, 76),
        ],
    };
    let mut backdrop = Image::blank(w, h);
    for j in 0..h {
        for i in 0..w {
            let u = i as f32 / w as f32;
            let v = j as f32 / h as f32;
            let x = u + 0.12 * (v - 0.5).powi(2) - v * 0.095;
            let mut c = [20., 29., 48.];
            for (p, width, rgb) in [
                (0.03, 0.105, [20., 90., 145.]),
                (0.16, 0.044, [97., 153., 168.]),
                (0.36, 0.12, [38., 73., 132.]),
                (0.53, 0.035, [102., 74., 105.]),
                (0.63, 0.24, [85., 36., 67.]),
                (0.77, 0.074, [136., 115., 80.]),
                (0.89, 0.036, [84., 58., 63.]),
            ] {
                let intensity = (-((x - p) / width).powi(2)).exp();
                for k in 0..3 {
                    c[k] += rgb[k] * intensity;
                }
            }
            let seam = (v - 0.44 - 0.085 * (u * 11.).sin()) * h as f32;
            let glow = (-seam.powi(2) / 24.).exp() * 0.48;
            let shade = if seam > 0. { 0.72 } else { 1. };
            backdrop.pixel(i, j, c.map(|v| (v * shade + glow * 205.) as u8), 1.);
        }
    }
    let mut renderer = Renderer::default();
    for row in 0..light::ROWS as i32 {
        for col in 0..w / 4 {
            let index = (((l.y + (2 * row + 1) * l.h / (2 * light::ROWS as i32)) * w + col * 4) * 4)
                as usize;
            let p = &backdrop.data[index..];
            renderer.colors.push([p[2], p[1], p[0]]);
        }
    }
    let time = SYSTEMTIME {
        wHour: 9,
        wMinute: 41,
        ..Default::default()
    };
    let mut m = motion::Motion::default();
    let mut enc = png::Encoder::new(
        std::io::BufWriter::new(fs::File::create("rose-motion.png").unwrap()),
        w as u32,
        h as u32,
    );
    enc.set_color(png::ColorType::Rgb);
    enc.set_animated(150, 0).unwrap();
    enc.set_frame_delay(1, 50).unwrap();
    let mut out = enc.write_header().unwrap();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for frame in 0..150 {
        let t = frame as f32;
        let ease = |v: f32| {
            let a = v.clamp(0., 1.);
            a * a * (3. - 2. * a)
        };
        let x = -30. + 312. * ease(t / 48.) + 519. * ease((t - 65.) / 57.);
        let y = 80. + 19. * (t * 0.1).sin();
        let p = POINT {
            x: x as i32,
            y: y as i32,
        };
        if frame == 49 {
            m.down(&l, l.hit(p));
        }
        if frame == 56 {
            m.up();
        }
        m.step(&l, &s, p, 0.02);
        let bar = renderer.draw(&l, &s, apps, &m, null_mut(), time, fonts);
        let mut scene = backdrop.clone();
        scene.blit(&bar, 0, l.y, w, bar.h);
        if frame == 46 {
            scene.clone().save("rose-light.png");
        }
        rgb.clear();
        for p in scene.data.chunks_exact(4) {
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        out.write_image_data(&rgb).unwrap();
    }
    out.finish().unwrap();
}

#[cfg(test)]
mod corner_tests {
    use super::Image;

    #[test]
    fn only_the_corners_are_cut_away() {
        let mut image = Image::blank(40, 30);
        image.data.fill(255);
        image.round_corners(10);
        let alpha = |x: usize, y: usize| image.data[(y * 40 + x) * 4 + 3];
        assert_eq!(
            (alpha(0, 0), alpha(39, 0), alpha(0, 29), alpha(39, 29)),
            (0, 0, 0, 0)
        );
        assert_eq!((alpha(20, 0), alpha(0, 15), alpha(9, 9)), (255, 255, 255));
        Image::blank(0, 0).round_corners(10);
    }
}
