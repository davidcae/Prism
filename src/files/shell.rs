// The parts of Windows' shell that Files borrows: the Recycle Bin, network
// browsing, Windows' own right-click menu, dragging, thumbnails, and drives.
use super::{
    lock,
    model::{Entry, Location},
    ops,
};
use std::{
    cell::RefCell,
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::mpsc,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::{
            Com::*,
            Ole::{CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE},
        },
        UI::{
            Shell::{Common::ITEMIDLIST, *},
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, PCSTR, PCWSTR, PSTR, PWSTR},
};

fn wide(p: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    p.as_ref().encode_wide().chain([0]).collect()
}
unsafe fn take(raw: PWSTR) -> String {
    let text = String::from_utf16_lossy(raw.as_wide());
    CoTaskMemFree(Some(raw.0.cast()));
    text
}

// ---- Recycle Bin ----

// The record beside each deleted item: version, size, when, and where from.
fn parse_record(bytes: &[u8]) -> Option<(u64, u64, PathBuf)> {
    let number = |at: usize| {
        bytes
            .get(at..at + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    };
    let (version, size, deleted) = (number(0)?, number(8)?, number(16)?);
    let name = match version {
        1 => bytes.get(24..24 + 520)?,
        2 => {
            let length = u32::from_le_bytes(bytes.get(24..28)?.try_into().ok()?) as usize;
            bytes.get(28..28usize.checked_add(length.checked_mul(2)?)?)?
        }
        _ => return None,
    };
    let units: Vec<u16> = name
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|&u| u != 0)
        .collect();
    (!units.is_empty()).then(|| (size, deleted, PathBuf::from(OsString::from_wide(&units))))
}

// What the user has deleted, on every drive. Each entry's path is where its
// data sits; its note is the folder it came from.
pub fn recycle_bin() -> Vec<Entry> {
    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let bin = PathBuf::from(format!(r"{}:\$Recycle.Bin", letter as char));
        let Ok(users) = std::fs::read_dir(bin) else {
            continue;
        };
        // Other users' folders refuse to be read, so only ours is listed.
        for user in users.flatten() {
            let Ok(items) = std::fs::read_dir(user.path()) else {
                continue;
            };
            for item in items.flatten() {
                let name = item.file_name();
                let Some(rest) = name.to_str().and_then(|n| n.strip_prefix("$I")) else {
                    continue;
                };
                let stored = item.path().with_file_name(format!("$R{rest}"));
                let Ok(data) = std::fs::symlink_metadata(&stored) else {
                    continue;
                };
                let Some((size, deleted, original)) = std::fs::read(item.path())
                    .ok()
                    .and_then(|b| parse_record(&b))
                else {
                    continue;
                };
                // A locked run shows only what came from its own folder.
                if !lock::allows(&original) {
                    continue;
                }
                let (Some(name), Some(parent)) = (original.file_name(), original.parent()) else {
                    continue;
                };
                out.push(Entry {
                    name: name.to_string_lossy().into_owned(),
                    path: stored,
                    dir: data.is_dir(),
                    size,
                    modified: deleted,
                    note: Some(parent.to_string_lossy().into_owned()),
                    ..Default::default()
                });
            }
        }
    }
    out
}

// ---- Network ----

unsafe fn children(folder: &IShellItem) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
        return out;
    };
    loop {
        let mut next = [None];
        let mut got = 0;
        if items.Next(&mut next, Some(&mut got)).is_err() || got == 0 {
            break;
        }
        let Some(item) = next[0].take() else { break };
        let (Ok(name), Ok(path)) = (
            item.GetDisplayName(SIGDN_NORMALDISPLAY),
            item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING),
        ) else {
            continue;
        };
        out.push((take(name), take(path)));
    }
    out
}

