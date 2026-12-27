// Glass that bends the real desktop behind a bar. The bar's window is left out
// of screen capture, so Prism can read exactly what it covers and draw it again
// through a thick, rounded piece of glass: clear and lightly frosted in the
// middle, pulled inward around the bevel, with a thin lit rim.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

type Rgb = [u8; 3];

// A capture of the desktop around a bar, without the bar.
pub struct Backdrop {
    w: i32,
    h: i32,
    // Where the bar's top left corner falls inside the capture.
    x: i32,
    y: i32,
    sharp: Vec<Rgb>,
    frost: Vec<Rgb>,
}
impl Backdrop {
    pub fn new(sharp: Vec<Rgb>, w: i32, h: i32, x: i32, y: i32, blur: i32) -> Self {
        let mut frost = sharp.clone();
        if blur > 0 {
            let mut other = sharp.clone();
            // Three box passes come close to a Gaussian.
            for _ in 0..3 {
                box_blur(&frost, &mut other, w as usize, h as usize, blur as usize);
                box_blur(&other, &mut frost, h as usize, w as usize, blur as usize);
            }
        }
        Self {
            w,
            h,
            x,
            y,
            sharp,
            frost,
        }
    }
    // Bilinear lookup; positions outside the capture repeat its edge.
    fn at(&self, buf: &[Rgb], x: f32, y: f32) -> [f32; 3] {
        let x = x.clamp(0., (self.w - 1) as f32);
        let y = y.clamp(0., (self.h - 1) as f32);
        let (i, j) = (x as usize, y as usize);
        let (w, h) = (self.w as usize, self.h as usize);
        let (right, down) = ((i + 1).min(w - 1), (j + 1).min(h - 1));
        let (fx, fy) = (x - i as f32, y - j as f32);
        let (a, b) = (buf[j * w + i], buf[j * w + right]);
        let (c, d) = (buf[down * w + i], buf[down * w + right]);
        std::array::from_fn(|k| {
            let top = a[k] as f32 + (b[k] as f32 - a[k] as f32) * fx;
            let bottom = c[k] as f32 + (d[k] as f32 - c[k] as f32) * fx;
            top + (bottom - top) * fy
        })
    }
}
// Blurs each row of `src` and writes it as a column of `dst`.
fn box_blur(src: &[Rgb], dst: &mut [Rgb], w: usize, h: usize, r: usize) {
    let n = (2 * r + 1) as u32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let at = |x: isize| row[x.clamp(0, w as isize - 1) as usize];
        let mut sum = [0u32; 3];
        for x in -(r as isize)..=r as isize {
            let c = at(x);
            for k in 0..3 {
                sum[k] += c[k] as u32;
            }
        }
        for x in 0..w {
            dst[x * h + y] = sum.map(|v| ((v + n / 2) / n) as u8);
            let (add, drop) = (at(x as isize + r as isize + 1), at(x as isize - r as isize));
            for k in 0..3 {
                sum[k] = sum[k] + add[k] as u32 - drop[k] as u32;
            }
        }
    }
}

// How far the bevel bends light inward at each depth, from the outer edge (0)
// to where the face turns flat (1), as a fraction of the bevel width. A
// squircle profile with the refractive index of glass.
const STEPS: usize = 64;
fn bend(depth: f32) -> f32 {
    static TABLE: OnceLock<[f32; STEPS + 1]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let x = (i as f32 / STEPS as f32).max(0.02);
            let q = 1. - x;
            let base = 1. - q.powi(4);
            let slope = q.powi(3) / base.powf(0.75);
            let incident = (slope * 1.35).atan();
            let refracted = (incident.sin() / 1.5).asin();
            ((0.54 + 1.35 * base.powf(0.25)) * (incident - refracted).tan()).min(1.15)
        })
    });
    let x = depth.clamp(0., 1.) * STEPS as f32;
    let i = (x as usize).min(STEPS - 1);
    table[i] + (table[i + 1] - table[i]) * (x - i as f32)
}

