use super::*;
use std::time::Instant;

type Bounds = [i32; 4];
#[derive(Default)]
pub(super) struct Feedback {
    hot: Option<Bounds>,
    level: f32,
    last: Option<Instant>,
    pub(super) dirty: bool,
    pub(super) tap: Option<(Bounds, Instant)>,
}
impl Preferences {
    // Match the logical coordinates used by event() before applying DPI scaling.
    pub(super) fn target(&self, s: &Settings, x: i32, y: i32) -> Option<Bounds> {
        let hit = |a, b, w, h| {
            ((a..a + w).contains(&x) && (b..b + h).contains(&y)).then_some([a, b, w, h])
        };
        let grid = |a, b, dx, dy, w, h, cols, rows| {
            if x < a || y < b || x >= a + cols * dx || y >= b + rows * dy {
                return None;
            }
            hit(a + (x - a) / dx * dx, b + (y - b) / dy * dy, w, h)
        };
        if self.page != 5 {
            if y < 50 {
                let [x, y, w, h] = CAPTION;
                return grid(x, y, w, h, w, h, 3, 1);
            }
            if x < 194 {
                return grid(17, 123, 167, SIDE, 167, SIDE - 1, 1, PAGES.len() as i32)
                    .or_else(|| hit(20, 486, 155, 38))
                    .or_else(|| {
                        if self.page < 3 || self.page == GLASS {
                            grid(115, 406, 65, 36, 65, 35, 1, 2)
                        } else {
                            None
                        }
                    });
            }
            if self.page == 3 {
                return grid(216, 54, 123, 77, 115, 69, 4, 6);
            }
            if self.page == FILES && y < 490 {
                return files_page::bounds(&self.files, self.files_tab, x, y);
            }
            if y >= 490 {
                return hit(610, 493, 91, 36).or_else(|| {
                    if self.page == 4 {
                        hit(210, 490, 150, 38)
                    } else {
                        hit(520, 493, 88, 36)
                    }
                });
            }
            if self.page == 4 {
                return grid(358, 80, 70, 26, 69, 25, 3, 15)
                    .or_else(|| grid(580, 106, 33, 26, 33, 25, 1, 14))
                    .or_else(|| grid(613, 80, 33, 26, 33, 25, 1, 14))
                    .or_else(|| grid(653, 80, 51, 26, 51, 25, 1, 15));
            }
            if self.page == BEHAVIOR {
                return behavior_row(y)
                    .filter(|&row| behavior_applies(s, row))
                    .and_then(|row| hit(640, behavior_centre(row) - ROW / 2, 50, ROW));
            }
            for (i, row) in SLIDERS.iter().enumerate() {
                if self.page == page_of(i)
                    && enabled(s, i)
                    && let Some(r) = hit(389, row.0 - 16, 246, 33)
                {
                    return Some(r);
                }
            }
            let row = (y - 184) / 43;
            let top = 189 + row * 43;
            return match (self.page, row) {
                (0, 0) | (1, 0) => grid(392, top, 98, 33, 98, 33, 3, 1),
                (1, 1) => grid(392, top, 49, 33, 49, 33, 6, 1),
                (0, 3) => grid(392, top, 147, 33, 147, 33, 2, 1),
                (0, 4..=6) | (GLASS, 0) | (2, 0 | 1 | 5 | 6) => hit(640, top, 50, 33),
                _ => None,
            };
        }
        if x < 66 {
            return grid(10, 48, 46, 49, 46, 46, 1, 8);
        }
        if y < 45 {
            return grid(363, 3, 41, 41, 41, 41, 2, 1);
        }
        // Two buttons side by side along the bottom.
        let pair = |a, wa, b, wb| hit(a, 384, wa, 34).or_else(|| hit(b, 384, wb, 34));
        match self.hub.tab {
            HOME => grid(82, 157, 176, 76, 168, 68, 2, 2)
                .or_else(|| hit(82, 310, 344, 58))
                .or_else(|| pair(84, 164, 260, 164)),
            PLAYER => {
                let width = if s.style.meter { 260 } else { 376 };
                let center = 66 + width / 2;
                if self.media.timeline.as_ref().is_some_and(|t| t.seek)
                    && let Some(r) = hit(132, 301, width - 131, 26)
                {
                    return Some(r);
                }
                grid(center - 95, 370, 69, 52, 52, 52, 3, 1)
                    .or_else(|| hit(69, 328, 35, 40))
                    .or_else(|| hit(104, 328, width - 52, 40))
                    .or_else(|| hit(104, 418, width - 52, 22).filter(|_| self.media.app.is_some()))
            }
            MIXER => match self.hub.picking {
                // The back arrow's row, then one row for each device.
                Some(input) => {
                    let found = if input {
                        &self.media.info.inputs
                    } else {
                        &self.media.info.outputs
                    };
                    let shown = found.len().saturating_sub(self.hub.offset).min(DEVICES);
                    hit(82, 55, 344, 32).or_else(|| grid(82, 98, 344, 40, 344, 36, 1, shown as i32))
                }
                // The two device rows, then the mute button and slider of the
                // system and of each app.
                None => {
                    let apps = self.media.info.channels.len();
                    let shown = apps.saturating_sub(self.hub.offset).min(APPS) as i32;
                    hit(82, 55, 344, 32)
                        .or_else(|| hit(82, 93, 344, 32))
                        .or_else(|| hit(80, 129, 45, 41))
                        .or_else(|| hit(232, 129, 145, 41))
                        .or_else(|| grid(80, 201, 45, 47, 45, 41, 1, shown))
                        .or_else(|| grid(232, 201, 145, 47, 145, 41, 1, shown))
                }
            },
            DISPLAY => hit(84, 240, 164, 34)
                .or_else(|| hit(260, 240, 164, 34))
                .or_else(|| hit(84, 295, 164, 34))
                .or_else(|| hit(260, 295, 164, 34))
                .or_else(|| hit(130, 383, 248, 34)),
            NETWORK | BLUETOOTH => pair(85, 128, 229, 194),
            ACTIVITY => hit(149, 379, 210, 34),
            START if self.hub.power => hit(82, 55, 344, 32)
                .or_else(|| grid(82, 99, 344, 48, 344, 42, 1, crate::power::ALL.len() as i32)),
            START => {
                if (161..365).contains(&y) && (82..426).contains(&x) {
                    if self.hub.all || !self.hub.query.is_empty() {
                        let row = (y - 161) / 34;
                        return (self.hub.offset + (row as usize) < self.hub.results().len())
                            .then_some([82, 161 + 34 * row, 344, 34]);
                    }
                    let row = ((y - 161) / 99).min(1);
                    let col = ((x - 83) / 85).clamp(0, 3);
                    return (self.hub.offset + ((row * 4 + col) as usize) < s.pins.len())
                        .then_some([83 + col * 85, 161 + 99 * row, 85, 94]);
                }
                hit(82, 62, 344, 42)
                    .or_else(|| hit(317, 118, 108, 34))
                    .or_else(|| pair(82, 104, 192, 108))
                    .or_else(|| pair(306, 64, 376, 50))
            }
            _ => None,
        }
    }

