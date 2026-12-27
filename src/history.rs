// Prism's own clipboard history. It is held in memory only, is gone when Prism
// exits, and leaves out anything its program marks as private.
use super::*;
use crate::paint::Image;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::System::{DataExchange::*, Memory::*};

const TEXT: u32 = 13;
const FILES: u32 = 15;
const PICTURE: u32 = 8;
const KEPT: usize = 25;
// Above this, one item is not worth holding on to.
const LARGEST: usize = 24 << 20;
// And this much for all of them together.
const BUDGET: usize = 64 << 20;

#[derive(Clone, PartialEq)]
pub struct Clip {
    format: u32,
    bytes: std::sync::Arc<Vec<u8>>,
}

impl Clip {
    pub fn is_files(&self) -> bool {
        self.format == FILES
    }
}

static CLIPS: Mutex<Vec<Clip>> = Mutex::new(Vec::new());
static RUNNING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn wide_text(bytes: &[u8]) -> Vec<u16> {
    bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect()
}

// Puts an item first, dropping an older copy of it and what no longer fits.
fn keep(clips: &mut Vec<Clip>, clip: Clip) {
    clips.retain(|c| *c != clip);
    clips.insert(0, clip);
    let mut total = 0;
    let mut n = 0;
    clips.retain(|c| {
        total += c.bytes.len();
        n += 1;
        n <= KEPT && total <= BUDGET
    });
}

unsafe fn private() -> bool {
    let named = |n: &str| RegisterClipboardFormatW(wide(n).as_ptr());
    if IsClipboardFormatAvailable(named("ExcludeClipboardContentFromMonitorProcessing")) != 0 {
        return true;
    }
    // An older mark that some password managers still set.
    if IsClipboardFormatAvailable(named("Clipboard Viewer Ignore")) != 0 {
        return true;
    }
    // A zero here asks history programs to leave the content alone.
    let may = named("CanIncludeInClipboardHistory");
    bytes(may).is_some_and(|b| b.iter().take(4).all(|&v| v == 0))
}

// The clipboard must already be open.
unsafe fn bytes(format: u32) -> Option<Vec<u8>> {
    if IsClipboardFormatAvailable(format) == 0 {
        return None;
    }
    let handle = GetClipboardData(format);
    if handle.is_null() {
        return None;
    }
    let size = GlobalSize(handle);
    if size == 0 || size > LARGEST {
        return None;
    }
    let data = GlobalLock(handle);
    if data.is_null() {
        return None;
    }
    let out = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
    GlobalUnlock(handle);
    Some(out)
}

