// Changing files goes through Windows' own file operations, so progress, name
// conflicts and the Recycle Bin behave as they do everywhere else. What each
// one actually did is recorded, so it can be undone. The clipboard uses the
// format Windows Explorer reads and writes.
use super::{lock, zip};
use std::{
    cell::RefCell,
    ffi::OsString,
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Mutex, mpsc},
};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, POINT, WPARAM},
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        System::{Com::*, DataExchange::*, Memory::*, Ole::OleInitialize},
        UI::{Shell::*, WindowsAndMessaging::PostMessageW},
    },
    core::{HRESULT, PCWSTR, Ref, Result, implement, w},
};

const CF_HDROP: u32 = 15;
const COPY: u32 = 1;
const MOVE: u32 = 2;

// Something in the Recycle Bin: where its data sits, and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Binned {
    pub stored: PathBuf,
    pub original: PathBuf,
}
impl Binned {
    // The bin keeps a small "$I" record beside each "$R" item.
    fn record(&self) -> Option<PathBuf> {
        let name = self.stored.file_name()?.to_str()?;
        let rest = name.strip_prefix("$R")?;
        Some(self.stored.with_file_name(format!("$I{rest}")))
    }
}

#[derive(Clone, Debug)]
pub enum Undo {
    // Copies and new items go to the Recycle Bin.
    Remove(Vec<PathBuf>),
    // Moves and renames go back: (where it is now, where it was).
    Back(Vec<(PathBuf, PathBuf)>),
    Restore(Vec<Binned>),
}

#[derive(Clone, Debug)]
pub enum Op {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Delete {
        items: Vec<PathBuf>,
        forever: bool,
    },
    Rename {
        item: PathBuf,
        name: String,
    },
    NewFolder {
        parent: PathBuf,
        name: String,
    },
    NewFile {
        parent: PathBuf,
        name: String,
    },
    Zip {
        items: Vec<PathBuf>,
        folder: PathBuf,
    },
    Unzip {
        zip: PathBuf,
        to: PathBuf,
    },
    Restore(Vec<Binned>),
    Purge(Vec<Binned>),
    Undo(Undo),
}

impl Op {
    // A word for the menu: "Undo move".
    pub fn word(&self) -> &'static str {
        match self {
            Op::Copy { .. } => "copy",
            Op::Move { .. } => "move",
            Op::Delete { .. } => "delete",
            Op::Rename { .. } => "rename",
            Op::NewFolder { .. } => "new folder",
            Op::NewFile { .. } => "new file",
            Op::Zip { .. } => "compress",
            Op::Unzip { .. } => "extract",
            Op::Restore(_) => "restore",
            Op::Purge(_) | Op::Undo(_) => "change",
        }
    }

    // While locked to a test folder, everything touched must be inside it.
    pub fn allowed(&self) -> bool {
        let ok = |p: &Path| lock::allows(p);
        let all = |list: &[PathBuf]| list.iter().all(|p| ok(p));
        let back = |list: &[Binned]| list.iter().all(|b| ok(&b.original));
        match self {
            Op::Copy { from, to } | Op::Move { from, to } => ok(to) && all(from),
            Op::Delete { items, .. } => all(items),
            Op::Rename { item, name } => {
                ok(item) && item.parent().is_some_and(|p| ok(&p.join(name)))
            }
            Op::NewFolder { parent, name } | Op::NewFile { parent, name } => ok(&parent.join(name)),
            Op::Zip { items, folder } => ok(folder) && all(items),
            Op::Unzip { zip, to } => ok(zip) && ok(to),
            Op::Restore(items) | Op::Purge(items) => back(items),
            Op::Undo(Undo::Remove(items)) => all(items),
            Op::Undo(Undo::Back(pairs)) => pairs.iter().all(|(a, b)| ok(a) && ok(b)),
            Op::Undo(Undo::Restore(items)) => back(items),
        }
    }
}

