// The names Prism Start searches besides apps: the user's own files and folders.
// The list is held in memory only.
use std::{collections::VecDeque, os::windows::fs::MetadataExt, path::PathBuf};

// Enough for a busy home folder without holding a whole disk in memory.
const MOST: usize = 200_000;
// And the most from one folder two levels down, such as Desktop\\SomeProject,
// so that a few huge ones don't crowd out everything else.
const BRANCH: usize = 30_000;
// Hidden and system items are left out.
const SKIPPED: u32 = 2 | 4;
// Folders full of machine-made files nobody looks for by name.
const NOISE: [&str; 4] = ["node_modules", "target", "appdata", "$recycle.bin"];

pub struct Item {
    pub name: String,
    lower: String,
    pub path: String,
    // The folder it is in, to tell items with the same name apart.
    pub folder: String,
    pub dir: bool,
}

// Where to look: the home folder, and Windows' own folders when the user or
// OneDrive has moved them out of it.
pub fn roots() -> Vec<PathBuf> {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    let mut roots: Vec<PathBuf> = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    for id in [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
    ] {
        let found = unsafe {
            SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
                .ok()
                .and_then(|path| {
                    let text = path.to_string().ok();
                    CoTaskMemFree(Some(path.0 as *const _));
                    text
                })
        };
        if let Some(path) = found.map(PathBuf::from)
            && !roots.iter().any(|root| path.starts_with(root))
        {
            roots.push(path);
        }
    }
    roots
}

// Nearest folders first, so what is cut off by a limit is what lies deepest.
pub fn scan(roots: &[PathBuf]) -> Vec<Item> {
    scan_up_to(roots, BRANCH, MOST)
}

fn scan_up_to(roots: &[PathBuf], per_branch: usize, most: usize) -> Vec<Item> {
    // Each folder with its depth below a root and the branch it belongs to.
    let mut folders: VecDeque<(PathBuf, usize, Option<usize>)> =
        roots.iter().map(|r| (r.clone(), 0, None)).collect();
    let mut taken: Vec<usize> = Vec::new();
    let mut items = Vec::new();
    while let Some((folder, depth, branch)) = folders.pop_front() {
        if branch.is_some_and(|b| taken[b] >= per_branch) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let within = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for entry in entries.flatten() {
            let Ok(data) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            if data.file_attributes() & SKIPPED != 0 || name.starts_with('.') {
                continue;
            }
            if let Some(b) = branch {
                if taken[b] >= per_branch {
                    break;
                }
                taken[b] += 1;
            }
            // Links and junctions could lead round in circles.
            let dir = data.is_dir();
            if dir && !data.file_type().is_symlink() && !NOISE.contains(&lower.as_str()) {
                let inner = branch.or_else(|| {
                    (depth == 1).then(|| {
                        taken.push(0);
                        taken.len() - 1
                    })
                });
                folders.push_back((entry.path(), depth + 1, inner));
            }
            items.push(Item {
                name,
                lower,
                path: entry.path().to_string_lossy().into_owned(),
                folder: within.clone(),
                dir,
            });
            if items.len() >= most {
                return items;
            }
        }
    }
    items
}

