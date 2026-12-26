use super::*;
use std::os::windows::process::CommandExt;
use std::sync::mpsc::{self, Receiver};

#[derive(Deserialize)]
struct Pin {
    path: String,
    launch: String,
}
#[derive(Deserialize)]
struct Snapshot {
    total: usize,
    pins: Vec<Pin>,
}
fn detect() -> Option<Snapshot> {
    // Fixed script embedded in the binary. Paths from the shell are returned as
    // JSON only. No shortcut is launched or interpolated into a command.
    let shell = PathBuf::from(std::env::var_os("SystemRoot")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let output = std::process::Command::new(shell)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("windows-pins.ps1"),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}
fn merge(settings: &mut Settings, snapshot: Snapshot) {
    let mut order = Vec::<String>::new();
    for pin in snapshot.pins {
        if pin.path.is_empty() || pin.launch.is_empty() {
            continue;
        }
        let existing = settings
            .launchers
            .iter()
            .find(|(_, id)| id.eq_ignore_ascii_case(&pin.launch))
            .map(|(key, _)| key.clone());
        if let Some(old) = existing
            && !pin.path.eq_ignore_ascii_case(&old)
        {
            settings.pins.retain(|p| p != &old);
            settings.launchers.remove(&old);
        }
        let target = if order.iter().any(|p| p.eq_ignore_ascii_case(&pin.path)) {
            // Two profiles of the same browser may be pinned via different shortcuts.
            if pin.launch.to_ascii_lowercase().ends_with(".lnk") {
                pin.launch.clone()
            } else {
                continue;
            }
        } else {
            pin.path
        };
        if !order.iter().any(|p| p.eq_ignore_ascii_case(&target)) {
            settings.launchers.insert(target.clone(), pin.launch);
            order.push(target);
        }
    }
    for old in &settings.pins {
        if !order.iter().any(|p| p.eq_ignore_ascii_case(old)) {
            order.push(old.clone());
        }
    }
    settings.pins = order;
    settings.windows_pins_imported = true;
}
#[derive(Default)]
pub struct Import {
    pending: Option<Receiver<Option<Snapshot>>>,
    manual: bool,
}
impl Import {
    pub fn start(&mut self, manual: bool) {
        self.manual |= manual;
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(detect());
        });
    }
    pub unsafe fn poll(&mut self, s: &mut Settings, hwnd: HWND) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => None,
        };
        self.pending = None;
        let manual = std::mem::take(&mut self.manual);
        let mut changed = false;
        let mut report =
            String::from("Windows pins could not be read. Your Prism pins are unchanged.");
        if let Some(snapshot) = result
            && (snapshot.total == 0 || !snapshot.pins.is_empty())
        {
            report = format!(
                "Read {} of {} Windows taskbar pins. Existing Prism pins were kept.",
                snapshot.pins.len(),
                snapshot.total
            );
            merge(s, snapshot);
            changed = true;
            if s.save().is_err() {
                report = String::from("Prism could not save the imported pins.");
            }
        }
        if manual {
            MessageBoxW(hwnd, wide(&report).as_ptr(), wide("Prism").as_ptr(), MB_OK);
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Snapshot {
        Snapshot {
            total: 2,
            pins: vec![
                Pin {
                    path: "a.exe".into(),
                    launch: "a.lnk".into(),
                },
                Pin {
                    path: "b.exe".into(),
                    launch: "b.lnk".into(),
                },
            ],
        }
    }
    #[test]
    fn import_is_ordered_and_repeatable() {
        let mut s = Settings {
            pins: vec!["B.exe".into(), "c.exe".into()],
            ..Settings::default()
        };
        merge(&mut s, sample());
        merge(&mut s, sample());
        assert_eq!(s.pins, ["a.exe", "b.exe", "c.exe"]);
        assert_eq!(s.launchers["a.exe"], "a.lnk");
        s.pins.remove(0);
        let saved: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(saved.windows_pins_imported);
        assert_eq!(saved.pins, ["b.exe", "c.exe"]);
    }
    #[test]
    fn merge_keeps_distinct_profiles() {
        let mut s = Settings::default();
        let mut snap = sample();
        snap.pins[1].path = "a.exe".into();
        merge(&mut s, snap);
        assert_eq!(s.pins, ["a.exe", "b.lnk"]);
    }
}