fn wide(p: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    p.as_ref().encode_wide().chain([0]).collect()
}
unsafe fn item(path: &Path) -> Result<IShellItem> {
    SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None)
}
unsafe fn path_of(item: &IShellItem) -> Option<PathBuf> {
    let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = PathBuf::from(OsString::from_wide(raw.as_wide()));
    CoTaskMemFree(Some(raw.0.cast()));
    Some(path)
}

// What the operation did to each item that was asked for.
#[derive(Default)]
struct Record {
    // (before, after)
    pairs: Vec<(PathBuf, PathBuf)>,
    made: Vec<PathBuf>,
    binned: Vec<Binned>,
    // Destinations that already held something.
    occupied: Vec<PathBuf>,
    replaced: bool,
}

#[implement(IFileOperationProgressSink)]
struct Watch {
    // The items asked for; what is inside a folder is not recorded.
    wanted: Vec<PathBuf>,
    record: Rc<RefCell<Record>>,
}
impl Watch {
    fn asked(&self, item: &Ref<IShellItem>) -> Option<PathBuf> {
        let path = unsafe { path_of(item.as_ref()?) }?;
        self.wanted.contains(&path).then_some(path)
    }
    fn expect(&self, item: &Ref<IShellItem>, folder: &Ref<IShellItem>, name: &PCWSTR) {
        let Some(source) = self.asked(item) else {
            return;
        };
        let Some(folder) = folder.as_ref().and_then(|f| unsafe { path_of(f) }) else {
            return;
        };
        let name = if name.is_null() {
            source.file_name().map(OsString::from)
        } else {
            Some(OsString::from_wide(unsafe { name.as_wide() }))
        };
        if let Some(target) = name.map(|n| folder.join(n))
            && target.exists()
        {
            self.record.borrow_mut().occupied.push(target);
        }
    }
    fn done(&self, item: &Ref<IShellItem>, result: HRESULT, new: &Ref<IShellItem>) {
        let Some(source) = self.asked(item) else {
            return;
        };
        let Some(new) = new.as_ref().and_then(|f| unsafe { path_of(f) }) else {
            return;
        };
        if result.is_err() {
            return;
        }
        let mut record = self.record.borrow_mut();
        record.replaced |= record.occupied.contains(&new);
        record.made.push(new.clone());
        record.pairs.push((source, new));
    }
}
#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for Watch_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        self.done(&item, result, &new);
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        folder: Ref<IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.expect(&item, &folder, name);
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        self.done(&item, result, &new);
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        folder: Ref<IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.expect(&item, &folder, name);
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        self.done(&item, result, &new);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        result: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        if result.is_ok()
            && let Some(original) = self.asked(&item)
            && let Some(stored) = new.as_ref().and_then(|f| unsafe { path_of(f) })
        {
            self.record
                .borrow_mut()
                .binned
                .push(Binned { stored, original });
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        result: HRESULT,
        new: Ref<IShellItem>,
    ) -> Result<()> {
        if result.is_ok()
            && let Some(path) = new.as_ref().and_then(|f| unsafe { path_of(f) })
        {
            self.record.borrow_mut().made.push(path);
        }
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

// How an operation ended.
pub const CANCELLED: usize = 0;
pub const FINISHED: usize = 1;
pub const FAILED: usize = 2;

pub struct Outcome {
    pub status: usize,
    // How to take it back, if it can be.
    pub undo: Option<(&'static str, Undo)>,
    // What is now there, to select.
    pub made: Vec<PathBuf>,
    pub message: Option<String>,
}
impl Outcome {
    fn new(status: usize) -> Self {
        Self {
            status,
            undo: None,
            made: Vec::new(),
            message: None,
        }
    }
    fn failed(why: impl Into<String>) -> Self {
        Self {
            message: Some(why.into()),
            ..Self::new(FAILED)
        }
    }
}

fn status(result: Result<bool>) -> usize {
    match result {
        Ok(true) => FINISHED,
        Ok(false) => CANCELLED,
        // Cancelling can also be reported as an error.
        Err(e) if matches!(e.code().0 as u32, 0x8027_0000 | 0x8007_04c7) => CANCELLED,
        Err(_) => FAILED,
    }
}

// One run of Windows' file operation. True when everything asked was done.
unsafe fn shell_run(
    owner: HWND,
    flags: FILEOPERATION_FLAGS,
    wanted: Vec<PathBuf>,
    record: &Rc<RefCell<Record>>,
    add: impl FnOnce(&IFileOperation) -> Result<()>,
) -> Result<bool> {
    let fo: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    if !owner.0.is_null() {
        fo.SetOwnerWindow(owner)?;
    }
    fo.SetOperationFlags(flags)?;
    let watch: IFileOperationProgressSink = Watch {
        wanted,
        record: record.clone(),
    }
    .into();
    fo.Advise(&watch)?;
    add(&fo)?;
    fo.PerformOperations()?;
    Ok(!fo.GetAnyOperationsAborted()?.as_bool())
}

unsafe fn move_to(fo: &IFileOperation, from: &Path, to: &Path) -> Result<()> {
    let (Some(parent), Some(name)) = (to.parent(), to.file_name()) else {
        return Ok(());
    };
    let _ = std::fs::create_dir_all(parent);
    fo.MoveItem(
        &item(from)?,
        &item(parent)?,
        PCWSTR(wide(name).as_ptr()),
        None,
    )
}

// `quiet` shows no windows at all, which only the tests want.
pub unsafe fn perform(owner: HWND, op: &Op, quiet: bool) -> Outcome {
    if !op.allowed() {
        return Outcome::failed("Locked to a test folder: nothing was changed.");
    }
    let base = if quiet {
        FOF_NO_UI
    } else {
        FILEOPERATION_FLAGS(0)
    } | FOFX_SHOWELEVATIONPROMPT;
    let undoable = base | FOF_ALLOWUNDO | FOFX_ADDUNDORECORD;
    // Ask before destroying anything the Recycle Bin can't hold.
    let recycle = undoable | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING;
    let record = Rc::new(RefCell::new(Record::default()));
    let result = match op {
        Op::Copy { from, to } => {
            let mut flags = undoable;
            // Copying beside the original makes a second copy, not a conflict.
            if from.iter().any(|f| f.parent() == Some(to)) {
                flags |= FOF_RENAMEONCOLLISION;
            }
            shell_run(owner, flags, from.clone(), &record, |fo| {
                let dest = item(to)?;
                for f in from {
                    fo.CopyItem(&item(f)?, &dest, PCWSTR::null(), None)?;
                }
                Ok(())
            })
        }
        Op::Move { from, to } => shell_run(owner, undoable, from.clone(), &record, |fo| {
            let dest = item(to)?;
            for f in from {
                fo.MoveItem(&item(f)?, &dest, PCWSTR::null(), None)?;
            }
            Ok(())
        }),
        Op::Delete { items, forever } => {
            let flags = if *forever { base } else { recycle };
            shell_run(owner, flags, items.clone(), &record, |fo| {
                for f in items {
                    fo.DeleteItem(&item(f)?, None)?;
                }
                Ok(())
            })
        }
        Op::Rename { item: old, name } => {
            shell_run(owner, undoable, vec![old.clone()], &record, |fo| {
                fo.RenameItem(&item(old)?, PCWSTR(wide(name).as_ptr()), None)
            })
        }
        Op::NewFolder { parent, name } | Op::NewFile { parent, name } => {
            let kind = if matches!(op, Op::NewFolder { .. }) {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                FILE_ATTRIBUTE_NORMAL
            };
            let flags = undoable | FOF_RENAMEONCOLLISION;
            shell_run(owner, flags, Vec::new(), &record, |fo| {
                let name = wide(name);
                fo.NewItem(
                    &item(parent)?,
                    kind.0,
                    PCWSTR(name.as_ptr()),
                    PCWSTR::null(),
                    None,
                )
            })
        }
        Op::Zip { items, folder } => return zipped(zip::create(items, folder), "compress"),
        Op::Unzip { zip: file, to } => return zipped(zip::extract(file, to), "extract"),
        Op::Restore(items) | Op::Undo(Undo::Restore(items)) => {
            return restore(owner, base, items);
        }
        Op::Purge(items) => {
            let stored: Vec<PathBuf> = items.iter().map(|b| b.stored.clone()).collect();
            // Already confirmed, by name, before getting here.
            let done = shell_run(owner, base | FOF_NOCONFIRMATION, stored, &record, |fo| {
                for b in items {
                    fo.DeleteItem(&item(&b.stored)?, None)?;
                }
                Ok(())
            });
            for b in items {
                if !b.stored.exists()
                    && let Some(info) = b.record()
                {
                    let _ = std::fs::remove_file(info);
                }
            }
            done
        }
        Op::Undo(Undo::Remove(items)) => {
            let there: Vec<PathBuf> = items.iter().filter(|p| p.exists()).cloned().collect();
            shell_run(owner, recycle, there.clone(), &record, |fo| {
                for f in &there {
                    fo.DeleteItem(&item(f)?, None)?;
                }
                Ok(())
            })
        }
        Op::Undo(Undo::Back(pairs)) => {
            // Never onto something that has appeared since.
            let clear: Vec<&(PathBuf, PathBuf)> = pairs
                .iter()
                .filter(|(now, before)| {
                    let same = now.to_string_lossy().to_lowercase()
                        == before.to_string_lossy().to_lowercase();
                    now.exists() && (same || !before.exists())
                })
                .collect();
            if clear.len() != pairs.len() {
                return Outcome::failed("Can't undo: something has changed since.");
            }
            shell_run(owner, undoable, Vec::new(), &record, |fo| {
                for (now, before) in clear {
                    move_to(fo, now, before)?;
                }
                Ok(())
            })
        }
    };
    let mut out = Outcome::new(status(result));
    let record = record.take();
    let undo = match op {
        _ if record.replaced => None,
        Op::Copy { .. } | Op::NewFolder { .. } | Op::NewFile { .. } if !record.made.is_empty() => {
            Some(Undo::Remove(record.made.clone()))
        }
        Op::Move { .. } | Op::Rename { .. } if !record.pairs.is_empty() => Some(Undo::Back(
            record
                .pairs
                .iter()
                .map(|(a, b)| (b.clone(), a.clone()))
                .collect(),
        )),
        Op::Delete { forever: false, .. } if !record.binned.is_empty() => {
            Some(Undo::Restore(record.binned.clone()))
        }
        _ => None,
    };
    out.undo = undo.map(|u| (op.word(), u));
    out.made = record.made;
    out
}

fn zipped(result: std::result::Result<PathBuf, String>, word: &'static str) -> Outcome {
    match result {
        Ok(path) => Outcome {
            undo: Some((word, Undo::Remove(vec![path.clone()]))),
            made: vec![path],
            ..Outcome::new(FINISHED)
        },
        Err(why) => Outcome::failed(why),
    }
}

unsafe fn restore(owner: HWND, flags: FILEOPERATION_FLAGS, items: &[Binned]) -> Outcome {
    let record = Rc::new(RefCell::new(Record::default()));
    let result = shell_run(owner, flags, Vec::new(), &record, |fo| {
        for b in items {
            move_to(fo, &b.stored, &b.original)?;
        }
        Ok(())
    });
    let mut out = Outcome::new(status(result));
    for b in items {
        if !b.stored.exists() {
            if let Some(info) = b.record() {
                let _ = std::fs::remove_file(info);
            }
            out.made.push(b.original.clone());
        }
    }
    out
}

// Runs on its own thread so a long copy never freezes the window, then posts
// `done` once the result is waiting in the channel.
pub fn start(owner: isize, done: u32, tab: u64, op: Op, results: mpsc::Sender<(u64, Outcome)>) {
    std::thread::spawn(move || unsafe {
        let window = HWND(owner as *mut _);
        let _ = OleInitialize(None);
        let outcome = perform(window, &op, false);
        // Pasted files that have moved are no longer on the clipboard.
        if outcome.status == FINISHED
            && let Op::Move { from, .. } = &op
            && clipboard().is_some_and(|(held, cut)| cut && held.iter().all(|p| from.contains(p)))
        {
            clear_clipboard(window);
        }
        if results.send((tab, outcome)).is_ok() {
            let _ = PostMessageW(Some(window), done, WPARAM(0), LPARAM(0));
        }
    });
}

// While locked, files are cut and copied within this process only, so the
// user's clipboard is never touched.
static HELD: Mutex<Option<(Vec<PathBuf>, bool)>> = Mutex::new(None);

// DROPFILES: a small header, then each path and one extra terminator.
fn drop_list(paths: &[PathBuf]) -> Vec<u8> {
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        pt: POINT::default(),
        fNC: false.into(),
        fWide: true.into(),
    };
    let mut bytes = unsafe {
        std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<DROPFILES>())
    }
    .to_vec();
    for unit in paths.iter().flat_map(wide).chain([0]) {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

unsafe fn give(format: u32, bytes: &[u8]) -> bool {
    let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
        return false;
    };
    let target = GlobalLock(memory);
    if !target.is_null() {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len());
        let _ = GlobalUnlock(memory);
        // The clipboard owns the memory once it accepts it.
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_ok() {
            return true;
        }
    }
    let _ = GlobalFree(Some(memory));
    false
}
unsafe fn effect_format() -> u32 {
    RegisterClipboardFormatW(w!("Preferred DropEffect"))
}

