// Prism's volume pop-up, shown in place of Windows' one. It has a thread of its
// own, which also changes the volume, so a busy bar never delays a key press.
use super::menu::shaded;
use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicU32, Ordering},
};
use std::time::Instant;
use windows::Win32::{
    Media::Audio::{
        Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
        eRender,
    },
    System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
};

// Sizes before display scaling.
const WIDTH: f32 = 250.;
const HEIGHT: f32 = 52.;
const SHADE: f32 = 18.;
const GAP: f32 = 12.;
const SHOWN_MS: u128 = 1500;
const FADE_MS: u128 = 200;
const PRESS: u32 = WM_APP + 1;
const FADE: usize = 1;
// Looks for an audio device again while there is none.
const RETRY: usize = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Down,
    Up,
    Mute,
}

// What the bar tells the pop-up about itself.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    // The middle of the bar's inner edge, on screen.
    pub x: i32,
    pub y: i32,
    pub top: bool,
    pub glass: bool,
    pub surface: [u8; 3],
    pub accent: [u8; 3],
}

static PLACE: Mutex<Option<Place>> = Mutex::new(None);
// The pop-up's thread once it can change the volume, and 0 until then.
static THREAD: AtomicU32 = AtomicU32::new(0);

pub fn set_place(place: Place) {
    if let Ok(mut held) = PLACE.lock() {
        *held = Some(place);
    }
}

// Hands a key to the pop-up. False leaves the key to Windows.
pub fn press(key: Key) -> bool {
    let thread = THREAD.load(Ordering::Acquire);
    thread != 0 && unsafe { PostThreadMessageW(thread, PRESS, key as usize, 0) != 0 }
}

// Windows steps the volume by two, landing on even numbers.
fn step(level: u32, key: Key) -> u32 {
    match key {
        Key::Down => level.saturating_sub(1) / 2 * 2,
        Key::Up => (level / 2 * 2 + 2).min(100),
        Key::Mute => level,
    }
}

fn glyph(level: u32, muted: bool) -> &'static str {
    match level {
        _ if muted => "\u{e74f}",
        0 => "\u{e992}",
        1..34 => "\u{e993}",
        34..67 => "\u{e994}",
        _ => "\u{e995}",
    }
}

fn draw(level: u32, muted: bool, place: Place, f: &Fonts, k: f32) -> Image {
    let px = |n: f32| (n * k).round() as i32;
    let (w, h) = (px(WIDTH), px(HEIGHT));
    let white = [255; 3];
    let mut im = Image::blank(w, h);
    let alpha = if place.glass { 0.9 } else { 1. };
    im.panel(0, 0, w, h, h as f32 / 2., place.surface, alpha, place.glass);
    im.ink(
        &f.1,
        glyph(level, muted),
        px(30.),
        h / 2,
        18. * k,
        1.,
        white,
    );
    let (x, track, thick) = (px(56.), px(138.), px(6.));
    let y = h / 2 - thick / 2;
    im.panel(x, y, track, thick, thick as f32 / 2., white, 0.16, false);
    let filled = track * level as i32 / 100;
    if filled > 0 {
        let filled = filled.max(thick);
        let colour = if muted {
            [120, 123, 136]
        } else {
            crate::paint::readable(place.accent)
        };
        im.panel(x, y, filled, thick, thick as f32 / 2., colour, 1., false);
    }
    let number = level.to_string();
    let colour = if muted { [140, 143, 156] } else { white };
    im.ink(&f.0, &number, px(220.), h / 2, 16. * k, 1., colour);
    im
}

unsafe fn endpoint(devices: &IMMDeviceEnumerator) -> Option<IAudioEndpointVolume> {
    devices
        .GetDefaultAudioEndpoint(eRender, eMultimedia)
        .ok()?
        .Activate(CLSCTX_ALL, None)
        .ok()
}

// Carries out a key and returns the level and whether it is muted.
unsafe fn apply(devices: &IMMDeviceEnumerator, key: Key) -> Option<(u32, bool)> {
    let volume = endpoint(devices)?;
    let level = (volume.GetMasterVolumeLevelScalar().ok()? * 100.).round() as u32;
    let muted = volume.GetMute().ok()?.as_bool();
    let next = step(level, key);
    // Turning the volume up or down also ends mute, as it does in Windows.
    let mute = key == Key::Mute && !muted;
    if next != level {
        volume
            .SetMasterVolumeLevelScalar(next as f32 / 100., std::ptr::null())
            .ok()?;
    }
    if mute != muted {
        volume.SetMute(mute, std::ptr::null()).ok()?;
    }
    Some((next, mute))
}