// Computers on the network, or one computer's shared folders.
pub unsafe fn network(location: &Location) -> Result<Vec<Entry>, String> {
    let folder: windows::core::Result<IShellItem> = match location {
        Location::Server(name) => {
            SHCreateItemFromParsingName(PCWSTR(wide(format!(r"\\{name}")).as_ptr()), None)
        }
        _ => SHGetKnownFolderItem(&FOLDERID_NetworkFolder, KF_FLAG_DEFAULT, None),
    };
    let folder = folder.map_err(|_| "That computer can't be reached.".to_string())?;
    let mut out: Vec<Entry> = children(&folder)
        .into_iter()
        // Media servers and printers are listed here too; only folders open.
        .filter(|(_, path)| path.starts_with(r"\\"))
        .map(|(name, path)| Entry {
            name,
            path: path.into(),
            dir: true,
            note: Some(if matches!(location, Location::Server(_)) {
                "Shared folder".into()
            } else {
                "Computer".into()
            }),
            ..Default::default()
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    Ok(out)
}

// ---- Windows' own right-click menu ----

thread_local! {
    // Its submenus are filled and drawn by whoever added them.
    static OPEN_MENU: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

pub unsafe fn menu_message(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let _ = hwnd;
    if !matches!(
        msg,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    ) {
        return None;
    }
    let menu = OPEN_MENU.with_borrow(|m| m.clone())?;
    if let Ok(menu) = menu.cast::<IContextMenu3>() {
        let mut result = LRESULT(0);
        menu.HandleMenuMsg2(msg, w, l, Some(&mut result)).ok()?;
        return Some(result);
    }
    menu.cast::<IContextMenu2>()
        .ok()?
        .HandleMenuMsg(msg, w, l)
        .ok()?;
    Some(LRESULT(0))
}

struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}
unsafe fn pidl(path: &Path) -> Option<Pidl> {
    let mut out = std::ptr::null_mut();
    SHParseDisplayName(PCWSTR(wide(path).as_ptr()), None, &mut out, 0, None).ok()?;
    Some(Pidl(out))
}

// The menu for items that share a folder.
unsafe fn items_menu(owner: HWND, paths: &[PathBuf]) -> Option<IContextMenu> {
    let parent = paths.first()?.parent();
    let full: Vec<Pidl> = paths
        .iter()
        .filter(|p| p.parent() == parent)
        .filter_map(|p| pidl(p))
        .collect();
    let mut folder: Option<IShellFolder> = None;
    let mut last = Vec::new();
    for item in &full {
        let mut child = std::ptr::null_mut();
        let bound: IShellFolder = SHBindToParent(item.0, Some(&mut child)).ok()?;
        folder.get_or_insert(bound);
        last.push(child as *const ITEMIDLIST);
    }
    folder?.GetUIObjectOf(owner, &last, None).ok()
}
// The menu for the empty space in a folder, with "New" and the like.
unsafe fn background_menu(owner: HWND, folder: &Path) -> Option<IContextMenu> {
    let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide(folder).as_ptr()), None).ok()?;
    let folder: IShellFolder = item.BindToHandler(None, &BHID_SFObject).ok()?;
    folder.CreateViewObject(owner).ok()
}

unsafe fn invoke(owner: HWND, menu: &IContextMenu, verb: PCSTR, at: POINT) {
    let info = CMINVOKECOMMANDINFOEX {
        cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: CMIC_MASK_PTINVOKE,
        hwnd: owner,
        lpVerb: verb,
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: at,
        ..Default::default()
    };
    let _ = menu.InvokeCommand((&raw const info).cast());
}

// Runs one of an item's own verbs, such as "eject".
pub unsafe fn verb(owner: HWND, path: &Path, verb: PCSTR) {
    if lock::on() {
        return;
    }
    let Some(menu) = items_menu(owner, &[path.to_path_buf()]) else {
        return;
    };
    let Ok(popup) = CreatePopupMenu() else { return };
    if menu
        .QueryContextMenu(popup, 0, 1, 0x7fff, CMF_NORMAL)
        .is_ok()
    {
        invoke(owner, &menu, verb, POINT::default());
    }
    let _ = DestroyMenu(popup);
}

