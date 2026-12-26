// Prism's notification and clipboard panels: what goes in each list and what
// choosing something does.
use super::*;
use paint::list_panel::{Act, Content, Row, track};
use windows_sys::Win32::{
    Foundation::FILETIME, System::SystemInformation::GetSystemTimeAsFileTime,
};

// Where a panel opens for a button on the bar.
pub fn beside(l: &Layout, item: Item, top: bool) -> POINT {
    let (x, w) = l
        .buttons
        .iter()
        .find(|b| b.0 == item)
        .map_or((l.w - 80, 40), |b| (b.1, b.2));
    POINT {
        x: l.x + x + w / 2,
        y: if top { l.y + l.h + 8 } else { l.y - 8 },
    }
}

// Whether Windows could open it.
unsafe fn opened(path: &str) -> bool {
    let done = ShellExecuteW(
        null_mut(),
        null(),
        wide(path).as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    );
    done as isize > 32
}

unsafe fn paste() {
    for (key, flags) in [
        (VK_CONTROL as u8, 0),
        (b'V', 0),
        (b'V', KEYEVENTF_KEYUP),
        (VK_CONTROL as u8, KEYEVENTF_KEYUP),
    ] {
        keybd_event(key, 0, flags, 0);
    }
}

// What has been read so far: not yet, refused, or the notifications.
fn notice_content(found: Option<&Option<Vec<notices::Notice>>>) -> Content {
    let notices = found.and_then(|f| f.as_deref()).unwrap_or_default();
    let mut time = FILETIME::default();
    unsafe { GetSystemTimeAsFileTime(&mut time) };
    let now = (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime);
    Content {
        title: "Notifications",
        empty: match found {
            None => "Reading\u{2026}",
            Some(Some(_)) => "Nothing new",
            Some(None) => "Windows is not letting Prism read these",
        },
        footer: "Open Windows notification centre",
        rows: notices
            .iter()
            .map(|n| Row {
                head: format!("{}  \u{b7}  {}", n.app, notices::age(n.at, now)),
                lines: n.lines.iter().take(2).cloned().collect(),
                picture: None,
            })
            .collect(),
    }
}

pub unsafe fn notifications(owner: HWND, at: POINT, s: &Settings, fonts: &paint::Fonts) {
    // Reading takes a moment, so the panel opens first and fills in.
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(notices::list()));
    let mut found: Option<Option<Vec<notices::Notice>>> = None;
    let mut open = None;
    let content = notice_content(None);
    let chosen = track(owner, at, s, fonts, content, |act| {
        if act == Act::Tick {
            found = Some(receive.try_recv().ok()?);
            return Some(notice_content(found.as_ref()));
        }
        let shown = found.as_mut().and_then(|f| f.as_mut());
        match (act, shown) {
            (Act::Pick(i), Some(shown)) => {
                open = shown.get(i).map(|n| (n.id, n.source.clone()));
                return None;
            }
            (Act::Drop(i), Some(shown)) if i < shown.len() => {
                notices::dismiss(shown.remove(i).id);
            }
            (Act::Clear, Some(shown)) => {
                notices::clear();
                shown.clear();
            }
            (Act::Footer, _) => return None,
            _ => {}
        }
        Some(notice_content(found.as_ref()))
    });
    if chosen == Some(Act::Footer) {
        shortcut(b'N');
    }
    // Only a notification whose app really opened is dismissed. The others stay,
    // and Windows' own centre can still open them.
    if let Some((id, source)) = open {
        if !source.is_empty() && opened(&format!("shell:AppsFolder\\{source}")) {
            notices::dismiss(id);
        } else {
            shortcut(b'N');
        }
    }
}

fn clip_content(on: bool) -> Content {
    Content {
        title: "Clipboard",
        empty: if on {
            "Copy something and it shows up here"
        } else {
            "History is off in Prism Settings"
        },
        footer: if on {
            "Kept in memory until Prism exits"
        } else {
            "Open Prism Settings"
        },
        rows: history::list()
            .iter()
            .map(|c| {
                let (head, lines, picture) = history::describe(c);
                Row {
                    head,
                    lines,
                    picture,
                }
            })
            .collect(),
    }
}

pub unsafe fn clipboard(owner: HWND, at: POINT, s: &Settings, fonts: &paint::Fonts) {
    // Where the chosen item is to go.
    let target = GetForegroundWindow();
    let on = s.clipboard_history;
    let mut picked = None;
    let chosen = track(owner, at, s, fonts, clip_content(on), |act| match act {
        Act::Pick(i) => {
            picked = history::list().into_iter().nth(i);
            None
        }
        Act::Drop(i) => {
            history::remove(i);
            Some(clip_content(on))
        }
        Act::Clear => {
            history::clear();
            Some(clip_content(on))
        }
        // While history is on, the line at the bottom only says where it lives.
        Act::Footer if on => Some(clip_content(on)),
        Act::Footer => None,
        Act::Tick => None,
    });
    if chosen == Some(Act::Footer) {
        PostMessageW(owner, OPEN_BEHAVIOR, 0, 0);
    }
    // Files are only put back: pasting them would copy them into whatever folder
    // is in front.
    if let Some(clip) = picked
        && history::restore(&clip)
        && !clip.is_files()
        && target != owner
        && !target.is_null()
        && SetForegroundWindow(target) != 0
    {
        paste();
    }
}
