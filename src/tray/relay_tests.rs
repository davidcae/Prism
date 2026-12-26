use super::*;

fn call(what: u32, flags: u32, tip: &str) -> Vec<u8> {
    let mut data = vec![0u8; 964];
    let mut put = |at: usize, v: u32| data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(4, what);
    put(12, 0x1234);
    put(16, 7);
    put(20, flags);
    put(24, 0x8001);
    put(808, 4);
    for (i, unit) in tip.encode_utf16().enumerate() {
        data[32 + 2 * i..34 + 2 * i].copy_from_slice(&unit.to_le_bytes());
    }
    data
}

#[test]
fn icons_are_added_changed_and_removed() {
    let mut icons = Vec::new();
    let mut take = |what, flags, tip| {
        let m = parse(&call(what, flags, tip)).unwrap();
        let shows = apply(&mut icons, &m, true, |_| None);
        (shows, icons.clone())
    };
    let (shows, list) = take(NIM_ADD, NIF_MESSAGE | NIF_TIP, "One");
    assert!(shows);
    assert_eq!((list[0].callback, list[0].tip.as_str()), (0x8001, "One"));
    // A change without a tip keeps the old one.
    let (_, list) = take(NIM_MODIFY, 0, "");
    assert_eq!((list.len(), list[0].tip.as_str()), (1, "One"));
    let (_, list) = take(NIM_SETVERSION, 0, "");
    assert_eq!(list[0].version, 4);
    let (shows, list) = take(NIM_DELETE, 0, "");
    assert!(shows && list.is_empty());
    assert!(!take(NIM_DELETE, 0, "").0);
}

#[test]
fn a_guid_icon_keeps_its_window_and_refused_changes_add_nothing() {
    let mut icons = Vec::new();
    let mut add = parse(&call(NIM_ADD, NIF_GUID, "")).unwrap();
    add.guid = [9; 16];
    apply(&mut icons, &add, true, |_| None);
    let mut change = parse(&call(NIM_MODIFY, NIF_GUID, "")).unwrap();
    (change.guid, change.window, change.id) = ([9; 16], 0, 0);
    apply(&mut icons, &change, true, |_| None);
    assert_eq!((icons.len(), icons[0].window, icons[0].id), (1, 0x1234, 7));
    let gone = parse(&call(NIM_MODIFY, 0, "")).unwrap();
    assert!(!apply(&mut Vec::new(), &gone, false, |_| None));
}

#[test]
fn a_short_or_empty_call_is_left_alone() {
    assert!(parse(&[]).is_none());
    assert!(parse(&[0; 20]).is_none());
    // The oldest programs send no more than the callback and icon.
    let short = parse(&call(NIM_ADD, NIF_MESSAGE, "")[..32]).unwrap();
    assert_eq!((short.callback, short.version), (0x8001, 0));
    assert!(short.tip.is_empty());
}

#[test]
fn presses_follow_each_icon_version() {
    let at = POINT { x: 100, y: 40 };
    assert_eq!(pack(0, 7, WM_LBUTTONUP, at), (7, WM_LBUTTONUP as LPARAM));
    let (w, l) = pack(4, 7, WM_CONTEXTMENU, at);
    assert_eq!(w, 100 | (40 << 16));
    assert_eq!(l as u32, WM_CONTEXTMENU | (7 << 16));
    assert_eq!(events(Press::Left, 0), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
    assert_eq!(events(Press::Right, 4).last(), Some(&WM_CONTEXTMENU));
    assert_eq!(events(Press::Left, 3).last(), Some(&NIN_SELECT));
}

// What Windows and other programs look up on the taskbar.
unsafe fn seen() -> String {
    let mut data: APPBARDATA = zeroed();
    data.cbSize = size_of::<APPBARDATA>() as u32;
    let state = SHAppBarMessage(ABM_GETSTATE, &mut data);
    let found = SHAppBarMessage(ABM_GETTASKBARPOS, &mut data);
    let mut work: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
    let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
    let task = GetPropW(tray, wide("TaskbandHWND").as_ptr());
    let r = data.rc;
    // Asking where a new bar would fit, without ever taking the room.
    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW,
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
    data.hWnd = h;
    SHAppBarMessage(ABM_NEW, &mut data);
    data.uEdge = ABE_TOP;
    data.rc = RECT {
        left: 0,
        top: 0,
        right: GetSystemMetrics(SM_CXSCREEN),
        bottom: 40,
    };
    SHAppBarMessage(ABM_QUERYPOS, &mut data);
    let fit = data.rc;
    SHAppBarMessage(ABM_REMOVE, &mut data);
    DestroyWindow(h);
    format!(
        "state {state}, position {found} {},{},{},{}, a bar fits {},{},{},{}, work {},{},{},{}, taskband {:?}",
        r.left,
        r.top,
        r.right,
        r.bottom,
        fit.left,
        fit.top,
        fit.right,
        fit.bottom,
        work.left,
        work.top,
        work.right,
        work.bottom,
        task
    )
}

static HEARD: Mutex<Vec<u32>> = Mutex::new(Vec::new());

unsafe extern "system" fn listener(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_APP + 9 {
        HEARD.lock().unwrap().push(l as u32 & 0xffff);
        return 0;
    }
    DefWindowProcW(h, m, w, l)
}

unsafe fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn process_name(window: u32) -> String {
    unsafe {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
        let mut process = 0;
        GetWindowThreadProcessId(handle(window), &mut process);
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let ok =
            !h.is_null() && QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut length) != 0;
        CloseHandle(h);
        if !ok {
            return "?".into();
        }
        let path = String::from_utf16_lossy(&path[..length as usize]);
        path.rsplit('\\').next().unwrap_or("?").into()
    }
}