pub unsafe fn copy_to_clipboard(owner: HWND, paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    if lock::on() {
        *HELD.lock().unwrap() = Some((paths.to_vec(), cut));
        return true;
    }
    if OpenClipboard(Some(owner)).is_err() {
        return false;
    }
    let effect = if cut { MOVE } else { COPY };
    let ok = EmptyClipboard().is_ok()
        && give(CF_HDROP, &drop_list(paths))
        && give(effect_format(), &effect.to_le_bytes());
    let _ = CloseClipboard();
    ok
}
unsafe fn clear_clipboard(owner: HWND) {
    if lock::on() {
        *HELD.lock().unwrap() = None;
    } else if OpenClipboard(Some(owner)).is_ok() {
        let _ = EmptyClipboard();
        let _ = CloseClipboard();
    }
}
pub unsafe fn clipboard_has_files() -> bool {
    if lock::on() {
        return HELD.lock().unwrap().is_some();
    }
    IsClipboardFormatAvailable(CF_HDROP).is_ok()
}

// Paths in a CF_HDROP handle, from the clipboard or a drag.
pub unsafe fn dropped_paths(handle: *mut core::ffi::c_void) -> Vec<PathBuf> {
    let drop = HDROP(handle);
    (0..DragQueryFileW(drop, u32::MAX, None))
        .map(|i| {
            let mut name = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
            let n = DragQueryFileW(drop, i, Some(&mut name)) as usize;
            PathBuf::from(OsString::from_wide(&name[..n]))
        })
        .collect()
}