// Shows Windows' menu. Commands that Files does itself are handed back by
// name so they can be undone; everything else is Windows' to carry out.
pub unsafe fn windows_menu(
    owner: HWND,
    items: &[PathBuf],
    folder: Option<&Path>,
    rename: bool,
    at: POINT,
) -> Option<String> {
    let menu = match folder {
        Some(folder) => background_menu(owner, folder)?,
        None => items_menu(owner, items)?,
    };
    let popup = CreatePopupMenu().ok()?;
    let mut chosen = 0;
    if menu
        .QueryContextMenu(
            popup,
            0,
            1,
            0x7fff,
            // Only what is in the list can be renamed in place.
            CMF_NORMAL | if rename { CMF_CANRENAME } else { 0 },
        )
        .is_ok()
    {
        OPEN_MENU.set(Some(menu.clone()));
        chosen = TrackPopupMenuEx(
            popup,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            at.x,
            at.y,
            owner,
            None,
        )
        .0;
        OPEN_MENU.set(None);
    }
    let mut ours = None;
    if chosen > 0 {
        let id = chosen as usize - 1;
        let mut name = [0u16; 128];
        let verb = menu
            .GetCommandString(
                id,
                GCS_VERBW,
                None,
                PSTR(name.as_mut_ptr().cast()),
                name.len() as u32,
            )
            .ok()
            .map(|()| {
                let end = name.iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf16_lossy(&name[..end]).to_lowercase()
            })
            .unwrap_or_default();
        if matches!(
            verb.as_str(),
            "delete" | "rename" | "cut" | "copy" | "paste"
        ) {
            ours = Some(verb);
        } else if !lock::on() {
            invoke(owner, &menu, PCSTR(id as *const u8), at);
        }
    }
    let _ = DestroyMenu(popup);
    ours
}

// ---- Dragging ----

// Windows runs the drag until the button is let go. Whatever takes the files
// does the moving or copying; nothing is deleted here.
pub unsafe fn drag_out(owner: HWND, paths: &[PathBuf], movable: bool) {
    if paths.iter().any(|p| !lock::allows(p)) {
        return;
    }
    let Some(data) = data_object(paths) else {
        return;
    };
    let _ = SHDoDragDrop(
        Some(owner),
        &data,
        None,
        DROPEFFECT(
            DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0 | if movable { DROPEFFECT_MOVE.0 } else { 0 },
        ),
    );
}

// Windows' own description of some files, as a drag or the clipboard holds it.
pub unsafe fn data_object(paths: &[PathBuf]) -> Option<IDataObject> {
    let ids: Vec<Pidl> = paths.iter().filter_map(|p| pidl(p)).collect();
    let pointers: Vec<*const ITEMIDLIST> = ids.iter().map(|p| p.0 as *const _).collect();
    let array = SHCreateShellItemArrayFromIDLists(&pointers).ok()?;
    array.BindToHandler(None, &BHID_DataObject).ok()
}

// The files being dragged over the window.
pub unsafe fn dragged(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    let Ok(mut medium) = data.GetData(&format) else {
        return Vec::new();
    };
    let paths = ops::dropped_paths(medium.u.hGlobal.0);
    windows::Win32::System::Ole::ReleaseStgMedium(&mut medium);
    paths
}

// ---- Thumbnails and text previews ----

pub enum Wanted {
    Picture {
        path: PathBuf,
        size: i32,
        icon_only: bool,
    },
    Text(PathBuf),
}
pub enum Made {
    // Pixels as premultiplied BGRA, top row first.
    Picture {
        path: PathBuf,
        size: i32,
        pixels: Option<(i32, i32, Vec<u8>)>,
    },
    Text(PathBuf, String),
}