// Other programs watching the clipboard often hold it just after a copy.
pub unsafe fn open(owner: HWND) -> bool {
    for _ in 0..8 {
        if OpenClipboard(owner) != 0 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    false
}

unsafe fn record(owner: HWND) {
    if !open(owner) {
        return;
    }
    let found = (!private())
        .then(|| {
            [FILES, TEXT, PICTURE]
                .into_iter()
                .find_map(|f| Some((f, bytes(f)?)))
        })
        .flatten();
    CloseClipboard();
    if let Some((format, data)) = found
        && !(format == TEXT && wide_text(&data).iter().take_while(|&&c| c != 0).count() == 0)
        && let Ok(mut clips) = CLIPS.lock()
    {
        keep(
            &mut clips,
            Clip {
                format,
                bytes: data.into(),
            },
        );
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => {
            if RUNNING.load(Ordering::Acquire) {
                record(hwnd);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

// On a thread of its own: a slow program can keep a read waiting.
unsafe fn run() {
    let class = wide("PrismClipboard");
    let instance = GetModuleHandleW(null());
    RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        ..zeroed()
    });
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        null(),
        0,
        0,
        0,
        0,
        0,
        HWND_MESSAGE,
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() || AddClipboardFormatListener(hwnd) == 0 {
        return;
    }
    WINDOW.store(hwnd as isize, Ordering::Release);
    // Switched off again while this was starting.
    if !RUNNING.load(Ordering::Acquire) {
        DestroyWindow(hwnd);
    }
    let mut msg: MSG = zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        DispatchMessageW(&msg);
    }
    WINDOW.store(0, Ordering::Release);
}

// Follows the clipboard, or stops and forgets.
pub unsafe fn watch(on: bool) {
    if RUNNING.swap(on, Ordering::AcqRel) == on {
        return;
    }
    if on {
        std::thread::spawn(|| unsafe { run() });
        return;
    }
    let hwnd = WINDOW.load(Ordering::Acquire) as HWND;
    if !hwnd.is_null() {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    clear();
}

pub fn list() -> Vec<Clip> {
    CLIPS.lock().map(|c| c.clone()).unwrap_or_default()
}

pub fn remove(at: usize) {
    if let Ok(mut clips) = CLIPS.lock()
        && at < clips.len()
    {
        clips.remove(at);
    }
}

pub fn clear() {
    if let Ok(mut clips) = CLIPS.lock() {
        clips.clear();
    }
}

// Puts an item back on the clipboard.
pub unsafe fn restore(clip: &Clip) -> bool {
    let owner = WINDOW.load(Ordering::Acquire) as HWND;
    if !open(owner) {
        return false;
    }
    EmptyClipboard();
    let memory = GlobalAlloc(GMEM_MOVEABLE, clip.bytes.len());
    let mut ok = false;
    if !memory.is_null() {
        let data = GlobalLock(memory);
        if !data.is_null() {
            std::ptr::copy_nonoverlapping(clip.bytes.as_ptr(), data.cast(), clip.bytes.len());
            GlobalUnlock(memory);
            ok = !SetClipboardData(clip.format, memory).is_null();
        }
        if !ok {
            GlobalFree(memory);
        }
    }
    CloseClipboard();
    ok
}

// The names in a copied list of files.
fn file_names(data: &[u8]) -> Vec<String> {
    let start = data
        .get(0..4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes) as usize;
    // Only the wide form, which everything current writes.
    if data.get(16..20).is_none_or(|w| w == [0; 4]) {
        return Vec::new();
    }
    wide_text(data.get(start..).unwrap_or_default())
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(|s| {
            let path = String::from_utf16_lossy(s);
            path.rsplit('\\').next().unwrap_or(&path).to_owned()
        })
        .collect()
}

// A small picture of a copied bitmap, for the common 24 and 32 bit kinds.
fn thumbnail(data: &[u8]) -> Option<(Image, i32, i32)> {
    let number = |at: usize| Some(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let header = number(0)? as usize;
    let (w, h) = (number(4)?, number(8)?);
    let bits = u16::from_le_bytes(data.get(14..16)?.try_into().ok()?) as usize;
    let compression = number(16)?;
    if w <= 0 || h == 0 || !(bits == 24 || bits == 32) || !(compression == 0 || compression == 3) {
        return None;
    }
    // A plain header with bit fields keeps its three masks after itself.
    let start = header
        + if compression == 3 && header == 40 {
            12
        } else {
            0
        };
    let stride = (w as usize * bits / 8).div_ceil(4) * 4;
    let tall = h.unsigned_abs() as i32;
    let tw = 96.min(w);
    let th = (tall as i64 * i64::from(tw) / i64::from(w)).clamp(1, 96) as i32;
    let mut image = Image::blank(tw, th);
    for y in 0..th {
        let row = (i64::from(y) * i64::from(tall) / i64::from(th)) as usize;
        // A positive height means the last row comes first.
        let row = if h > 0 { tall as usize - 1 - row } else { row };
        for x in 0..tw {
            let column = (i64::from(x) * i64::from(w) / i64::from(tw)) as usize;
            let at = start + row * stride + column * bits / 8;
            let p = data.get(at..at + 3)?;
            image.pixel(x, y, [p[2], p[1], p[0]], 1.);
        }
    }
    Some((image, w, tall))
}

// What the panel says about an item: its kind, a couple of lines and a picture.
pub fn describe(clip: &Clip) -> (String, Vec<String>, Option<Image>) {
    match clip.format {
        TEXT => {
            let units = wide_text(&clip.bytes);
            let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            let text = String::from_utf16_lossy(&units[..end.min(600)]);
            let lines = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(2)
                .map(String::from)
                .collect();
            ("Text".into(), lines, None)
        }
        FILES => {
            let names = file_names(&clip.bytes);
            let head = if names.len() == 1 {
                "File".into()
            } else {
                format!("{} files", names.len())
            };
            (head, names.into_iter().take(2).collect(), None)
        }
        _ => match thumbnail(&clip.bytes) {
            Some((image, w, h)) => (
                "Picture".into(),
                vec![format!("{w} \u{d7} {h}")],
                Some(image),
            ),
            None => ("Picture".into(), vec!["Copied image".into()], None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Clip {
        let bytes: Vec<u8> = t
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        Clip {
            format: TEXT,
            bytes: bytes.into(),
        }
    }

    #[test]
    fn newest_comes_first_once_and_old_ones_drop_off() {
        let mut clips = Vec::new();
        keep(&mut clips, text("a"));
        keep(&mut clips, text("b"));
        keep(&mut clips, text("a"));
        assert_eq!(clips.len(), 2);
        assert_eq!(describe(&clips[0]).1, ["a"]);
        for i in 0..40 {
            keep(&mut clips, text(&i.to_string()));
        }
        assert_eq!(clips.len(), KEPT);
        assert_eq!(describe(&clips[0]).1, ["39"]);
    }

    #[test]
    fn copied_files_and_pictures_are_described() {
        let mut files = vec![0u8; 20];
        files[0] = 20;
        files[16] = 1;
        files.extend(
            "C:\\a\\one.txt\0C:\\two\0\0"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        assert_eq!(file_names(&files), ["one.txt", "two"]);
        // One red pixel, 32 bits.
        let mut dib = vec![0u8; 40];
        (dib[0], dib[4], dib[8], dib[14]) = (40, 1, 1, 32);
        dib.extend([0, 0, 255, 0]);
        let (image, w, h) = thumbnail(&dib).unwrap();
        assert_eq!((w, h, image.data[2]), (1, 1, 255));
        assert!(thumbnail(&dib[..40]).is_none());
    }
}
