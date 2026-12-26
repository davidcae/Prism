// Prism's calendar: the time, the date and a month to look through.
use super::popup::{self, View};
use super::*;
use windows_sys::Win32::Globalization::{
    GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER,
};

// Sizes before display scaling.
const PAD: f32 = 12.;
const CELL: f32 = 40.;
const HEAD: f32 = 64.;
const MONTH: f32 = 34.;
const DAYS: f32 = 24.;
const WEEKS: usize = 6;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
// Monday first, which is how Windows numbers the first day of a week.
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn length(year: i32, month: u32) -> u32 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// The day of the week, with Monday as 0.
fn weekday(year: i32, month: u32, day: u32) -> usize {
    const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = year - i32::from(month < 3);
    let sunday = (y + y / 4 - y / 100 + y / 400 + SHIFT[month as usize - 1] + day as i32) % 7;
    (sunday as usize + 6) % 7
}

fn step(year: i32, month: u32, by: i32) -> (i32, u32) {
    let months = year * 12 + month as i32 - 1 + by;
    (months.div_euclid(12), months.rem_euclid(12) as u32 + 1)
}

// Six weeks covering a month: each day and whether it belongs to that month.
fn grid(year: i32, month: u32, first: usize) -> Vec<(u32, bool)> {
    let before = (weekday(year, month, 1) + 7 - first) % 7;
    let (py, pm) = step(year, month, -1);
    let last = length(py, pm);
    let days = length(year, month);
    (0..WEEKS * 7)
        .map(|i| {
            if i < before {
                (last - (before - 1 - i) as u32, false)
            } else {
                let day = (i - before) as u32 + 1;
                if day <= days {
                    (day, true)
                } else {
                    (day - days, false)
                }
            }
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Back,
    // The month's name, which returns to today.
    Today,
    Forward,
}

fn size(k: f32) -> (i32, i32) {
    let px = |n: f32| (n * k).round() as i32;
    (
        px(CELL) * 7 + 2 * px(PAD),
        2 * px(PAD) + px(HEAD) + px(MONTH) + px(DAYS) + px(CELL) * WEEKS as i32,
    )
}

fn spot(x: i32, y: i32, k: f32) -> Option<Spot> {
    let px = |n: f32| (n * k).round() as i32;
    let w = size(k).0;
    let top = px(PAD) + px(HEAD);
    if y < top || y >= top + px(MONTH) || x < px(PAD) || x >= w - px(PAD) {
        return None;
    }
    Some(if x >= w - px(PAD) - px(34.) {
        Spot::Forward
    } else if x >= w - px(PAD) - px(68.) {
        Spot::Back
    } else {
        Spot::Today
    })
}

struct Calendar {
    now: SYSTEMTIME,
    year: i32,
    month: u32,
    // The first day of the week, as the user's region has it.
    first: usize,
    hover: Option<Spot>,
    // Whether the clock is showing seconds, and so changes that often.
    seconds: bool,
}

impl Calendar {
    fn new(now: SYSTEMTIME, first: usize) -> Self {
        Self {
            now,
            year: i32::from(now.wYear),
            month: u32::from(now.wMonth),
            first,
            hover: None,
            seconds: false,
        }
    }

    fn turn(&mut self, by: i32) {
        (self.year, self.month) = step(self.year, self.month, by);
        self.year = self.year.clamp(1601, 9999);
    }

    fn today(&mut self) {
        self.year = i32::from(self.now.wYear);
        self.month = u32::from(self.now.wMonth);
    }
}

impl View for Calendar {
    fn title(&self) -> &'static str {
        "Calendar"
    }

    fn size(&self, k: f32) -> (i32, i32) {
        size(k)
    }

    fn draw(&self, s: &Settings, f: &Fonts, k: f32) -> Image {
        let px = |n: f32| (n * k).round() as i32;
        let (w, h) = size(k);
        let glass = s.glass_enabled();
        let white = [255; 3];
        let muted = [160, 163, 176];
        let faint = [95, 98, 110];
        let mut im = Image::blank(w, h);
        let alpha = if glass { 0.9 } else { 1. };
        im.panel(0, 0, w, h, 18. * k, [22, 23, 28], alpha, glass);
        // Text from the left edge; `ink` itself centres.
        let left = |im: &mut Image, t: &str, x: i32, y: i32, size: f32, colour| {
            let face = f.0.as_scaled(size * k);
            let wide: f32 = t.chars().map(|c| face.h_advance(face.glyph_id(c))).sum();
            let centre = x + (wide / 2.).round() as i32;
            im.ink(&f.0, t, centre, y, size * k, 1., colour);
        };
        let now = self.now;
        let x = px(PAD) + px(8.);
        let time = behavior::clock(s, now);
        left(&mut im, &time, x, px(PAD) + px(22.), 30., white);
        let date = format!(
            "{}, {} {}",
            WEEKDAYS[weekday(now.wYear.into(), now.wMonth.into(), now.wDay.into())],
            now.wDay,
            MONTHS[usize::from(now.wMonth.clamp(1, 12)) - 1]
        );
        left(&mut im, &date, x, px(PAD) + px(48.), 15., muted);

        let top = px(PAD) + px(HEAD);
        let middle = top + px(MONTH) / 2;
        let name = format!("{} {}", MONTHS[self.month as usize - 1], self.year);
        let colour = if self.hover == Some(Spot::Today) {
            s.style.accent.map(|v| v / 2 + 127)
        } else {
            white
        };
        left(&mut im, &name, x, middle, 17., colour);
        for (spot, glyph, at) in [
            (Spot::Back, "\u{e76b}", w - px(PAD) - px(51.)),
            (Spot::Forward, "\u{e76c}", w - px(PAD) - px(17.)),
        ] {
            if self.hover == Some(spot) {
                let side = px(28.);
                let (bx, by) = (at - side / 2, middle - side / 2);
                im.panel(bx, by, side, side, 9. * k, white, 0.1, false);
            }
            im.ink(&f.1, glyph, at, middle, 11. * k, 1., muted);
        }

        let names = top + px(MONTH) + px(DAYS) / 2;
        let column = |i: usize| px(PAD) + px(CELL) * i as i32 + px(CELL) / 2;
        for i in 0..7 {
            let day = &WEEKDAYS[(self.first + i) % 7][..2];
            im.ink(&f.0, day, column(i), names, 13. * k, 1., muted);
        }
        let start = top + px(MONTH) + px(DAYS);
        let showing_now = self.year == i32::from(now.wYear) && self.month == u32::from(now.wMonth);
        for (i, (day, inside)) in grid(self.year, self.month, self.first)
            .into_iter()
            .enumerate()
        {
            let cx = column(i % 7);
            let cy = start + px(CELL) * (i / 7) as i32 + px(CELL) / 2;
            if showing_now && inside && day == u32::from(now.wDay) {
                let side = px(32.);
                let (bx, by) = (cx - side / 2, cy - side / 2);
                let lit = crate::paint::readable(s.style.accent);
                im.panel(bx, by, side, side, side as f32 / 2., lit, 0.55, false);
            }
            let colour = if inside { white } else { faint };
            im.ink(&f.0, &day.to_string(), cx, cy, 15. * k, 1., colour);
        }
        im
    }

    fn point(&mut self, x: i32, y: i32, k: f32) -> bool {
        let under = spot(x, y, k);
        let changed = under != self.hover;
        self.hover = under;
        changed
    }

    fn click(&mut self, x: i32, y: i32, k: f32) -> bool {
        match spot(x, y, k) {
            Some(Spot::Back) => self.turn(-1),
            Some(Spot::Forward) => self.turn(1),
            Some(Spot::Today) => self.today(),
            None => {}
        }
        true
    }

    fn key(&mut self, key: u16) -> bool {
        match key {
            VK_LEFT | VK_PRIOR => self.turn(-1),
            VK_RIGHT | VK_NEXT => self.turn(1),
            VK_UP => self.turn(-12),
            VK_DOWN => self.turn(12),
            VK_HOME => self.today(),
            _ => {}
        }
        true
    }

    fn wheel(&mut self, up: bool) {
        self.turn(if up { -1 } else { 1 });
    }

    fn tick(&mut self) -> bool {
        let mut now = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut now) };
        let changed = now.wMinute != self.now.wMinute
            || now.wDay != self.now.wDay
            || (self.seconds && now.wSecond != self.now.wSecond);
        if changed {
            self.now = now;
        }
        changed
    }
}