// Light on the rim at `d` pixels inside the edge, where (nx, ny) points outward.
// The source is up and to the left, and the far side of the glass catches it too,
// so two opposite corners flare while the other two nearly vanish.
pub fn rim(nx: f32, ny: f32, d: f32, shine: f32) -> f32 {
    let facing = (nx * 0.55 + ny * 0.835).abs().min(1.);
    // A hairline, not a stroke: it only catches at the two lit corners.
    let line = (1.2 - d).clamp(0., 1.) * (0.08 + 0.42 * facing.powi(6));
    let glow = (-d.max(0.) / 3.).exp() * facing.powi(8) * 0.07;
    ((line + glow) * shine).min(0.6)
}

// Distance inside a rounded rectangle and the outward direction at a point.
pub fn edge(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> (f32, f32, f32) {
    let dx = px.abs() - hw + r;
    let dy = py.abs() - hh + r;
    let len = (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt();
    let d = r - dx.max(dy).min(0.) - len;
    let (nx, ny) = if len > 0. {
        (
            px.signum() * dx.max(0.) / len,
            py.signum() * dy.max(0.) / len,
        )
    } else if dx > dy {
        (px.signum(), 0.)
    } else {
        (0., py.signum())
    };
    (d, nx, ny)
}

// Rounded glass floats just off the screen edge; a square bar fills it. What
// is drawn on the glass moves in by the same amount.
pub fn inset(height: i32, radius: f32) -> i32 {
    if radius > 0. {
        ((height as f32 * 0.07).round() as i32).clamp(1, 3)
    } else {
        0
    }
}

pub fn frost_radius(s: &Settings, height: i32) -> i32 {
    (s.diffusion as f32 / 100. * height as f32 * 0.55).round() as i32
}

// Draw one piece of glass. `left` is measured from the bar's left edge, which is
// also the image's; `top` is the bar's row in the image.
#[allow(clippy::too_many_arguments)]
pub fn lens(
    im: &mut Image,
    b: &Backdrop,
    s: &Settings,
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    r: f32,
) {
    let inset = inset(h, r);
    let from = (b.x + left, b.y + inset);
    pane(
        im,
        b,
        s,
        (left, top + inset),
        from,
        w,
        h - 2 * inset,
        r,
        s.tint,
    );
}

// The glass itself, drawn at `at` from the capture's `from`, in `colour`.
#[allow(clippy::too_many_arguments)]
fn pane(
    im: &mut Image,
    b: &Backdrop,
    s: &Settings,
    (left, top): (i32, i32),
    from: (i32, i32),
    w: i32,
    h: i32,
    r: f32,
    colour: Rgb,
) {
    let (hw, hh) = (w as f32 * 0.5, h as f32 * 0.5);
    let r = r.min(hw).min(hh);
    let bending = s.style.refraction as f32 / 50.;
    // A narrow bevel keeps the middle calm; the bending stays at the edge.
    let bevel = ((h as f32 * 0.4).clamp(7., 26.) * (0.6 + bending * 0.4)).min(hw);
    let opacity = s.effective_opacity() as f32 / 255.;
    // From nearly clear to deeply tinted frost. Even at full opacity the glass
    // stays see-through; turning Liquid Glass off is the solid look.
    let tint = 0.02 + 0.64 * opacity * opacity;
    let richness = 1. + s.style.colour as f32 / 100.;
    let shine = 0.35 + s.reflection_strength() as f32 / 100.;
    let dark_tint = !pale_colour(colour);
    let base = colour.map(|c| c as f32);
    let luma = |c: [f32; 3]| c[0] * 0.21 + c[1] * 0.72 + c[2] * 0.07;
    // The frame and highlights take a pale shade of the tint, not plain white.
    let pale = base.map(|v| v + (255. - v) * 0.65);
    for j in 0..h {
        // Lighter at the top, deeper from two thirds down.
        let v = ((j as f32 + 0.5) / h as f32 / 0.65).min(1.);
        let face = base.map(|c| {
            let top = c + (255. - c) * 0.12;
            top + (c * 0.7 - top) * v
        });
        for i in 0..w {
            let (d, nx, ny) = edge(i as f32 + 0.5 - hw, j as f32 + 0.5 - hh, hw, hh, r);
            let coverage = (d + 0.5).clamp(0., 1.);
            if coverage == 0. {
                continue;
            }
            let depth = d / bevel;
            let shift = if depth < 1. {
                bend(depth) * bevel * bending
            } else {
                0.
            };
            let x = (from.0 + i) as f32;
            let y = (from.1 + j) as f32;
            // The outer bevel stays sharper than the face, so the bending reads.
            let clear = (1. - depth).clamp(0., 1.).powi(2) * 0.85;
            let sample = |scale: f32| {
                let (sx, sy) = (x - nx * shift * scale, y - ny * shift * scale);
                let soft = b.at(&b.frost, sx, sy);
                if clear > 0. {
                    let sharp = b.at(&b.sharp, sx, sy);
                    std::array::from_fn(|k| soft[k] + (sharp[k] - soft[k]) * clear)
                } else {
                    soft
                }
            };
            let mut c: [f32; 3] = sample(1.);
            // Colours separate slightly where the light bends hardest.
            if shift > 1.5 {
                c[0] = sample(1.03)[0];
                c[2] = sample(0.97)[2];
            }
            let grey = luma(c);
            c = c.map(|v| (grey + (v - grey) * richness).clamp(0., 255.));
            c = std::array::from_fn(|k| c[k] + (face[k] - c[k]) * tint);
            // Keep the labels readable over whatever is behind.
            let level = luma(c) / 255.;
            if dark_tint {
                let dim = (level - 0.36).max(0.) * 0.9;
                // Over dark there is nothing to show through, so the glass
                // brings a little light of its own.
                let veil = 0.14 * (1. - level);
                c = c.map(|v| v * (1. - dim));
                c = std::array::from_fn(|k| c[k] + (pale[k] - c[k]) * veil * 1.3);
            } else {
                let lift = (0.62 - level).max(0.) * 0.65;
                c = c.map(|v| v + (255. - v) * lift);
            }
            // A soft inner light all around gives the pane its thickness.
            let inner = 0.015 + (1. - depth).clamp(0., 1.).powi(3) * 0.035;
            let lit = inner + rim(nx, ny, d, shine) * (1. - inner);
            // A faint frame in the tint's own shade, and a soft shading just
            // inside it that gives the edge depth without a bright outline.
            let frame = (1.2 - d).clamp(0., 1.) * 0.12;
            let shade = (1. - (d - 2.).abs() / 1.8).max(0.) * 0.045;
            c = std::array::from_fn(|k| (c[k] + (pale[k] - c[k]) * frame) * (1. - shade));
            let rgb = c.map(|v| (v + (255. - v) * lit).round() as u8);
            im.pixel(left + i, top + j, rgb, coverage);
        }
    }
}

fn pale_colour(c: Rgb) -> bool {
    c.iter().map(|&c| c as u32).sum::<u32>() > 456
}

// The glass of a menu or panel: what was behind it as it opened.
// shortcut: a still picture, so it does not follow video behind an open panel;
// give these windows a Watch of their own if that shows.
pub struct Still {
    backdrop: Backdrop,
    // The screen position of the capture's top left corner.
    origin: (i32, i32),
    s: Settings,
}
thread_local! {
    // The glass behind the picture being drawn, and where that picture will be.
    static BEHIND: RefCell<Option<(Rc<Still>, (i32, i32))>> = const { RefCell::new(None) };
}
impl Still {
    // The bar's own glass. Panels hold rows of text, so they keep a little blur
    // even when the bar has none.
    fn material(s: &Settings, k: f32) -> (Settings, i32) {
        let mut s = s.clone();
        s.diffusion = s.diffusion.max(30);
        let blur = frost_radius(&s, (s.height as f32 * k) as i32);
        (s, blur)
    }
    pub fn new(
        pixels: Vec<Rgb>,
        w: i32,
        h: i32,
        origin: (i32, i32),
        k: f32,
        s: &Settings,
    ) -> Rc<Self> {
        let (s, blur) = Self::material(s, k);
        Rc::new(Self {
            backdrop: Backdrop::new(pixels, w, h, 0, 0, blur),
            origin,
            s,
        })
    }
    // Call before the window is shown, so it is not in its own picture.
    pub unsafe fn take(window: RECT, k: f32, s: &Settings) -> Option<Rc<Self>> {
        if !s.glass_enabled() {
            return None;
        }
        let margin = Self::material(s, k).1 * 3 + 2;
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(
            MonitorFromRect(&window, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
        let screen = info.rcMonitor;
        let left = (window.left - margin).max(screen.left);
        let top = (window.top - margin).max(screen.top);
        let w = (window.right + margin).min(screen.right) - left;
        let h = (window.bottom + margin).min(screen.bottom) - top;
        if w <= 0 || h <= 0 {
            return None;
        }
        // Let a window that has just closed leave the screen first.
        DwmFlush();
        let pixels = capture((left, top, w, h))?;
        Some(Self::new(pixels, w, h, (left, top), k, s))
    }
}
// Draws with `still` behind any glass panel, for a picture whose top left
// corner will be `at` on the screen.
pub fn behind<T>(still: Option<&Rc<Still>>, at: (i32, i32), draw: impl FnOnce() -> T) -> T {
    BEHIND.set(still.map(|s| (s.clone(), at)));
    let out = draw();
    BEHIND.set(None);
    out
}
// Draws a glass panel over what is behind, if there is a picture of it.
pub(super) fn panel(im: &mut Image, x: i32, y: i32, w: i32, h: i32, r: f32, colour: Rgb) -> bool {
    BEHIND.with_borrow(|behind| {
        let Some((still, at)) = behind else {
            return false;
        };
        let from = (at.0 + x - still.origin.0, at.1 + y - still.origin.1);
        // Dark panels take the bar's tint; a light one keeps its own colour.
        let colour = if pale_colour(colour) {
            colour
        } else {
            still.s.tint
        };
        pane(im, &still.backdrop, &still.s, (x, y), from, w, h, r, colour);
        true
    })
}

#[derive(Clone, Copy, PartialEq)]
pub struct Request {
    // The screen rectangle to read.
    pub area: (i32, i32, i32, i32),
    // The bar's top left corner inside it.
    pub bar: (i32, i32),
    pub blur: i32,
}
impl Request {
    // The bar plus enough around it to blur cleanly, kept on its monitor.
    pub fn around(l: &Layout, s: &Settings, monitor: RECT) -> Self {
        let blur = frost_radius(s, l.h);
        let margin = blur * 3 + 2;
        let left = (l.x - margin).max(monitor.left);
        let top = (l.y - margin).max(monitor.top);
        let right = (l.x + l.w + margin).min(monitor.right);
        let bottom = (l.y + l.h + margin).min(monitor.bottom);
        Self {
            area: (left, top, (right - left).max(1), (bottom - top).max(1)),
            bar: (l.x - left, l.y - top),
            blur,
        }
    }
}

// Reads the screen on its own thread, about 30 times a second, and only hands
// over a backdrop when something behind the bar changed.
pub struct Watch {
    want: Arc<Mutex<Option<Request>>>,
    result: Receiver<Backdrop>,
}
impl Default for Watch {
    fn default() -> Self {
        let want = Arc::new(Mutex::new(None::<Request>));
        let (output, result) = sync_channel(1);
        let shared = want.clone();
        std::thread::spawn(move || {
            let mut shown: Option<(Request, Vec<Rgb>)> = None;
            let mut waited: Option<Request> = None;
            loop {
                std::thread::sleep(Duration::from_millis(33));
                if Arc::strong_count(&shared) == 1 {
                    break;
                }
                let Some(request) = shared.lock().ok().and_then(|r| *r) else {
                    (shown, waited) = (None, None);
                    continue;
                };
                // Give a new window setting a frame to take effect, so the bar
                // is never read back into its own glass.
                if waited.is_none() {
                    waited = Some(request);
                    continue;
                }
                let Some(pixels) = (unsafe { capture(request.area) }) else {
                    continue;
                };
                if shown
                    .as_ref()
                    .is_some_and(|(r, p)| *r == request && *p == pixels)
                {
                    continue;
                }
                let (_, _, w, h) = request.area;
                let backdrop = Backdrop::new(
                    pixels.clone(),
                    w,
                    h,
                    request.bar.0,
                    request.bar.1,
                    request.blur,
                );
                match output.try_send(backdrop) {
                    Ok(()) => shown = Some((request, pixels)),
                    Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Disconnected(_)) => break,
                }
            }
        });
        Self { want, result }
    }
}
impl Watch {
    pub fn want(&self, request: Option<Request>) {
        if let Ok(mut current) = self.want.lock() {
            *current = request;
        }
    }
    pub fn take(&self) -> Option<Backdrop> {
        self.result.try_recv().ok()
    }
}

unsafe fn capture(area: (i32, i32, i32, i32)) -> Option<Vec<Rgb>> {
    let (x, y, w, h) = area;
    let screen = GetDC(null_mut());
    if screen.is_null() {
        return None;
    }
    let dc = CreateCompatibleDC(screen);
    let (bmp, ptr) = bitmap(dc, w, h);
    let mut pixels = None;
    if !ptr.is_null() {
        let old = SelectObject(dc, bmp);
        if BitBlt(dc, 0, 0, w, h, screen, x, y, SRCCOPY) != 0 {
            GdiFlush();
            let data = std::slice::from_raw_parts(ptr, (w * h * 4) as usize);
            pixels = Some(data.chunks_exact(4).map(|p| [p[2], p[1], p[0]]).collect());
        }
        SelectObject(dc, old);
    }
    DeleteObject(bmp);
    DeleteDC(dc);
    ReleaseDC(null_mut(), screen);
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    // A black desktop with a coloured band across rows 5 to 8 of an 80x32 bar.
    fn banded(colour: Rgb) -> Backdrop {
        let pixels = (0..80 * 32)
            .map(|i| {
                if (5..9).contains(&(i / 80)) {
                    colour
                } else {
                    [0; 3]
                }
            })
            .collect();
        Backdrop::new(pixels, 80, 32, 0, 0, 0)
    }
    fn draw(s: &Settings, b: &Backdrop) -> Image {
        let mut im = Image::blank(80, 32);
        lens(&mut im, b, s, 0, 0, 80, 32, 16.);
        im
    }
    fn pixel(im: &Image, x: usize, y: usize) -> &[u8] {
        &im.data[(y * 80 + x) * 4..][..4]
    }

    #[test]
    fn glass_is_opaque_inside_and_clear_outside_its_shape() {
        let im = draw(&Settings::default(), &banded([255; 3]));
        assert_eq!(pixel(&im, 0, 0), [0; 4]);
        assert_eq!(pixel(&im, 40, 16)[3], 255);
    }

    #[test]
    fn the_bevel_pulls_the_desktop_outward_from_the_middle() {
        let s = Settings::default();
        // A band deeper than the edge rows, black or lit.
        let band = |v: u8| {
            let rows = |i| {
                if (10..14).contains(&(i / 80)) {
                    [v; 3]
                } else {
                    [0; 3]
                }
            };
            Backdrop::new((0..80 * 32).map(rows).collect(), 80, 32, 0, 0, 0)
        };
        let dark = draw(&s, &band(0));
        let lit = draw(&s, &band(255));
        // The rows above the band have black behind them, yet the edge shows it.
        assert!((2..9).any(|y| pixel(&lit, 40, y)[1] > pixel(&dark, 40, y)[1] + 40));
        // The flat middle does not move anything.
        assert_eq!(pixel(&lit, 40, 17), pixel(&dark, 40, 17));
    }

    #[test]
    fn a_panel_is_glass_only_with_a_picture_of_what_is_behind() {
        let s = Settings::default();
        let still = Still::new(vec![[255, 0, 0]; 80 * 32], 80, 32, (10, 10), 1., &s);
        let draw = |still: Option<&Rc<Still>>| {
            behind(still, (10, 10), || {
                let mut im = Image::blank(80, 32);
                im.panel(0, 0, 80, 32, 8., [22, 23, 28], 1., true);
                im
            })
        };
        let (glass, flat) = (draw(Some(&still)), draw(None));
        // It reaches the very top and bottom, and takes the colour behind.
        assert!(pixel(&glass, 40, 0)[3] > 0 && pixel(&glass, 40, 31)[3] > 0);
        assert!(pixel(&glass, 40, 16)[2] > pixel(&flat, 40, 16)[2] + 40);
        assert_eq!(draw(None).data, flat.data);
    }

    #[test]
    fn full_opacity_still_shows_what_is_behind() {
        let mut s = Settings::default();
        s.set_opacity(255);
        let red = draw(&s, &banded([255, 0, 0]));
        let blue = draw(&s, &banded([0, 0, 255]));
        assert!(pixel(&red, 40, 7)[2] > pixel(&blue, 40, 7)[2] + 60);
    }

    #[test]
    fn blurring_a_flat_desktop_leaves_it_flat() {
        let b = Backdrop::new(vec![[90, 140, 200]; 40 * 12], 40, 12, 0, 0, 5);
        assert!(b.frost.iter().all(|&c| c == [90, 140, 200]));
    }

    unsafe fn probe_window() -> HWND {
        let name = wide("PrismCaptureProbe");
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            name.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        hwnd
    }

    // The bar's own path: ask for live glass, get a backdrop, then give it up.
    // cargo test --release -- --ignored live_glass
    #[test]
    #[ignore]
    fn live_glass_delivers_a_backdrop_and_lets_go() {
        unsafe {
            let hwnd = probe_window();
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let monitor = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            let l = Layout {
                x: 300,
                y: 300,
                w: 200,
                h: 40,
                buttons: vec![],
            };
            let mut s = Settings {
                liquid_glass: Some(true),
                ..Settings::default()
            };
            let mut light = light::Light::default();
            let affinity = || {
                let mut value = 0;
                GetWindowDisplayAffinity(hwnd, &mut value);
                value
            };
            for _ in 0..30 {
                light.update(hwnd, &l, &s, monitor, false);
                std::thread::sleep(Duration::from_millis(16));
            }
            assert_eq!(affinity(), WDA_EXCLUDEFROMCAPTURE);
            assert!(light.backdrop.is_some());
            s.show_in_captures = true;
            assert!(light.update(hwnd, &l, &s, monitor, false));
            assert_eq!(affinity(), WDA_NONE);
            assert!(light.backdrop.is_none());
            DestroyWindow(hwnd);
        }
    }

    // Needs a visible desktop, so it only runs when asked for:
    // cargo test --release -- --ignored capture_skips --nocapture
    #[test]
    #[ignore]
    fn capture_skips_a_window_left_out_of_capture() {
        unsafe {
            let hwnd = probe_window();
            assert!(!hwnd.is_null());
            let l = Layout {
                x: 300,
                y: 300,
                w: 200,
                h: 60,
                buttons: vec![],
            };
            let mut image = Image::blank(l.w, l.h);
            image.panel(0, 0, l.w, l.h, 0., [255, 0, 255], 1., false);
            display(hwnd, &l, &image);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let settle = || {
                for _ in 0..20 {
                    let mut msg = zeroed();
                    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
            };
            let magenta = |p: &[Rgb]| p.iter().filter(|c| **c == [255, 0, 255]).count();
            settle();
            let before = capture((l.x, l.y, l.w, l.h)).unwrap();
            let ok = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            settle();
            let after = capture((l.x, l.y, l.w, l.h)).unwrap();
            DestroyWindow(hwnd);
            println!(
                "affinity set: {ok}; magenta pixels before {} after {} of {}",
                magenta(&before),
                magenta(&after),
                after.len()
            );
            assert!(ok != 0);
            assert!(magenta(&before) > after.len() / 2);
            assert_eq!(magenta(&after), 0);
        }
    }
}