struct Popup {
    hwnd: HWND,
    fonts: Fonts,
    image: Option<Image>,
    since: Instant,
}

impl Popup {
    unsafe fn show(&mut self, level: u32, muted: bool) {
        let Some(place) = PLACE.lock().ok().and_then(|p| *p) else {
            return;
        };
        let k = screens::dpi() as f32 / 96.;
        let picture = draw(level, muted, place, &self.fonts, k);
        self.image = Some(shaded(&picture, (SHADE * k).round() as i32, k));
        self.since = Instant::now();
        self.present(255);
        ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        SetTimer(self.hwnd, FADE, 30, None);
    }

    unsafe fn present(&self, alpha: u8) {
        let (Some(image), Some(place)) = (&self.image, PLACE.lock().ok().and_then(|p| *p)) else {
            return;
        };
        let k = screens::dpi() as f32 / 96.;
        let px = |n: f32| (n * k).round() as i32;
        let edge = if place.top {
            place.y + px(GAP) - px(SHADE)
        } else {
            place.y - px(GAP) - px(HEIGHT) - px(SHADE)
        };
        let at = Layout {
            x: place.x - image.w / 2,
            y: edge,
            w: image.w,
            h: image.h,
            buttons: vec![],
        };
        display_alpha(self.hwnd, &at, image, alpha);
    }

    unsafe fn tick(&mut self) {
        let past = self.since.elapsed().as_millis().saturating_sub(SHOWN_MS);
        if past >= FADE_MS {
            KillTimer(self.hwnd, FADE);
            ShowWindow(self.hwnd, SW_HIDE);
        } else if past > 0 {
            self.present((255 - past * 255 / FADE_MS) as u8);
        }
    }
}

unsafe fn run() {
    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
        return;
    }
    let devices: Option<IMMDeviceEnumerator> =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
    let Some(devices) = devices else {
        return;
    };
    let class = wide("PrismVolume");
    let instance = GetModuleHandleW(null());
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..zeroed()
    });
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
        class.as_ptr(),
        wide("Volume").as_ptr(),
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
    if hwnd.is_null() {
        return;
    }
    let mut popup = Popup {
        hwnd,
        fonts: Fonts::load(),
        image: None,
        since: Instant::now(),
    };
    let mut msg: MSG = zeroed();
    // Makes the queue exist before the thread is offered any keys.
    PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
    let id = GetCurrentThreadId();
    // Keys are taken only while there is a device to change. Without one they
    // go to Windows, and a slow timer keeps looking.
    let offer = |ready: bool| {
        THREAD.store(if ready { id } else { 0 }, Ordering::Release);
        if ready {
            KillTimer(hwnd, RETRY);
        } else {
            SetTimer(hwnd, RETRY, 3000, None);
        }
    };
    offer(endpoint(&devices).is_some());
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        if msg.hwnd.is_null() && msg.message == PRESS {
            let key = [Key::Down, Key::Up, Key::Mute][msg.wParam.min(2)];
            match apply(&devices, key) {
                Some((level, muted)) => popup.show(level, muted),
                None => offer(false),
            }
        } else if msg.message == WM_TIMER && msg.hwnd == hwnd {
            match msg.wParam {
                FADE => popup.tick(),
                RETRY if endpoint(&devices).is_some() => offer(true),
                _ => {}
            }
        } else {
            DispatchMessageW(&msg);
        }
    }
    THREAD.store(0, Ordering::Release);
}

pub fn start() {
    std::thread::spawn(|| unsafe { run() });
}

// Offscreen check.
pub fn preview(s: &Settings, f: &Fonts, path: &str) {
    let place = Place {
        x: 0,
        y: 0,
        top: false,
        glass: s.glass_enabled(),
        surface: s.surface(),
        accent: s.style.accent,
    };
    draw(46, false, place, f, 1.).save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_steps_by_two_and_stays_in_range() {
        assert_eq!((step(50, Key::Up), step(50, Key::Down)), (52, 48));
        assert_eq!((step(51, Key::Up), step(51, Key::Down)), (52, 50));
        assert_eq!((step(99, Key::Up), step(100, Key::Up)), (100, 100));
        assert_eq!((step(1, Key::Down), step(0, Key::Down)), (0, 0));
        assert_eq!(step(37, Key::Mute), 37);
    }

    #[test]
    #[ignore = "reads the real volume"]
    fn shows_the_volume() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let v = endpoint(&devices).unwrap();
            println!(
                "volume {} muted {}",
                (v.GetMasterVolumeLevelScalar().unwrap() * 100.).round(),
                v.GetMute().unwrap().as_bool()
            );
        }
    }
}
