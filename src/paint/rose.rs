use super::*;
const INK: [u8; 3] = [37, 23, 33];
fn symbol(id: Item) -> &'static str {
    match id {
        Search => "\u{e721}",
        Tasks => "\u{e7c4}",
        Explorer => "\u{e8b7}",
        Music => "\u{e8d6}",
        Tray => "\u{e70e}",
        Alerts => "\u{ea8f}",
        Clipboard => "\u{e77f}",
        Network => "\u{e701}",
        Sound => "\u{e767}",
        Desktop => "\u{e7f4}",
        Options => "\u{e713}",
        Controls => "\u{e9e9}",
        _ => "\u{e712}",
    }
}
pub(super) struct AppIcon {
    rest: Image,
    zoom: Image,
}
impl AppIcon {
    fn load(app: Option<&App>, fonts: &Fonts, size: i32) -> Self {
        let explorer = App {
            path: PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default())
                .join("explorer.exe")
                .to_string_lossy()
                .into_owned(),
            hwnd: null_mut(),
            title: String::new(),
            others: vec![],
        };
        let app = app.unwrap_or(&explorer);
        let mut src = Image::blank(256, 256);
        if !unsafe { icon(&mut src, app, 0, 0, 256) } {
            src = tile(if app.explorer() { Explorer } else { Window(0) }, fonts);
        }
        // Filter directly to physical pixels at rest. Keep a second level for fractional zoom.
        Self {
            rest: resize_icon(&src, size),
            zoom: resize_icon(&src, (size * 3 + 1) / 2),
        }
    }
}
// Separable Lanczos-3, keeping premultiplied color through both passes.
pub(super) fn resize_icon(src: &Image, size: i32) -> Image {
    debug_assert_eq!(src.w, src.h);
    let scale = src.w as f32 / size as f32;
    let support = scale.max(1.);
    let sinc = |x: f32| {
        let a = x * std::f32::consts::PI;
        if a.abs() < 1e-5 { 1. } else { a.sin() / a }
    };
    let taps: Vec<_> = (0..size)
        .map(|p| {
            let center = (p as f32 + 0.5) * scale - 0.5;
            let lo = ((center - 3. * support).ceil() as i32).max(0);
            let hi = ((center + 3. * support).floor() as i32).min(src.w - 1);
            let mut weights: Vec<_> = (lo..=hi)
                .map(|i| {
                    let x = (i as f32 - center) / support;
                    sinc(x) * sinc(x / 3.)
                })
                .collect();
            let sum = weights.iter().sum::<f32>();
            for weight in &mut weights {
                *weight /= sum;
            }
            (lo as usize, weights)
        })
        .collect();
    let mut tmp = vec![[0f32; 4]; (size * src.h) as usize];
    let mut dst = Image::blank(size, size);
    let n = size as usize;
    for (row, buf) in src.data.chunks_exact(src.w as usize * 4).enumerate() {
        for (x, (start, weights)) in taps.iter().enumerate() {
            let out = &mut tmp[row * n + x];
            for (p, &weight) in buf[start * 4..].chunks_exact(4).zip(weights) {
                for k in 0..4 {
                    out[k] += p[k] as f32 * weight;
                }
            }
        }
    }
    for (y, (start, weights)) in taps.iter().enumerate() {
        for x in 0..n {
            let mut out = [0f32; 4];
            for (j, &weight) in weights.iter().enumerate() {
                let p = tmp[(start + j) * n + x];
                for k in 0..4 {
                    out[k] += p[k] * weight;
                }
            }
            let pixel = &mut dst.data[(y * n + x) * 4..][..4];
            for k in 0..4 {
                pixel[k] = out[k].min(out[3]).round() as u8;
            }
        }
    }
    dst
}
impl Renderer {
    fn pill(s: &Settings, h: i32, item: Item, w: i32) -> (i32, i32, f32) {
        let z = h as f32;
        let app = matches!(item, Window(_) | Explorer | More);
        let padding = if app {
            0
        } else {
            ((s.style.spacing as f32 * (z / s.height as f32)) / 2.).round() as i32
        };
        let padding = padding.min((w - 1).max(0) / 2);
        let bgw = (w - 2 * padding).max(1);
        let r = (z * s.radius as f32 / 100.).min(bgw as f32 / 2.);

        (padding, bgw, r)
    }
    // Neighbouring buttons of one kind share a background. Those carrying text
    // (clock, volume, meters, battery) stand alone, as do numbered windows.
    fn groups(buttons: &[(Item, i32, i32)], app_icons: bool) -> Vec<(Item, i32, i32)> {
        let kind = |item| match item {
            Explorer | Window(_) | More if app_icons => Some(0),
            Start | Search | Tasks | Desktop => Some(1),
            Tray | Alerts | Clipboard | Network => Some(2),
            Controls | Options => Some(3),
            _ => None,
        };
        let mut out: Vec<(Item, i32, i32)> = Vec::new();
        for &(item, x, w) in buttons {
            match out.last_mut() {
                Some(last)
                    if kind(item).is_some()
                        && kind(last.0) == kind(item)
                        && last.1 + last.2 == x =>
                {
                    last.2 += w;
                }
                _ => out.push((item, x, w)),
            }
        }
        out
    }
    fn rose_surface(
        l: &Layout,
        s: &Settings,
        colors: &[[u8; 3]],
        backdrop: Option<&liquid::Backdrop>,
    ) -> Image {
        let edge = if s.top { 0 } else { l.headroom(s) };
        let mut im = Image::blank(l.w, l.h + l.headroom(s));
        let glass = s.glass_enabled();
        let lens = glass.then(|| light::Glass::new(s, colors, l.h, l.w));
        for (item, x, w) in Self::groups(&l.buttons, s.style.app_icons) {
            let (padding, width, r) = Self::pill(s, l.h, item, w);
            if let Some(backdrop) = backdrop {
                liquid::lens(&mut im, backdrop, s, x + padding, edge, width, l.h, r);
            } else if let Some(lens) = &lens {
                lens.lens(&mut im, x + padding, edge, width, l.h, r);
            } else {
                im.panel(x + padding, edge, width, l.h, r, s.tint, 1., false);
            }
        }
        im
    }