unsafe fn pixels(bitmap: HBITMAP) -> Option<(i32, i32, Vec<u8>)> {
    let mut shape = BITMAP::default();
    if GetObjectW(
        bitmap.into(),
        size_of::<BITMAP>() as i32,
        Some((&raw mut shape).cast()),
    ) == 0
    {
        return None;
    }
    let (w, h) = (shape.bmWidth, shape.bmHeight.abs());
    if w <= 0 || h <= 0 || w > 2048 || h > 2048 {
        return None;
    }
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut data = vec![0u8; (w * h * 4) as usize];
    let dc = CreateCompatibleDC(None);
    let rows = GetDIBits(
        dc,
        bitmap,
        0,
        h as u32,
        Some(data.as_mut_ptr().cast()),
        &mut info,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(dc);
    if rows == 0 {
        return None;
    }
    // Pictures without transparency come back with it all set to zero.
    if data.chunks_exact(4).all(|p| p[3] == 0) {
        data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Some((w, h, data))
}

unsafe fn picture(path: &Path, size: i32, icon_only: bool) -> Option<(i32, i32, Vec<u8>)> {
    let item: IShellItemImageFactory =
        SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None).ok()?;
    let flags = if icon_only {
        SIIGBF_ICONONLY
    } else {
        SIIGBF_RESIZETOFIT
    };
    let bitmap = item.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
    let out = pixels(bitmap);
    let _ = DeleteObject(bitmap.into());
    out
}

// The start of a text file, or nothing if it doesn't look like text.
fn text_of(path: &Path) -> String {
    use std::io::Read;
    let mut bytes = Vec::new();
    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    if file.take(8192).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    let text = if bytes.starts_with(&[0xff, 0xfe]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.contains(&0) {
        return String::new();
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    text.trim_start_matches('\u{feff}').to_string()
}

// Reads files on a second thread. The newest request goes first, since it is
// what is on screen.
pub fn previewer(window: isize, message: u32) -> (mpsc::Sender<Wanted>, mpsc::Receiver<Made>) {
    let (ask, asked) = mpsc::channel::<Wanted>();
    let (answer, answers) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut waiting = Vec::new();
        loop {
            if waiting.is_empty() {
                let Ok(next) = asked.recv() else { break };
                waiting.push(next);
            }
            waiting.extend(asked.try_iter());
            let made = match waiting.pop() {
                Some(Wanted::Picture {
                    path,
                    size,
                    icon_only,
                }) => Made::Picture {
                    pixels: picture(&path, size, icon_only),
                    path,
                    size,
                },
                Some(Wanted::Text(path)) => {
                    let text = text_of(&path);
                    Made::Text(path, text)
                }
                None => continue,
            };
            if answer.send(made).is_err() {
                break;
            }
            let _ = PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    });
    (ask, answers)
}

// ---- Drives ----

// Opens Windows' own format window, which asks before doing anything.
pub unsafe fn format(owner: HWND, drive: &Path) {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let Some(letter) = drive.to_str().and_then(|d| d.chars().next()) else {
        return;
    };
    if lock::on() || system.starts_with(letter.to_ascii_uppercase()) {
        return;
    }
    let number = u32::from(letter.to_ascii_uppercase()).saturating_sub(u32::from('A'));
    SHFormatDrive(owner, number, SHFMT_ID_DEFAULT, SHFMT_OPT(0));
}
pub unsafe fn empty_bin(owner: HWND) {
    if !lock::on() {
        // Windows asks for confirmation itself.
        let _ = SHEmptyRecycleBinW(Some(owner), PCWSTR::null(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recycle_record_says_what_was_deleted_and_from_where() {
        let mut bytes = Vec::new();
        for n in [2u64, 1234, 999] {
            bytes.extend(n.to_le_bytes());
        }
        let name: Vec<u16> = "C:\\a\\b.txt\0".encode_utf16().collect();
        bytes.extend((name.len() as u32).to_le_bytes());
        bytes.extend(name.iter().flat_map(|u| u.to_le_bytes()));
        assert_eq!(
            parse_record(&bytes),
            Some((1234, 999, PathBuf::from(r"C:\a\b.txt")))
        );
        assert_eq!(parse_record(&bytes[..30]), None);
        bytes[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(parse_record(&bytes), None);
    }
}