// A full path typed or pasted into the box: what it names, and what is in it or
// starts like its last part. None when the query is not a path. Network paths
// are left out, as a server that is slow to answer would freeze the bar.
pub fn path_matches(query: &str, most: usize) -> Option<Vec<Item>> {
    // "Copy as path" puts quotes round it.
    let mut text = query.trim().trim_matches('"').replace('/', "\\");
    let mut chars = text.chars();
    if !(chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')) {
        return None;
    }
    if text.len() == 2 {
        text.push('\\');
    }
    if text.as_bytes()[2] != b'\\' {
        return None;
    }
    let item = |path: PathBuf, dir: bool| {
        let name = path.file_name().map_or_else(
            || path.to_string_lossy().into_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let folder = path
            .parent()
            .map(|p| p.file_name().unwrap_or(p.as_os_str()))
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Item {
            lower: name.to_lowercase(),
            name,
            path: path.to_string_lossy().into_owned(),
            folder,
            dir,
        }
    };
    let typed = PathBuf::from(&text);
    let mut out = Vec::new();
    // The folder to list, and what the names in it have to start with.
    let (folder, start) = match std::fs::metadata(&typed) {
        Ok(data) => {
            out.push(item(typed.clone(), data.is_dir()));
            (data.is_dir().then_some(typed), String::new())
        }
        Err(_) => (
            typed.parent().map(PathBuf::from),
            typed
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
        ),
    };
    if let Some(entries) = folder.and_then(|f| std::fs::read_dir(f).ok()) {
        for entry in entries.flatten() {
            if out.len() >= most {
                break;
            }
            let Ok(data) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if data.file_attributes() & SKIPPED == 0 && name.starts_with(&start) {
                out.push(item(entry.path(), data.is_dir()));
            }
        }
    }
    Some(out)
}

// Items whose name holds every word of the query. Names that start with it come
// first; otherwise the order of the scan is kept.
pub fn matches<'a>(items: &'a [Item], query: &str, most: usize) -> Vec<&'a Item> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let found = |item: &&Item| words.iter().all(|w| item.lower.contains(w));
    let starts = |item: &&Item| item.lower.starts_with(&query);
    let mut out: Vec<&Item> = items
        .iter()
        .filter(found)
        .filter(starts)
        .take(most)
        .collect();
    let room = most - out.len();
    out.extend(items.iter().filter(found).filter(|i| !starts(i)).take(room));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_and_folders_but_not_the_noise() {
        let root = std::env::temp_dir().join(format!("prism-search-{}", std::process::id()));
        for folder in ["Work notes", "node_modules", ".secret"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join("notes inside.txt"), "x").unwrap();
        }
        std::fs::write(root.join("my notes.txt"), "x").unwrap();
        let items = scan(std::slice::from_ref(&root));
        let names: Vec<&str> = matches(&items, "NOTES", 10)
            .iter()
            .map(|i| i.name.as_str())
            .collect();
        // The hidden-style folder and what is under node_modules stay out.
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(names.contains(&"Work notes") && names.contains(&"my notes.txt"));
        let inside = matches(&items, "inside notes", 10);
        assert_eq!((inside.len(), inside[0].folder.as_str()), (1, "Work notes"));
        assert!(
            std::path::Path::new(&inside[0].path).exists() && matches(&items, "  ", 10).is_empty()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_full_path_is_followed() {
        let root = std::env::temp_dir().join(format!("prism-path-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Alpha")).unwrap();
        std::fs::write(root.join("beta.txt"), "x").unwrap();
        let found = |query: &str| -> Vec<String> {
            path_matches(query, 60)
                .unwrap()
                .into_iter()
                .map(|i| i.name)
                .collect()
        };
        let text = root.to_string_lossy().into_owned();
        // The folder itself first, then what is in it.
        let all = found(&format!("\"{text}\""));
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], root.file_name().unwrap().to_string_lossy());
        assert_eq!(found(&format!("{text}\\al")), ["Alpha"]);
        assert_eq!(found(&format!("{text}/beta.txt")), ["beta.txt"]);
        assert!(found(&format!("{text}\\nothing")).is_empty());
        for other in ["notes", "a: b", r"\\server\share", ""] {
            assert!(path_matches(other, 60).is_none(), "{other}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn one_huge_folder_does_not_crowd_out_the_rest() {
        let root = std::env::temp_dir().join(format!("prism-branch-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/huge")).unwrap();
        std::fs::create_dir_all(root.join("a/small/deeper")).unwrap();
        for n in 0..20 {
            std::fs::write(root.join(format!("a/huge/{n}.bin")), "x").unwrap();
        }
        std::fs::write(root.join("a/small/deeper/wanted.txt"), "x").unwrap();
        let items = scan_up_to(std::slice::from_ref(&root), 5, 1000);
        assert_eq!(matches(&items, ".bin", 100).len(), 5);
        assert_eq!(matches(&items, "wanted", 100).len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