    pub(super) fn rose(
        &mut self,
        l: &Layout,
        s: &Settings,
        apps: &[App],
        active: HWND,
        time: SYSTEMTIME,
        f: &Fonts,
        m: &motion::Motion,
    ) -> Image {
        let h = l.h;
        let z = h as f32;
        let edge = if s.top { 0 } else { l.headroom(s) };
        if self
            .base
            .as_ref()
            .is_some_and(|im| im.w != l.w || im.h != h + l.headroom(s))
        {
            self.base = None;
        }
        let mut im = self
            .base
            .get_or_insert_with(|| Self::rose_surface(l, s, &self.colors, self.backdrop.as_deref()))
            .clone();
        if s.glass_enabled() {
            im.reflect(edge, h, m);
        }
        self.rose_icons.resize_with(l.buttons.len(), || None);
        // On a light tint the chosen colour already stands out.
        let rose = if s.tint.iter().map(|&c| c as u32).sum::<u32>() > 456 {
            s.style.accent
        } else {
            readable(s.style.accent)
        };
        let white = [255, 247, 251];
        let inset = self.inset(s, h);

        let fg = if (s.tint[0] as u32 + s.tint[1] as u32 + s.tint[2] as u32) > 456 {
            INK
        } else {
            white
        };
        for (i, &(item, x, w)) in l.buttons.iter().enumerate() {
            let (_, bgw, _) = Self::pill(s, h, item, w);
            let cx = x + w / 2;
            let cy = edge + h / 2;

            let (hover, press, activity) = m.feedback(i);
            let impulse = 0.07 * hover - 0.13 * press;
            im.highlight(
                [
                    cx - bgw / 2 + 2,
                    edge + 2 + inset,
                    bgw - 4,
                    h - 4 - 2 * inset,
                ],
                (z * s.radius as f32 / 100. - 2.).max(0.),
                rose,
                hover,
                press,
                m.pulse(i),
                false,
            );
            let icon_size =
                (z * 0.49 * s.style.scale as f32 / 95. * (1. + impulse)).min(bgw as f32 * 0.76);
            match item {
                Start => {
                    let unit = (icon_size * 0.49).round() as i32;
                    for i in 0..4 {
                        im.panel(
                            cx + (i % 2 - 1) * unit,
                            cy + (i / 2 - 1) * unit,
                            unit - 1,
                            unit - 1,
                            1.,
                            fg,
                            1.,
                            false,
                        );
                    }
                }
                Battery => im.battery(s, f, cx, cy, bgw, h, fg),
                Clock => im.ink(
                    &f.0,
                    &behavior::clock(s, time),
                    cx,
                    cy,
                    (z * 0.57).min(w as f32 * 0.32),
                    1.,
                    fg,
                ),
                Stats => {
                    let (cpu, ram) = self.usage;
                    im.ink(
                        &f.0,
                        &format!("CPU {cpu}%"),
                        cx,
                        cy - h / 5,
                        (z * 0.37).min(w as f32 / 6.),
                        1.,
                        fg,
                    );
                    im.ink(
                        &f.0,
                        &format!("RAM {ram}%"),
                        cx,
                        cy + h / 5,
                        (z * 0.37).min(w as f32 / 6.),
                        1.,
                        fg,
                    );
                }
                Sound => {
                    im.ink(
                        &f.1,
                        if self.media.muted {
                            "\u{e74f}"
                        } else {
                            symbol(item)
                        },
                        cx - bgw / 4,
                        cy,
                        icon_size,
                        1.,
                        fg,
                    );
                    let vol = self
                        .media
                        .volume
                        .map(|v| format!("{v}%"))
                        .unwrap_or_else(|| "—".into());
                    im.ink(
                        &f.0,
                        &vol,
                        cx + bgw / 7,
                        cy,
                        (z * 0.47).min(w as f32 * 0.24),
                        1.,
                        fg,
                    )
                }
                Music => {
                    im.ink(&f.1, "\u{e8d6}", cx - bgw / 5, cy, icon_size, 1., rose);
                    im.ink(
                        &f.1,
                        if self.media.playing {
                            "\u{e769}"
                        } else {
                            "\u{e768}"
                        },
                        cx + bgw / 5,
                        cy,
                        icon_size * 0.84,
                        1.,
                        fg,
                    );
                }
                Window(_) | Explorer if s.style.app_icons => {
                    let app = match item {
                        Window(n) => Some(&apps[n]),
                        _ => None,
                    };

                    let (scale, lift) = m.transform(i);
                    let size = ((w.min(h) as f32 * 0.72 * s.style.scale as f32 / 95.).round()
                        as i32)
                        .clamp(8, h);
                    let icon =
                        self.rose_icons[i].get_or_insert_with(|| AppIcon::load(app, f, size));
                    let cx = cx as f32 + m.shift(i) * z + (size % 2) as f32 * 0.5;
                    let cy = cy as f32
                        + (size % 2) as f32 * 0.5
                        + lift * z * if s.top { 1. } else { -1. };
                    let d = size as f32 * scale;
                    let x = cx - d / 2.;
                    let y = cy - d / 2.;
                    if activity > 0. {
                        im.panel(
                            x.round() as i32 - 1,
                            y.round() as i32 - 1,
                            d.round() as i32 + 2,
                            d.round() as i32 + 2,
                            d * 0.35,
                            rose,
                            0.22 * activity,
                            false,
                        );
                    }
                    if (scale - 1.).abs() < 0.001 && lift.abs() < 0.001 {
                        im.blit(&icon.rest, x.round() as i32, y.round() as i32, size, size);
                    } else {
                        im.sample(
                            if scale <= 1.001 {
                                &icon.rest
                            } else {
                                &icon.zoom
                            },
                            x,
                            y,
                            d,
                            d,
                        );
                    }
                    if app.is_some_and(|a| !a.hwnd.is_null()) {
                        let length = ((1. + activity) * z / 6.).round().max(3.) as i32;
                        im.panel(
                            cx as i32 - length / 2,
                            edge + h - 3 - inset,
                            length,
                            2,
                            1.,
                            rose,
                            0.75 + 0.25 * activity,
                            false,
                        );
                    }
                }
                Window(n) => {
                    let a = &apps[n];
                    let selected = !active.is_null() && a.members().any(|a| a.hwnd == active);
                    let (scale, lift) = m.transform(i);
                    let y = cy + (lift * z * if s.top { 1. } else { -1. }) as i32;
                    let d = ((w.min(h) - 5) as f32 * scale * s.style.scale as f32 / 95.)
                        .max(8.)
                        .round() as i32;

                    im.panel(
                        cx - d / 2,
                        y - d / 2,
                        d,
                        d,
                        d as f32 / 2.,
                        rose,
                        if selected { 1. } else { 0.25 },
                        false,
                    );
                    im.ink(
                        &f.0,
                        &(n + 1).to_string(),
                        cx,
                        y,
                        d as f32 * 0.79,
                        1.,
                        if selected { INK } else { fg },
                    );
                    if !a.hwnd.is_null() {
                        let y = edge + h - 3 - inset;
                        im.panel(cx - 3, y, 6, 2, 1., rose, 1., false);
                    }
                }
                _ => im.ink(&f.1, symbol(item), cx, cy, icon_size, 1., fg),
            }
        }
        im
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn symbol_neighbours_share_a_background() {
        let bar = [
            (Start, 0, 30),
            (Search, 30, 30),
            (Clock, 60, 80),
            (Tray, 140, 30),
            (Network, 170, 30),
            (Sound, 200, 80),
            (Controls, 290, 30),
            (Options, 320, 30),
        ];
        assert_eq!(
            Renderer::groups(&bar, true),
            [
                (Start, 0, 60),
                (Clock, 60, 80),
                (Tray, 140, 60),
                (Sound, 200, 80),
                (Controls, 290, 60),
            ]
        );
        // A gap between zones keeps two groups apart.
        let apart = [(Start, 0, 30), (Search, 40, 30)];
        assert_eq!(Renderer::groups(&apart, true), apart);
    }
    #[test]
    fn icon_downsampling_keeps_alpha_and_color() {
        let mut im = Image::blank(256, 256);
        im.panel(32, 32, 192, 192, 60., [255, 0, 0], 1., false);
        for size in [17, 25, 38, 64] {
            let out = resize_icon(&im, size);
            assert_eq!(out.w, size);
            assert_eq!(out.data[3], 0);
            assert_eq!(
                out.data[(((size / 2) * size + size / 2) * 4 + 3) as usize],
                255
            );
            assert!(
                out.data
                    .chunks_exact(4)
                    .all(|p| p[2] == p[3] && p[0] == 0 && p[1] == 0)
            );
        }
    }
    #[test]
    fn glass_preserves_transparent_gaps() {
        let mut s = Settings::default();
        s.select_style(2);
        let l = Layout {
            w: 120,
            h: 32,
            x: 0,
            y: 0,
            buttons: vec![(Start, 0, 38), (Search, 50, 38)],
        };
        let mut m = motion::Motion::default();
        m.focus = 20.;
        m.gleam = 1.;
        let colors = [[200, 150, 240]; 8 * light::ROWS];
        let flat = Renderer::rose_surface(&l, &s, &colors, None);
        s.toggle_rose_glass();
        let mut glass = Renderer::rose_surface(&l, &s, &colors, None);
        glass.reflect(0, l.h, &m);
        assert_ne!(flat.data, glass.data);
        for y in 0..32 {
            for x in 38..50 {
                assert_eq!(glass.data[((y * 120 + x) * 4 + 3) as usize], 0);
            }
        }
        let still = Renderer::rose_surface(&l, &s, &colors, None);
        assert_ne!(glass.data, still.data);
    }
}
