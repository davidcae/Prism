// While PRISM_FILES_LOCK names a folder, Prism Files changes nothing outside
// it: no file operation, no shell command, no drive action, and it keeps a
// clipboard and saved state of its own. Tests set it; otherwise it is off.
use std::{
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

// None: unlocked. Some(None): locked, and the folder is unusable, so nothing
// at all is allowed.
fn setting() -> &'static Option<Option<PathBuf>> {
    static SETTING: OnceLock<Option<Option<PathBuf>>> = OnceLock::new();
    SETTING.get_or_init(|| {
        std::env::var_os("PRISM_FILES_LOCK").map(|v| {
            Some(PathBuf::from(v))
                .filter(|p| p.is_absolute())
                .and_then(|p| p.canonicalize().ok())
        })
    })
}

pub fn on() -> bool {
    setting().is_some()
}
pub fn root() -> Option<PathBuf> {
    setting().clone().flatten()
}
pub fn allows(path: &Path) -> bool {
    match setting() {
        None => true,
        Some(root) => root.as_ref().is_some_and(|r| within(r, path)),
    }
}

// Whether a path, which need not exist yet, really lies inside a folder.
// Links are followed, so a junction can't lead out.
fn within(root: &Path, path: &Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(mut real) = at.canonicalize() {
            real.extend(missing.iter().rev());
            return real.starts_with(root);
        }
        let (Some(name), Some(parent)) = (at.file_name(), at.parent()) else {
            return false;
        };
        missing.push(name);
        at = parent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_inside_the_locked_folder_pass() {
        let base = std::env::temp_dir().join(format!("prism-lock-{}", std::process::id()));
        std::fs::create_dir_all(base.join("in/sub")).unwrap();
        std::fs::create_dir_all(base.join("in-not")).unwrap();
        let root = base.join("in").canonicalize().unwrap();
        for good in ["in", "in/sub", "in/sub/new file.txt", "in/a/b/c"] {
            assert!(within(&root, &base.join(good)), "{good}");
        }
        for bad in ["", "in-not", "in-not/x", "in/../in-not", "in/sub/.."] {
            assert!(!within(&root, &base.join(bad)), "{bad}");
        }
        assert!(!within(&root, Path::new(r"C:\Windows\System32")));
        assert!(!within(&root, Path::new("relative.txt")));
        std::fs::remove_dir_all(base).unwrap();
    }
}