// Run by hand: it goes in front of the real taskbar for a few seconds, with an
// icon of its own to try each call on.
#[test]
#[ignore = "puts the relay in front of the real taskbar"]
fn probe_relay() {
    unsafe {
        println!("before: {}", seen());
        start(null_mut());
        pump(3000);
        let relay = WINDOW.load(Ordering::Acquire) as HWND;
        let found = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        println!("relay in front: {}", !relay.is_null() && found == relay);
        println!("during: {}", seen());

        let class = wide("PrismProbeIcon");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(listener),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null(),
        );
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = h;
        n.uID = 7;
        n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        n.uCallbackMessage = WM_APP + 9;
        n.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        let tip = |n: &mut NOTIFYICONDATAW, t: &str| {
            let w = wide(t);
            n.szTip[..w.len()].copy_from_slice(&w);
        };
        let mine = || icons().into_iter().find(|i| handle(i.window) == h);
        tip(&mut n, "Prism probe");
        println!("add: {}", Shell_NotifyIconW(NIM_ADD, &n));
        let seen_icon = mine();
        println!(
            "kept: {}, tip {:?}, picture {}",
            seen_icon.is_some(),
            seen_icon.as_ref().map(|i| &i.tip),
            seen_icon.as_ref().is_some_and(|i| i.image.is_some())
        );
        tip(&mut n, "Prism probe, changed");
        println!("modify: {}", Shell_NotifyIconW(NIM_MODIFY, &n));
        println!("tip now: {:?}", mine().map(|i| i.tip));
        n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        println!("set version: {}", Shell_NotifyIconW(NIM_SETVERSION, &n));
        println!("version kept: {:?}", mine().map(|i| i.version));
        if let Some(icon) = mine() {
            for p in [Press::Left, Press::Right] {
                HEARD.lock().unwrap().clear();
                press(&icon, p, POINT { x: 10, y: 10 });
                pump(300);
                println!("{p:?} heard: {:x?}", HEARD.lock().unwrap());
            }
        }
        anchor([100, 8, 32, 32]);
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: h,
            uID: 7,
            ..zeroed()
        };
        let mut r: RECT = zeroed();
        let answer = Shell_NotifyIconGetRect(&id, &mut r);
        println!(
            "asked where it is: {answer:#x} {},{},{},{}",
            r.left, r.top, r.right, r.bottom
        );
        println!("delete: {}", Shell_NotifyIconW(NIM_DELETE, &n));
        println!("gone: {}", mine().is_none());

        pump(3000);
        let all = icons();
        println!("icons heard from: {}", all.len());
        for i in &all {
            println!(
                "  {} version {} hidden {} picture {}",
                process_name(i.window),
                i.version,
                i.hidden,
                i.image.is_some()
            );
        }
        stop();
        pump(500);
        let back = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        println!("explorer in front again: {}", back == explorer_tray());
        println!("after: {}", seen());
        DestroyWindow(h);
    }
}