unsafe fn first_day() -> usize {
    let mut day = 0u32;
    let got = GetLocaleInfoEx(
        null(),
        LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER,
        (&raw mut day).cast(),
        2,
    );
    if got > 0 { day as usize % 7 } else { 0 }
}

pub unsafe fn track(owner: HWND, at: POINT, s: &Settings, f: &Fonts) {
    let mut now = SYSTEMTIME::default();
    GetLocalTime(&mut now);
    let mut calendar = Calendar::new(now, first_day());
    calendar.seconds = s.seconds;
    popup::run(owner, at, s, f, &mut calendar);
}

// Offscreen check with a fixed date.
pub fn preview(s: &Settings, f: &Fonts, path: &str) {
    let now = SYSTEMTIME {
        wYear: 2026,
        wMonth: 6,
        wDay: 12,
        wHour: 9,
        wMinute: 41,
        ..Default::default()
    };
    Calendar::new(now, 0).draw(s, f, 1.).save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_fall_where_the_calendar_says() {
        // 1 January 2000 was a Saturday, 24 December 2026 a Thursday.
        assert_eq!(weekday(2000, 1, 1), 5);
        assert_eq!(weekday(2026, 12, 24), 3);
        assert_eq!(
            (length(2024, 2), length(2100, 2), length(2000, 2)),
            (29, 28, 29)
        );
        assert_eq!(step(2026, 12, 1), (2027, 1));
        assert_eq!(step(2026, 1, -1), (2025, 12));
        // December 2026 starts on a Tuesday.
        let monday = grid(2026, 12, 0);
        assert_eq!(monday[..3], [(30, false), (1, true), (2, true)]);
        assert_eq!((monday.len(), monday[41]), (42, (10, false)));
        let sunday = grid(2026, 12, 6);
        assert_eq!(sunday[..3], [(29, false), (30, false), (1, true)]);
    }

    #[test]
    fn the_month_row_has_back_today_and_forward() {
        let y = 12 + 64 + 10;
        let w = size(1.).0;
        assert_eq!(spot(30, y, 1.), Some(Spot::Today));
        assert_eq!(spot(w - 12 - 20, y, 1.), Some(Spot::Forward));
        assert_eq!(spot(w - 12 - 50, y, 1.), Some(Spot::Back));
        assert_eq!(spot(30, 20, 1.), None);
    }
}
