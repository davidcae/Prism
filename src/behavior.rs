use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct AutoHide {
    away: Option<Instant>,
    hidden: bool,
}
impl AutoHide {
    pub fn update(&mut self, s: &Settings, l: &Layout, work: RECT, p: POINT, busy: bool) -> bool {
        let edge = if s.top { work.top } else { work.bottom - 1 };
        let distance = if s.top { p.y - edge } else { edge - p.y };
        let depth = if s.top {
            l.y + l.h - work.top
        } else {
            work.bottom - l.y
        };
        let inside = (l.x..l.x + l.w).contains(&p.x)
            && distance >= 0
            && distance < if self.hidden { 2 } else { depth + 5 };
        if !s.auto_hide || inside || busy {
            self.away = None;
            self.hidden = false;
        } else if self.away.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(650)
        {
            self.hidden = true;
        }
        self.hidden
    }
}
pub fn next(group: &App, active: HWND) -> &App {
    let n = group
        .members()
        .position(|a| a.hwnd == active)
        .map_or(0, |i| i + 1);
    group.members().nth(n).unwrap_or(group)
}
pub unsafe fn elevated(hwnd: HWND, s: &Settings, app: &App) {
    let target = s.launchers.get(&app.path).unwrap_or(&app.path);
    // Let the Windows shell handle consent and unsupported launchers.
    ShellExecuteW(
        hwnd,
        wide("runas").as_ptr(),
        wide(target).as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
}
pub fn clock(s: &Settings, t: SYSTEMTIME) -> String {
    if s.seconds {
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
    } else {
        format!("{:02}:{:02}", t.wHour, t.wMinute)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
}
pub unsafe fn power() -> Option<Battery> {
    use windows_sys::Win32::System::Power::*;
    let mut status = SYSTEM_POWER_STATUS::default();
    if GetSystemPowerStatus(&mut status) == 0
        || status.BatteryFlag & 128 != 0
        || status.BatteryLifePercent > 100
    {
        return None;
    }
    Some(Battery {
        percent: status.BatteryLifePercent,
        plugged: status.ACLineStatus == 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hide_requires_delay_and_correct_edge() {
        let area = RECT {
            right: 1920,
            bottom: 1080,
            ..Default::default()
        };
        for top in [true, false] {
            let s = Settings {
                auto_hide: true,
                top,
                ..Default::default()
            };
            let l = Layout::new(&s, area, 96, 5);
            let mut hide = AutoHide::default();
            let middle = POINT { x: 960, y: 540 };
            assert!(!hide.update(&s, &l, area, middle, false));
            hide.away = Some(Instant::now() - Duration::from_secs(1));
            assert!(hide.update(&s, &l, area, middle, false));
            assert!(hide.update(&s, &l, area, POINT { x: 960, y: l.y + 5 }, false));
            assert!(!hide.update(
                &s,
                &l,
                area,
                POINT {
                    x: 960,
                    y: if top { 0 } else { 1079 }
                },
                false
            ));
            hide.away = Some(Instant::now() - Duration::from_secs(1));
            assert!(!hide.update(&s, &l, area, middle, true));
        }
    }
    #[test]
    fn cycle_wraps_and_handles_another_active_app() {
        let app = |id: usize| App {
            hwnd: id as HWND,
            path: String::new(),
            title: String::new(),
            others: vec![],
        };
        let mut group = app(10);
        group.others = vec![app(20), app(30)];
        for (from, to) in [(0usize, 10usize), (10, 20), (20, 30), (30, 10)] {
            assert_eq!(next(&group, from as HWND).hwnd, to as HWND);
        }
    }
    #[test]
    fn clock_and_behavior_preferences_round_trip() {
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        let time = SYSTEMTIME {
            wHour: 9,
            wMinute: 7,
            wSecond: 2,
            ..Default::default()
        };
        assert_eq!(clock(&s, time), "09:07");
        assert!(s.tooltips && s.thumbnails && !s.auto_hide && !s.align_left);
        s.auto_hide = true;
        s.seconds = true;
        s.battery = Some(Battery {
            percent: 94,
            plugged: true,
        });
        let loaded: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(clock(&loaded, time), "09:07:02");
        assert!(loaded.auto_hide && loaded.battery.is_none());
    }
    #[test]
    fn power_and_clock_fit_across_layouts() {
        let mut s = Settings {
            seconds: true,
            align_left: true,
            ..Default::default()
        };
        for mode in [0, 1, 2] {
            s.select_style(mode);
            for width in [800, 1280, 1920] {
                for power in [
                    None,
                    Some(Battery {
                        percent: 100,
                        plugged: true,
                    }),
                ] {
                    s.battery = power;
                    let area = RECT {
                        right: width,
                        bottom: 1080,
                        ..Default::default()
                    };
                    let l = Layout::new(&s, area, 96, 60);
                    assert!(l.x >= 0 && l.x + l.w <= width);
                    assert!(
                        l.buttons
                            .windows(2)
                            .all(|pair| pair[0].1 + pair[0].2 <= pair[1].1)
                    );
                    assert_eq!(
                        l.buttons.iter().any(|b| b.0 == Item::Battery),
                        power.is_some()
                    );
                }
            }
        }
    }
}
