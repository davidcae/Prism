// Starting Prism when the user signs in: one value under the user's own Run key.
// Prism hides the Windows taskbar itself once it is running.
use windows_sys::Win32::System::Registry::*;

const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "Prism";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn command(exe: &std::path::Path) -> String {
    format!("\"{}\"", exe.display())
}

pub fn apply(on: bool) -> bool {
    let (key, name) = (wide(KEY), wide(NAME));
    unsafe {
        if !on {
            let gone = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
            // 2 is "not there", which is just as good.
            return gone == 0 || gone == 2;
        }
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let value = wide(&command(&exe));
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        ) == 0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_path_with_spaces_is_quoted() {
        let exe = std::path::Path::new("C:\\a b\\prism.exe");
        assert_eq!(super::command(exe), "\"C:\\a b\\prism.exe\"");
    }
}