// The files on the clipboard, and whether they were cut.
pub unsafe fn clipboard() -> Option<(Vec<PathBuf>, bool)> {
    if lock::on() {
        return HELD.lock().unwrap().clone();
    }
    if !clipboard_has_files() || OpenClipboard(None).is_err() {
        return None;
    }
    let mut paths = Vec::new();
    let mut cut = false;
    if let Ok(handle) = GetClipboardData(CF_HDROP) {
        paths = dropped_paths(handle.0);
    }
    if let Ok(handle) = GetClipboardData(effect_format()) {
        let memory = HGLOBAL(handle.0);
        let data = GlobalLock(memory);
        if !data.is_null() {
            cut = *data.cast::<u32>() & MOVE != 0;
            let _ = GlobalUnlock(memory);
        }
    }
    let _ = CloseClipboard();
    (!paths.is_empty()).then_some((paths, cut))
}

// Plain text, for "Copy as path".
pub unsafe fn copy_text(owner: HWND, text: &str) {
    const CF_UNICODETEXT: u32 = 13;
    if lock::on() || OpenClipboard(Some(owner)).is_err() {
        return;
    }
    let bytes: Vec<u8> = wide(text).iter().flat_map(|u| u.to_le_bytes()).collect();
    if EmptyClipboard().is_ok() {
        give(CF_UNICODETEXT, &bytes);
    }
    let _ = CloseClipboard();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_list_ends_each_path_and_the_list() {
        let bytes = drop_list(&[r"C:\a".into(), r"C:\b c".into()]);
        let start = size_of::<DROPFILES>();
        let units: Vec<u16> = bytes[start..]
            .chunks(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(String::from_utf16_lossy(&units), "C:\\a\0C:\\b c\0\0");
    }

    // Real file operations, without windows, inside a folder made for this.
    // What goes to the Recycle Bin on the way is brought back out.
    #[test]
    fn every_change_can_be_taken_back() {
        let root = std::env::temp_dir().join(format!("prism-files-test-{}", std::process::id()));
        std::fs::create_dir_all(root.join("into")).unwrap();
        // The long form of the name, as Windows reports it back.
        let root = root.canonicalize().unwrap();
        let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
        let first = root.join("a & b 履歴.txt");
        std::fs::write(&first, "hello").unwrap();
        unsafe {
            let _ = OleInitialize(None);
            let run = |op: Op| {
                let out = perform(HWND::default(), &op, true);
                assert_eq!(out.status, FINISHED, "{op:?}: {:?}", out.message);
                out
            };
            let undo = |out: Outcome| {
                let (word, undo) = out.undo.unwrap_or_else(|| panic!("nothing to undo"));
                assert_eq!(run(Op::Undo(undo)).status, FINISHED, "{word}");
            };
            let count = || std::fs::read_dir(&root).unwrap().count();
            // Beside the original: a second file, the first untouched.
            let copy = run(Op::Copy {
                from: vec![first.clone()],
                to: root.clone(),
            });
            assert_eq!(count(), 3);
            undo(copy);
            assert_eq!(count(), 2);
            let made = run(Op::NewFile {
                parent: root.clone(),
                name: "made.txt".into(),
            });
            assert!(root.join("made.txt").is_file());
            undo(made);
            assert!(!root.join("made.txt").exists());
            let renamed = run(Op::Rename {
                item: first.clone(),
                name: "renamed.txt".into(),
            });
            assert!(!first.exists() && root.join("renamed.txt").is_file());
            undo(renamed);
            assert!(first.is_file());
            let moved = run(Op::Move {
                from: vec![first.clone()],
                to: root.join("into"),
            });
            assert!(!first.exists());
            undo(moved);
            assert!(first.is_file());
            let deleted = run(Op::Delete {
                items: vec![first.clone()],
                forever: false,
            });
            assert!(!first.exists());
            undo(deleted);
            assert_eq!(std::fs::read_to_string(&first).unwrap(), "hello");
            // Something that has gone is a failure to report, not a cancel.
            let gone = Op::Rename {
                item: root.join("not there.txt"),
                name: "x".into(),
            };
            assert_eq!(perform(HWND::default(), &gone, true).status, FAILED);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
