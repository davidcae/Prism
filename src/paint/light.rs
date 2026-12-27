use super::*;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};
pub const ROWS: usize = 12;
type Strip = Vec<[u8; 3]>;
type Area = (i32, i32, i32, i32);
struct Frame {
    area: Area,
    pixels: Vec<u8>,
    shown: Instant,
}
use std::sync::Arc;
pub struct Light {
    request: SyncSender<Arc<Frame>>,
    result: Receiver<(Area, Strip)>,
    frame: Option<Arc<Frame>>,
    last: Option<Instant>,
    pub colors: Strip,
    target: Strip,
    sampled: Option<Area>,
    updated: Instant,
    // Real glass: the bar is left out of capture and reads what is behind it.
    live: Option<liquid::Watch>,
    pub backdrop: Option<Arc<liquid::Backdrop>>,
    asked: bool,
    excluded: bool,
}
impl Default for Light {
    fn default() -> Self {
        let (request, input) = sync_channel::<Arc<Frame>>(1);
        let (output, result) = sync_channel(1);
        std::thread::spawn(move || {
            while let Ok(frame) = input.recv() {
                if Arc::strong_count(&frame) < 2 {
                    continue;
                }
                let colors = unsafe { sample(&frame) };
                // Discard the result if the compositor received another frame during readback.
                if Arc::strong_count(&frame) > 1 && output.send((frame.area, colors)).is_err() {
                    break;
                }
            }
        });
        Self {
            request,
            result,
            frame: None,
            last: None,
            colors: vec![],
            target: vec![],
            sampled: None,
            updated: Instant::now(),
            live: None,
            backdrop: None,
            asked: false,
            excluded: false,
        }
    }
}
impl Light {
    pub fn presented(&mut self, l: &Layout, s: &Settings, image: &Image, settled: bool) {
        self.frame = None;
        if !settled
            || self.excluded
            || s.effective_opacity() == 255
            || s.diffusion == 0
            || !s.glass_enabled()
            || s.native_blur()
        {
            return;
        }
        let offset = if s.top { 0 } else { (image.h - l.h) * l.w * 4 } as usize;
        self.frame = Some(Arc::new(Frame {
            area: (l.x, l.y, l.w, l.h),
            pixels: image.data[offset..offset + (l.w * l.h * 4) as usize].to_vec(),
            shown: Instant::now(),
        }));
    }
    pub fn update(
        &mut self,
        hwnd: HWND,
        l: &Layout,
        s: &Settings,
        monitor: RECT,
        fullscreen: bool,
    ) -> bool {
        let live = s.glass_enabled() && !s.show_in_captures && !s.native_blur();
        if live != self.asked {
            self.asked = live;
            let affinity = if live {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            // If Windows refuses, keep the sampled glass below.
            let set = unsafe { SetWindowDisplayAffinity(hwnd, affinity) } != 0;
            self.excluded = live && set;
        }
        if self.excluded {
            let mut changed = !self.colors.is_empty();
            self.frame = None;
            self.colors.clear();
            self.target.clear();
            self.sampled = None;
            while self.result.try_recv().is_ok() {}
            let watch = self.live.get_or_insert_with(Default::default);
            watch.want((!fullscreen).then(|| liquid::Request::around(l, s, monitor)));
            if let Some(backdrop) = watch.take()
                && !fullscreen
            {
                self.backdrop = Some(Arc::new(backdrop));
                changed = true;
            }
            return changed;
        }
        if let Some(watch) = &self.live {
            watch.want(None);
        }
        if self.backdrop.take().is_some() {
            return true;
        }
        if !s.glass_enabled()
            || s.diffusion == 0
            || s.effective_opacity() == 255
            || fullscreen
            || s.native_blur()
        {
            let clear = !self.colors.is_empty();
            self.frame = None;
            self.colors.clear();
            self.target.clear();
            self.sampled = None;
            while self.result.try_recv().is_ok() {}
            return clear;
        }
        let area = (l.x, l.y, l.w, l.h);
        if let Some(frame) = &self.frame
            && frame.area == area
            && frame.shown.elapsed() >= Duration::from_millis(42)
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
            && self.request.try_send(frame.clone()).is_ok()
        {
            self.last = Some(Instant::now());
        }
        let now = Instant::now();
        let dt = now.duration_since(self.updated).as_secs_f32();
        self.updated = now;
        if let Ok((key, colors)) = self.result.try_recv()
            && key == area
            && !colors.is_empty()
        {
            // Reject 8-bit rounding noise, otherwise static backgrounds would redraw forever.
            if self.target.len() != colors.len()
                || colors
                    .iter()
                    .flatten()
                    .zip(self.target.iter().flatten())
                    .any(|(a, b)| a.abs_diff(*b) > 6)
            {
                self.target = colors;
            }
            self.sampled = Some(area);
        }
        if self.sampled != Some(area) {
            let changed = !self.colors.is_empty();
            self.colors.clear();
            return changed;
        }
        if self.colors == self.target {
            return false;
        }
        if !s.animate || self.colors.len() != self.target.len() {
            self.colors.clone_from(&self.target);
            return true;
        }
        let blend = 1. - (-dt * s.speed as f32 * 0.23).exp();
        if blend < 0.015 {
            return false;
        }
        for (c, target) in self
            .colors
            .iter_mut()
            .flatten()
            .zip(self.target.iter().flatten())
        {
            let d = *target as f32 - *c as f32;
            if d != 0. {
                *c = (*c as f32 + (d * blend).round().abs().max(1.) * d.signum()) as u8;
            }
        }
        true
    }
}
// Only the taskbar rectangle is sampled. The raw bitmap is never saved or sent anywhere.
unsafe fn sample(frame: &Frame) -> Strip {
    let (x, y, w, h) = frame.area;
    let screen = GetDC(null_mut());
    if screen.is_null() {
        return vec![];
    }
    let dc = CreateCompatibleDC(screen);
    let (bmp, ptr) = bitmap(dc, w, h);
    let mut colors = vec![];
    if !ptr.is_null() {
        let old = SelectObject(dc, bmp);
        if BitBlt(dc, 0, 0, w, h, screen, x, y, SRCCOPY) != 0 {
            GdiFlush();
            let desktop = std::slice::from_raw_parts(ptr, (w * h * 4) as usize);
            colors = remove_overlay(desktop, &frame.pixels, w as usize, h as usize);
        }
        SelectObject(dc, old);
    }
    DeleteObject(bmp);
    DeleteDC(dc);
    ReleaseDC(null_mut(), screen);
    colors
}
fn remove_overlay(screen: &[u8], overlay: &[u8], w: usize, h: usize) -> Strip {
    let cols = (w / 3).clamp(1, 1536);
    let mut sums = vec![[0u32; 4]; cols * ROWS];
    for (i, (dst, src)) in screen
        .chunks_exact(4)
        .zip(overlay.chunks_exact(4))
        .enumerate()
    {
        let trans = 255 - src[3] as i32;
        // Opaque foreground text and icons cannot be inverted. A small remainder
        // amplifies quantization error, so use visible neighbours in these cells.
        if trans < 31 {
            continue;
        }
        let diff = [2, 1, 0].map(|k| dst[k] as i32 - src[k] as i32);
        if diff.iter().any(|d| *d < -3 || *d > trans + 3) {
            continue;
        }
        let bucket = &mut sums[(i / w * ROWS / h) * cols + (i % w) * cols / w];
        for k in 0..3 {
            bucket[k] += diff[k].clamp(0, trans) as u32;
        }
        bucket[3] += trans as u32;
    }
    if sums.iter().all(|v| v[3] == 0) {
        return vec![];
    }
    let mut grid: Strip = sums
        .iter()
        .map(|v| std::array::from_fn(|k| ((255 * v[k] + v[3] / 2) / v[3].max(1)) as u8))
        .collect();
    // Interpolate vertically across text first, then horizontally across solid artwork.
    for (count, len, stride, step) in [(cols, ROWS, cols, 1), (ROWS, cols, 1, cols)] {
        for lane in 0..count {
            let at = |i: usize| lane * step + i * stride;
            let mut start = 0;
            while start < len {
                if sums[at(start)][3] > 0 {
                    start += 1;
                    continue;
                }
                let mut end = start + 1;
                while end < len && sums[at(end)][3] == 0 {
                    end += 1;
                }
                if start == 0 && end == len {
                    break;
                }
                let left = if start > 0 { start - 1 } else { end };
                let right = if end < len { end } else { left };
                for i in start..end {
                    let t = if left == right {
                        0.
                    } else {
                        (i - left) as f32 / (right - left) as f32
                    };
                    grid[at(i)] = std::array::from_fn(|k| {
                        (grid[at(left)][k] as f32 * (1. - t) + grid[at(right)][k] as f32 * t)
                            .round() as u8
                    });
                    sums[at(i)][3] = 1;
                }
                start = end;
            }
        }
    }
    grid
}
// Two scales of the same environment. The body scatters broad color, while
// a curved band near the silhouette picks up finer, displaced reflections.
pub(super) struct Glass<'a> {
    settings: &'a Settings,
    sharp: &'a [[u8; 3]],
    soft: Vec<[u8; 3]>,
    cols: usize,
}
impl<'a> Glass<'a> {
    pub fn new(s: &'a Settings, colors: &'a [[u8; 3]], height: i32, width: i32) -> Self {
        let cols = if s.diffusion == 0 || s.effective_opacity() == 255 {
            0
        } else {
            colors.len() / ROWS
        };
        let mut soft = vec![[0; 3]; cols * ROWS];
        if cols > 0 {
            let sigma = (height as f32 * cols as f32 / width.max(1) as f32
                * (0.045 + 0.0026 * s.diffusion as f32))
                .clamp(0.7, 14.);
            let radius = (sigma * 2.7).ceil() as usize;
            let weights: Vec<_> = (0..=radius)
                .map(|d| (-0.5 * (d as f32 / sigma).powi(2)).exp())
                .collect();
            let mut line = vec![[0f32; 3]; cols * ROWS];
            for y in 0..ROWS {
                for x in 0..cols {
                    let mut sum = [0.; 3];
                    let mut norm = 0.;
                    for i in x.saturating_sub(radius)..=(x + radius).min(cols - 1) {
                        let w = weights[x.abs_diff(i)];
                        let c = colors[y * cols + i];
                        for k in 0..3 {
                            sum[k] += w * (c[k] as f32).powi(2);
                        }
                        norm += w;
                    }
                    line[y * cols + x] = sum.map(|v| v / norm);
                }
            }
            let vertical: [f32; ROWS] = std::array::from_fn(|j| {
                (-0.5 * (j as f32 / (0.6 + 0.026 * s.diffusion as f32)).powi(2)).exp()
            });
            for y in 0..ROWS {
                for x in 0..cols {
                    let mut sum = [0.; 3];
                    let mut norm = 0.;
                    for j in 0..ROWS {
                        let w = vertical[j.abs_diff(y)];
                        for k in 0..3 {
                            sum[k] += w * line[j * cols + x][k];
                        }
                        norm += w;
                    }
                    soft[y * cols + x] = sum.map(|v| (v / norm).sqrt() as u8);
                }
            }
        }
        Self {
            settings: s,
            sharp: colors,
            soft,
            cols,
        }
    }
    fn lookup(&self, buf: &[[u8; 3]], u: f32, v: f32) -> [f32; 3] {
        let x = (u * self.cols as f32 - 0.5).clamp(0., (self.cols - 1) as f32);
        let y = (v * (ROWS - 1) as f32).clamp(0., (ROWS - 1) as f32);
        let i = x as usize;
        let j = y as usize;
        let right = (i + 1).min(self.cols - 1);
        let bottom = (j + 1).min(ROWS - 1);
        std::array::from_fn(|k| {
            let row = |r: usize| {
                let a = buf[r * self.cols + i][k] as f32;
                a + (buf[r * self.cols + right][k] as f32 - a) * x.fract()
            };
            let a = row(j);
            a + (row(bottom) - a) * y.fract()
        })
    }
    pub fn lens(&self, im: &mut Image, left: i32, top: i32, w: i32, h: i32, r: f32) {
        let s = self.settings;
        let opacity = s.effective_opacity() as f32 / 255.;
        let strength = s.diffusion as f32 / 100.;
        let shine = s.reflection_strength() as f32 / 100.;
        let (hw, hh) = (w as f32 * 0.5, h as f32 * 0.5);
        let r = r.min(hw).min(hh);
        let bevel = (hh * 0.42).clamp(3., 16.);
        for j in 0..h {
            let py = j as f32 + 0.5 - hh;
            let dy = py.abs() - hh + r;
            let v = (j as f32 + 0.5) / h as f32;
            for i in 0..w {
                let px = i as f32 + 0.5 - hw;
                let dx = px.abs() - hw + r;
                let len = (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt();
                let d = r - dx.max(dy).min(0.) - len;
                let coverage = (d + 0.5).clamp(0., 1.);
                if coverage == 0. {
                    continue;
                }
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
                let t = (1. - d / bevel).clamp(0., 1.);
                let bend = t * t * (3. - 2. * t);
                let u = px / hw;
                let x = (left + i) as f32 + 0.5;
                let mut color = s.tint.map(|c| c as f32);
                let mut alpha = opacity;
                if self.cols > 0 {
                    // Refract inward along the surface normal. Stronger curvature pulls
                    // a wider part of the background into the edge of each capsule.
                    let delta = hh * 0.52 * bend * s.style.refraction as f32 / 50.;
                    let sx = (x - nx * delta) / im.w as f32;
                    let sy = v - ny * delta / h as f32;
                    let soft = self.lookup(&self.soft, sx, sy);
                    let sharp = self.lookup(&self.sharp, sx, sy);
                    let env: [f32; 3] =
                        std::array::from_fn(|k| soft[k] + (sharp[k] - soft[k]) * bend * 0.88);
                    let luma = env[0] * 0.21 + env[1] * 0.72 + env[2] * 0.07;
                    let tint = (opacity * (0.66 + 0.48 * (luma / 255.))).min(opacity.max(0.82));
                    let mix = strength * (0.80 + 0.20 * bend);
                    alpha = (tint + (1. - tint) * mix).min(0.82_f32.max(opacity));
                    for k in 0..3 {
                        let reflected = (env[k] + 0.0034 * s.style.colour as f32 * (env[k] - luma))
                            .clamp(0., 255.);
                        color[k] =
                            (color[k] * tint + reflected * (alpha - tint)) / alpha.max(0.001);
                    }
                }
                // A dark inner shoulder separates the narrow specular rim from the face.
                let shoulder = (1. - (d - 1.9).abs() / 1.6).max(0.);
                let shadow = 0.115 * shoulder + 0.055 * bend * (0.5 + 0.5 * ny);
                let dir = nx * 0.68 + ny * 0.733;
                let side = (0.5 + 0.5 * ny * u).clamp(0., 1.);
                let spec = dir.powi(6) * 0.68 + side.powi(3) * 0.32;
                let rim = (1.34 - d).clamp(0., 1.);
                let line = rim * (0.1 + shine * (0.28 + 0.98 * spec));
                let glint = (1. - (d - 1.05).abs() / 1.45).max(0.) * dir.powi(14);
                let caustic = (1. - ((d / bevel - 0.54) * 3.1).abs()).max(0.).powi(2);
                let light = (line
                    + shine
                        * (0.27 * glint
                            + 0.18 * bend * spec
                            + 0.16 * caustic * (0.3 + 0.7 * ny.max(0.))
                            + 0.075 * (1. - v).powi(4)))
                .min(0.94);
                let shaded = alpha + (1. - alpha) * shadow;
                let total = shaded + (1. - shaded) * light;
                let rgb = color.map(|c| {
                    ((c * alpha * (1. - shadow) * (1. - light) + 255. * light) / total.max(0.001))
                        as u8
                });
                im.pixel(left + i, top + j, rgb, total * coverage);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draw(s: &Settings, buf: &[[u8; 3]]) -> Image {
        let mut im = Image::blank(80, 32);
        Glass::new(s, buf, 32, 80).lens(&mut im, 0, 0, 80, 32, 16.);
        im
    }
    #[test]
    fn recovers_transmitted_colors_without_icon_feedback() {
        let mut overlay = Image::blank(60, 36);
        overlay.panel(0, 0, 60, 36, 0., [42, 25, 30], 0.65, false);
        overlay.panel(20, 0, 16, 36, 0., [255; 3], 1., false);
        let mut screen = Image::blank(60, 36);
        screen.panel(0, 0, 60, 36, 0., [145, 85, 200], 1., false);
        screen.blit(&overlay, 0, 0, 60, 36);
        let grid = remove_overlay(&screen.data, &overlay.data, 60, 36);
        assert_eq!(grid.len(), 20 * ROWS);
        for c in grid {
            assert!(c[0].abs_diff(145) < 3 && c[1].abs_diff(85) < 3 && c[2].abs_diff(200) < 3);
        }
        assert!(remove_overlay(&screen.data, &vec![255; screen.data.len()], 60, 36).is_empty());
    }
    #[test]
    fn lens_keeps_corners_clear_and_respects_diffusion() {
        let mut s = Settings {
            diffusion: 0,
            ..Settings::default()
        };
        let mut grid = [[0; 3]; 16 * ROWS];
        for row in 0..ROWS {
            grid[16 * row + 8] = [255, 0, 0];
        }
        assert_eq!(draw(&s, &grid).data, draw(&s, &[]).data);
        s.diffusion = 85;
        let im = draw(&s, &grid);
        assert_eq!(&im.data[..4], &[0; 4]);
        let red = |x: usize| im.data[(16 * 80 + x) * 4 + 2];
        assert!(red(34) > red(15));
        assert!(
            im.data
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|c| *c <= p[3]))
        );
    }
    #[test]
    fn reflections_follow_curvature_and_environment_height() {
        let s = Settings::default();
        let mut grid = [[0; 3]; 16 * ROWS];
        grid[..16].fill([255; 3]);
        let a = draw(&s, &grid);
        grid.reverse();
        assert_ne!(a.data, draw(&s, &grid).data);
        assert_ne!(a.data[11 * 4], a.data[68 * 4]);
    }
}
