use super::*;
use std::cell::RefCell;
use std::time::Instant;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE as Raw, HGLOBAL, HWND as Handle, POINTL},
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Memory::GMEM_MOVEABLE,
            Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
        },
    },
    core::{Ref, Result, implement},
};

#[derive(Default)]
struct State {
    targets: Vec<(RECT, HWND)>,
    files: bool,
    pending: Option<(HWND, Instant)>,
}
thread_local! {static STATE:RefCell<State>=RefCell::default();}
pub fn active() -> bool {
    STATE.with_borrow(|s| s.files)
}
pub unsafe fn update(l: &Layout, apps: &[App]) {
    let raise = STATE.with_borrow_mut(|s| {
        s.targets.clear();
        for &(item, x, w) in &l.buttons {
            if let Window(i) = item
                && !apps[i].hwnd.is_null()
            {
                s.targets.push((
                    RECT {
                        left: l.x + x,
                        right: l.x + x + w,
                        top: l.y,
                        bottom: l.y + l.h,
                    },
                    apps[i].hwnd,
                ));
            }
        }
        if let Some((h, since)) = s.pending
            && since.elapsed().as_millis() >= 480
            && s.targets.iter().any(|t| t.1 == h)
        {
            s.pending = None;
            return Some(h);
        }
        None
    });
    if let Some(h) = raise
        && IsWindow(h) != 0
        && h != GetForegroundWindow()
    {
        if IsIconic(h) != 0 {
            ShowWindowAsync(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
}
fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
fn clear() {
    STATE.with_borrow_mut(|s| {
        s.files = false;
        s.pending = None;
    });
}
unsafe fn over(pt: &POINTL, effect: *mut DROPEFFECT) -> Option<HWND> {
    let allowed = (*effect).0;
    *effect = DROPEFFECT_NONE;
    STATE.with_borrow_mut(|s| {
        if !s.files {
            return None;
        }
        let h = s
            .targets
            .iter()
            .find(|(r, _)| (r.left..r.right).contains(&pt.x) && (r.top..r.bottom).contains(&pt.y))
            .map(|t| t.1);
        if s.pending.map(|t| t.0) != h {
            s.pending = h.map(|v| (v, Instant::now()));
        }
        let wanted = if let Some(h) = h {
            if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_ACCEPTFILES == 0 {
                return None;
            }
            DROPEFFECT_COPY
        } else if allowed & DROPEFFECT_LINK.0 != 0 {
            DROPEFFECT_LINK
        } else {
            DROPEFFECT_COPY
        };
        if allowed & wanted.0 == 0 {
            return None;
        }
        *effect = wanted;
        Some(h.unwrap_or(null_mut()))
    })
}
#[implement(IDropTarget)]
struct Target {
    bar: usize,
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        clear();
        unsafe {
            let files = data
                .as_ref()
                .is_some_and(|d| d.QueryGetData(&format()).is_ok());
            STATE.with_borrow_mut(|s| s.files = files);
            over(pt, effect);
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            over(pt, effect);
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        clear();
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        unsafe {
            let target = over(pt, effect);
            clear();
            let wanted = *effect;
            *effect = DROPEFFECT_NONE;
            if let Some(target) = target
                && let Some(data) = data.as_ref()
            {
                let mut medium = data.GetData(&format())?;
                let copy = OleDuplicateData(Raw(medium.u.hGlobal.0), CF_HDROP, GMEM_MOVEABLE);
                ReleaseStgMedium(&mut medium);
                if !copy.0.is_null() {
                    let dest = if target.is_null() {
                        self.bar as HWND
                    } else {
                        target
                    };
                    if PostMessageW(dest, WM_DROPFILES, copy.0 as usize, 0) != 0 {
                        *effect = wanted;
                    } else {
                        let _ = GlobalFree(Some(HGLOBAL(copy.0)));
                    }
                }
            }
        }
        Ok(())
    }
}
pub struct Registration(HWND);
impl Registration {
    pub unsafe fn new(hwnd: HWND) -> Option<Self> {
        OleInitialize(None).ok()?;
        let target: IDropTarget = Target { bar: hwnd as usize }.into();
        if RegisterDragDrop(Handle(hwnd), &target).is_err() {
            OleUninitialize();
            return None;
        }
        Some(Self(hwnd))
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(Handle(self.0));
            OleUninitialize();
        }
    }
}

#[test]
fn ole_respects_copy_permission_and_target_bounds() {
    unsafe {
        let h = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!h.is_null());
        let registration = Registration::new(h).expect("register drop target");
        let l = Layout {
            x: -900,
            y: 10,
            w: 900,
            h: 30,
            buttons: vec![(Window(0), 30, 30)],
        };
        let apps = [App {
            hwnd: h,
            title: String::new(),
            path: String::new(),
            others: vec![],
        }];
        update(&l, &apps);
        STATE.with_borrow_mut(|s| s.files = true);
        let point = POINTL { x: -860, y: 22 };
        let mut effect = DROPEFFECT_MOVE;
        assert!(over(&point, &mut effect).is_none());
        assert_eq!(effect, DROPEFFECT_NONE);
        effect = DROPEFFECT_COPY;
        assert_eq!(over(&point, &mut effect), Some(h));
        assert_eq!(
            over(&POINTL { x: -840, y: 22 }, &mut effect),
            Some(null_mut())
        );
        clear();
        assert!(!active());
        {
            use windows::{
                Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
                core::PCWSTR,
            };
            let path = std::env::current_dir().unwrap().join("Cargo.toml");
            let file: IShellItem =
                SHCreateItemFromParsingName(PCWSTR(wide(&path.to_string_lossy()).as_ptr()), None)
                    .unwrap();
            let data: IDataObject = file.BindToHandler(None, &BHID_DataObject).unwrap();
            let target: IDropTarget = Target { bar: 0 }.into();
            let mut effect = DROPEFFECT_COPY;
            target
                .DragEnter(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
            assert!(active());
            target
                .Drop(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
            assert!(!active());
            assert_eq!(effect, DROPEFFECT_COPY);
            let mut msg = MSG::default();
            assert_ne!(
                PeekMessageW(&mut msg, h, WM_DROPFILES, WM_DROPFILES, PM_REMOVE),
                0
            );
            let transfer = msg.wParam as HDROP;
            let mut file_name = [0u16; 1024];
            let length = DragQueryFileW(transfer, 0, file_name.as_mut_ptr(), 1024) as usize;
            DragFinish(transfer);
            assert_eq!(
                String::from_utf16_lossy(&file_name[..length]),
                path.to_string_lossy()
            );
        }
        drop(registration);
        DestroyWindow(h);
    }
}
