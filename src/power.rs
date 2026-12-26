// Lock, sleep, sign out, restart and shut down.
use std::os::windows::process::CommandExt;
use windows_sys::Win32::{
    Foundation::{CloseHandle, LUID},
    Security::*,
    System::{
        Power::SetSuspendState,
        Shutdown::LockWorkStation,
        Threading::{CREATE_NO_WINDOW, GetCurrentProcess, OpenProcessToken},
    },
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Power {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

pub const ALL: [(Power, &str, char); 5] = [
    (Power::Lock, "Lock", '\u{e72e}'),
    (Power::Sleep, "Sleep", '\u{e708}'),
    (Power::SignOut, "Sign out", '\u{f3b1}'),
    (Power::Restart, "Restart", '\u{e777}'),
    (Power::ShutDown, "Shut down", '\u{e7e8}'),
];

// What Windows' shutdown program is asked for. No delay and no forcing, so a
// program with unsaved work can still object, as from the Start menu.
fn arguments(power: Power) -> Option<&'static [&'static str]> {
    match power {
        Power::SignOut => Some(&["/l"]),
        Power::Restart => Some(&["/r", "/t", "0"]),
        Power::ShutDown => Some(&["/s", "/t", "0"]),
        Power::Lock | Power::Sleep => None,
    }
}

// Sleeping needs a right that every user holds but that starts switched off.
unsafe fn allow_sleep() {
    let mut token = std::ptr::null_mut();
    if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token) == 0 {
        return;
    }
    let mut id = LUID::default();
    let name: Vec<u16> = "SeShutdownPrivilege\0".encode_utf16().collect();
    if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut id) != 0 {
        let wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: id,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        AdjustTokenPrivileges(
            token,
            0,
            &wanted,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
    }
    CloseHandle(token);
}

pub fn run(power: Power) {
    if let Some(args) = arguments(power) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let _ = std::process::Command::new(format!("{root}\\System32\\shutdown.exe"))
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    } else if power == Power::Lock {
        unsafe { LockWorkStation() };
    } else {
        // The call returns only after the PC wakes.
        std::thread::spawn(|| unsafe {
            allow_sleep();
            SetSuspendState(false, false, false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_asked_for_action_reaches_windows() {
        assert_eq!(arguments(Power::Restart).unwrap()[0], "/r");
        assert_eq!(arguments(Power::ShutDown).unwrap()[0], "/s");
        assert_eq!(arguments(Power::SignOut).unwrap(), ["/l"]);
        assert!(arguments(Power::Sleep).is_none() && arguments(Power::Lock).is_none());
        assert!(
            ALL.iter()
                .all(|a| !arguments(a.0).is_some_and(|x| x.contains(&"/f")))
        );
    }
}