    pub unsafe fn feedback(&mut self, s: &Settings) -> bool {
        let h = self.hwnd;
        if h.is_null() || self.opening.is_some() || IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
            return false;
        }
        let Some(base) = self.current.as_ref() else {
            return false;
        };
        let mut pt = POINT::default();
        let target = if GetCursorPos(&mut pt) != 0 && WindowFromPoint(pt) == h {
            ScreenToClient(h, &mut pt);
            self.target(
                s,
                (pt.x as f32 / self.scale).round() as i32,
                (pt.y as f32 / self.scale).round() as i32,
            )
        } else {
            None
        };
        let f = &mut self.feedback;
        let now = Instant::now();
        let speed = s.speed as f32 / 100.;
        let dt = f
            .last
            .replace(now)
            .map_or(0.016, |last| (now - last).as_secs_f32())
            .min(0.05);
        let old = (f.hot, f.level);
        if target.is_some() && target != f.hot {
            f.hot = target;
            f.level = 0.;
        }
        let goal = if target.is_some() { 1. } else { 0. };
        f.level = if s.animate {
            f.level + (goal - f.level) * (1. - (-dt * speed * 24.).exp())
        } else {
            goal
        };
        if (goal - f.level).abs() < 0.01 {
            f.level = goal;
            f.hot = target;
        }
        if f.tap.is_none() && old == (f.hot, f.level) && !(f.dirty && f.hot.is_some()) {
            return false;
        }
        f.dirty = false;
        let mut frame = base.clone();
        let accent = if s.rose {
            readable(s.style.accent)
        } else {
            ACCENT
        };
        let mut draw = |rect: Bounds, level: f32, pulse: f32| {
            let bounds = rect.map(|d| (d as f32 * self.scale).round() as i32);
            frame.highlight(
                bounds,
                15. * self.scale,
                accent,
                level,
                pulse * pulse,
                pulse,
                false,
            );
        };
        if let Some(rect) = f.hot {
            draw(rect, f.level, 0.);
        }
        if let Some((rect, t)) = f.tap {
            let pulse = 1. - (now - t).as_secs_f32() * speed / 0.30;
            if s.animate && pulse > 0. {
                draw(rect, 0., pulse);
            } else {
                f.tap = None;
            }
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r);
        display(
            h,
            &Layout {
                x: r.left,
                y: r.top,
                w: frame.w,
                h: frame.h,
                buttons: vec![],
            },
            &frame,
        );
        f.level != goal || f.tap.is_some()
    }
}
