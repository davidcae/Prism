use super::*;

#[derive(Default, Clone, Copy)]
struct Spring {
    value: f32,
    speed: f32,
}
impl Spring {
    fn step(&mut self, goal: f32, dt: f32, frequency: f32, damping: f32) -> bool {
        let old = self.value;
        // Short substeps keep the spring stable after a slow frame or a modal menu.
        let steps = (dt * 240.).ceil().max(1.) as usize;
        let step = dt / steps as f32;
        for _ in 0..steps {
            self.speed += ((goal - self.value) * frequency * frequency
                - 2. * damping * frequency * self.speed)
                * step;
            self.value += self.speed * step;
        }
        if (self.value - goal).abs() < 0.001 && self.speed.abs() < 0.02 {
            self.value = goal;
            self.speed = 0.;
        }
        old != self.value || self.speed != 0.
    }
}
#[derive(Default, Clone)]
struct Button {
    size: f32,
    shift: f32,
    press: Spring,
    pulse: f32,
    hover: Spring,
    active: Spring,
}
#[derive(Default)]
pub struct Motion {
    buttons: Vec<Button>,
    pub focus: f32,
    pub focus_y: f32,
    pub selected: Option<usize>,
    pub gleam: f32,

    pressed: Option<usize>,
}
impl Motion {
    // A still pose for the offscreen preview.
    pub fn posed(count: usize, hovered: usize, pressed: usize) -> Self {
        let mut m = Self::default();
        m.buttons.resize(count, Button::default());
        if let Some(b) = m.buttons.get_mut(hovered) {
            b.hover.value = 1.;
        }
        if let Some(b) = m.buttons.get_mut(pressed) {
            b.hover.value = 1.;
            b.press.value = 1.;
        }
        m
    }
    pub fn down(&mut self, l: &Layout, item: Option<Item>) {
        self.pressed = l.buttons.iter().position(|b| Some(b.0) == item);
        if let Some(b) = self.pressed.and_then(|i| self.buttons.get_mut(i)) {
            b.press.value = b.press.value.max(0.38);
            b.press.speed = 12.;
        }
    }
    pub fn up(&mut self) {
        if let Some(b) = self.pressed.take().and_then(|i| self.buttons.get_mut(i)) {
            // Even a full click between two compositor frames should register.
            b.press.value = b.press.value.max(0.75);
            b.press.speed = 1.;
            b.pulse = 1.;
        }
    }
    pub fn step(&mut self, l: &Layout, s: &Settings, p: POINT, dt: f32) -> bool {
        let dt = dt.min(0.06);
        let hovered = self.hit(l, s, p);
        let visible = hovered.is_some() && s.magnify;
        let rate = s.speed as f32 / 100.;
        self.buttons.resize(l.buttons.len(), Button::default());
        let mut changed = false;
        // Exact exponential response, independent of mouse event and frame rates.
        let blend = 1. - (-dt * rate * 24.).exp();
        let inside = (l.x..l.x + l.w).contains(&p.x)
            && (l.y..l.y + l.h).contains(&p.y)
            && s.glass_enabled()
            && s.reflection_strength() > 0;
        let target = if inside {
            s.reflection_strength() as f32 / 100.
        } else {
            0.
        };
        let rate = if s.animate { blend } else { 1. };
        let old = (self.focus, self.focus_y, self.gleam);
        if inside {
            let x = (p.x - l.x) as f32;
            let y = (p.y - l.y) as f32 / l.h as f32;
            self.focus_y += (y - self.focus_y) * if self.gleam == 0. { 1. } else { rate };
            if (self.focus_y - y).abs() < 0.001 {
                self.focus_y = y;
            }
            self.focus += (x - self.focus) * if self.gleam == 0. { 1. } else { rate };
            if (x - self.focus).abs() < 0.1 {
                self.focus = x;
            }
        }
        self.gleam += (target - self.gleam) * rate;
        if (target - self.gleam).abs() < 0.001 {
            self.gleam = target;
        }
        changed |= old != (self.focus, self.focus_y, self.gleam);
        let rate = s.speed as f32 / 100.;
        for (i, (id, x, w)) in l.buttons.iter().enumerate() {
            let b = &mut self.buttons[i];
            let hover = if hovered == Some(*id) { 1. } else { 0. };
            let active = if self.selected == Some(i) { 1. } else { 0. };
            if !s.animate {
                changed |= b.hover.value != hover || b.active.value != active || b.pulse > 0.;
                *b = Button::default();
                b.hover.value = hover;
                b.active.value = active;
                continue;
            }
            changed |= b
                .hover
                .step(hover, dt, if hover > 0. { 31. } else { 21. } * rate, 0.84);
            changed |= b.active.step(active, dt, 23. * rate, 0.86);
            let distance = (p.x - l.x - x - w / 2) as f32 / l.h as f32;
            let peak = if visible && *id != Clock {
                s.zoom as f32 / 100.
            } else {
                0.
            };
            let target = peak * (-distance * distance * 1.65).exp();
            let shift = peak * distance * 0.52 * (-distance * distance * 0.8).exp();
            for (v, goal) in [(&mut b.size, target), (&mut b.shift, shift)] {
                let old = *v;
                *v += (goal - *v) * blend;
                if (*v - goal).abs() < 0.00015 {
                    *v = goal;
                }
                changed |= *v != old;
            }
            if b.pulse > 0. {
                b.pulse = (b.pulse - dt * rate / 0.36).max(0.);
                changed = true;
            }
            changed |= b.press.step(
                if self.pressed == Some(i) { 1. } else { 0. },
                dt,
                36. * rate,
                0.54,
            );
        }
        changed
    }
    pub fn pulse(&self, i: usize) -> f32 {
        self.buttons.get(i).map_or(0., |b| b.pulse)
    }
    pub fn feedback(&self, i: usize) -> (f32, f32, f32) {
        self.buttons.get(i).map_or((0., 0., 0.), |b| {
            (
                b.hover.value.clamp(0., 1.),
                b.press.value,
                b.active.value.clamp(0., 1.),
            )
        })
    }
    pub fn shift(&self, i: usize) -> f32 {
        self.buttons.get(i).map_or(0., |b| b.shift)
    }
    pub fn hit(&self, l: &Layout, s: &Settings, p: POINT) -> Option<Item> {
        if let Some(id) = l.hit(p) {
            return Some(id);
        }
        let dy = if s.top { p.y - l.y - l.h } else { l.y - p.y };
        if dy < 0 || dy > l.headroom(s) {
            return None;
        }
        l.buttons.iter().enumerate().find_map(|(i, &(id, x, w))| {
            let h = l.h as f32;
            let (scale, lift) = self.transform(i);
            let center = (l.x + x + w / 2) as f32 + h * self.shift(i);
            ((p.x as f32 - center).abs() < h * 0.32 * scale
                && (dy as f32) < h * (lift + 0.32 * scale - 0.44))
                .then_some(id)
        })
    }
    pub fn transform(&self, i: usize) -> (f32, f32) {
        let Some(b) = self.buttons.get(i) else {
            return (1., 0.);
        };
        let lift = b.size.clamp(0., 0.52);
        (
            1. + lift - 0.15 * b.press.value,
            lift * 0.34 - 0.055 * b.press.value,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn springs_settle_for_different_frame_rates() {
        for fps in [20, 60, 144] {
            let mut spring = Spring::default();
            for _ in 0..fps * 2 {
                spring.step(1., 1. / fps as f32, 26., 0.66);
                assert!((0.0..1.1).contains(&spring.value));
            }
            assert_eq!(spring.value, 1.);
            assert!(!spring.step(1., 0.016, 26., 0.66));
        }
    }
}
#[cfg(test)]
mod interaction {
    use super::*;
    #[test]
    fn feedback_fades_without_zoom_and_stops_when_disabled() {
        let mut s = Settings {
            magnify: false,
            ..Settings::default()
        };
        s.select_style(2);
        let l = Layout::new(
            &s,
            RECT {
                right: 1920,
                bottom: 1080,
                ..Default::default()
            },
            96,
            3,
        );
        let mut m = Motion::default();
        let p = POINT {
            x: l.x + l.buttons[0].1 + 12,
            y: l.y + 15,
        };
        m.selected = Some(0);
        m.step(&l, &s, p, 0.016);
        assert!(m.feedback(0).0 > 0. && m.feedback(0).0 < 1.);
        assert_eq!(m.transform(0).0, 1.);
        for _ in 0..100 {
            m.step(&l, &s, POINT { x: -1, y: -1 }, 0.016);
        }
        assert_eq!(m.feedback(0), (0., 0., 1.));
        m.down(&l, l.hit(p));
        m.up();
        assert!(m.step(&l, &s, p, 0.016));
        assert!(m.feedback(0).1 > 0.5 && m.pulse(0) > 0.8);
        for _ in 0..100 {
            m.step(&l, &s, p, 0.016);
        }
        assert_eq!(m.pulse(0), 0.);
        assert_eq!(m.feedback(0).1, 0.);
        s.animate = false;
        m.selected = None;
        m.step(&l, &s, p, 0.016);
        assert_eq!(m.feedback(0), (1., 0., 0.));
    }
    #[test]
    fn hover_press_and_motion_toggle() {
        let mut s = Settings::default();
        let l = Layout::new(
            &s,
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            96,
            0,
        );
        let mut m = Motion::default();
        let p = POINT {
            x: l.x + l.buttons[1].1 + l.buttons[1].2 / 2,
            y: l.y + 20,
        };
        for _ in 0..50 {
            m.step(&l, &s, p, 0.016);
        }
        assert!(m.transform(1).0 > m.transform(0).0 && m.transform(0).0 > 1.);
        m.down(&l, l.hit(p));
        for _ in 0..8 {
            m.step(&l, &s, p, 0.016);
        }
        assert!(m.transform(1).0 < 1.26);
        m.up();
        s.animate = false;
        m.step(&l, &s, p, 0.016);
        assert_eq!(m.transform(1), (1., 0.));
    }
}
