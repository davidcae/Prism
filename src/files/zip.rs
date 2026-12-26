// Making and extracting zip files. Archives are written to a temporary name
// first, and extracting always makes a new folder, so nothing already there
// can be overwritten.
use super::model::{bad_name, free_name};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Foundation::*, Globalization::MultiByteToWideChar, System::Time::*};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const UTF8: u16 = 0x0800;
const TOO_BIG: &str = "That is too big for a zip made here (4 GB or 65,535 items).";
const DAMAGED: &str = "That zip is damaged.";
// Seconds between 1601, where Windows counts file times from, and 1970.
const EPOCH_GAP: u64 = 11_644_473_600;

fn say(e: io::Error) -> String {
    e.to_string()
}

// The date and time as zip stores them: local, to two seconds.
fn dos_time(modified: SystemTime) -> (u16, u16) {
    let seconds = modified
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        + EPOCH_GAP;
    let ticks = seconds * 10_000_000;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    unsafe {
        let (mut utc, mut local) = (std::mem::zeroed(), std::mem::zeroed::<SYSTEMTIME>());
        if FileTimeToSystemTime(&ft, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
            || local.wYear < 1980
        {
            return (0, 0x21);
        }
        (
            local.wHour << 11 | local.wMinute << 5 | local.wSecond / 2,
            (local.wYear - 1980) << 9 | local.wMonth << 5 | local.wDay,
        )
    }
}
fn system_time(time: u16, date: u16) -> Option<SystemTime> {
    unsafe {
        let local = SYSTEMTIME {
            wYear: 1980 + (date >> 9),
            wMonth: (date >> 5) & 15,
            wDayOfWeek: 0,
            wDay: date & 31,
            wHour: time >> 11,
            wMinute: (time >> 5) & 63,
            wSecond: (time & 31) * 2,
            wMilliseconds: 0,
        };
        let mut utc = std::mem::zeroed();
        let mut ft = std::mem::zeroed::<FILETIME>();
        if TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut utc) == 0
            || SystemTimeToFileTime(&utc, &mut ft) == 0
        {
            return None;
        }
        let ticks = (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64;
        UNIX_EPOCH.checked_add(Duration::from_secs(
            (ticks / 10_000_000).checked_sub(EPOCH_GAP)?,
        ))
    }
}

struct Item {
    name: String,
    path: PathBuf,
    dir: bool,
}

// Links and junctions are left out, so a zip never reaches outside what was
// chosen.
fn gather(path: &Path, name: String, out: &mut Vec<Item>) -> Result<(), String> {
    let data = fs::symlink_metadata(path).map_err(say)?;
    if data.file_type().is_symlink() {
        return Ok(());
    }
    if out.len() >= 65_000 {
        return Err(TOO_BIG.into());
    }
    if data.is_dir() {
        out.push(Item {
            name: format!("{name}/"),
            path: path.into(),
            dir: true,
        });
        for child in fs::read_dir(path).map_err(say)? {
            let child = child.map_err(say)?;
            let inner = format!("{name}/{}", child.file_name().to_string_lossy());
            gather(&child.path(), inner, out)?;
        }
    } else {
        out.push(Item {
            name,
            path: path.into(),
            dir: false,
        });
    }
    Ok(())
}

fn small(n: u64) -> Result<u32, String> {
    u32::try_from(n)
        .ok()
        .filter(|&n| n != u32::MAX)
        .ok_or_else(|| TOO_BIG.into())
}

struct Counted<R> {
    inner: R,
    crc: crc32fast::Hasher,
    n: u64,
}
impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buffer)?;
        self.crc.update(&buffer[..n]);
        self.n += n as u64;
        Ok(n)
    }
}

fn write(file: &mut File, items: &[Item]) -> Result<(), String> {
    let mut central = Vec::new();
    for item in items {
        let offset = small(file.stream_position().map_err(say)?)?;
        let modified = fs::metadata(&item.path)
            .and_then(|d| d.modified())
            .unwrap_or(UNIX_EPOCH);
        let (time, date) = dos_time(modified);
        let method: u16 = if item.dir { 0 } else { 8 };
        let name = item.name.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| "A name is too long.")?;
        let mut header = Vec::new();
        header.extend(LOCAL.to_le_bytes());
        for v in [20, UTF8, method, time, date] {
            header.extend(v.to_le_bytes());
        }
        // Checksum and sizes are filled in once the data is written.
        header.extend([0; 12]);
        header.extend(name_len.to_le_bytes());
        header.extend(0u16.to_le_bytes());
        header.extend(name);
        file.write_all(&header).map_err(say)?;
        let (mut crc, mut packed, mut full) = (0, 0, 0);
        if !item.dir {
            let start = file.stream_position().map_err(say)?;
            let mut source = Counted {
                inner: File::open(&item.path).map_err(say)?,
                crc: crc32fast::Hasher::new(),
                n: 0,
            };
            let mut encoder = DeflateEncoder::new(&mut *file, Compression::default());
            io::copy(&mut source, &mut encoder).map_err(say)?;
            encoder.finish().map_err(say)?;
            let end = file.stream_position().map_err(say)?;
            (crc, packed, full) = (source.crc.finalize(), small(end - start)?, small(source.n)?);
            file.seek(SeekFrom::Start(u64::from(offset) + 14))
                .map_err(say)?;
            for v in [crc, packed, full] {
                file.write_all(&v.to_le_bytes()).map_err(say)?;
            }
            file.seek(SeekFrom::Start(end)).map_err(say)?;
        }
        central.extend(CENTRAL.to_le_bytes());
        for v in [20, 20, UTF8, method, time, date] {
            central.extend(v.to_le_bytes());
        }
        for v in [crc, packed, full] {
            central.extend(v.to_le_bytes());
        }
        // Name, extra and comment lengths, disk, internal attributes.
        for v in [name_len, 0, 0, 0, 0] {
            central.extend(v.to_le_bytes());
        }
        let attributes: u32 = if item.dir { 0x10 } else { 0x20 };
        central.extend(attributes.to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name);
    }
    let at = small(file.stream_position().map_err(say)?)?;
    let size = small(central.len() as u64)?;
    file.write_all(&central).map_err(say)?;
    let count = items.len() as u16;
    let mut end = Vec::new();
    end.extend(END.to_le_bytes());
    for v in [0, 0, count, count] {
        end.extend(v.to_le_bytes());
    }
    end.extend(size.to_le_bytes());
    end.extend(at.to_le_bytes());
    end.extend(0u16.to_le_bytes());
    file.write_all(&end).map_err(say)
}

// Zips the items into one new file in `folder`.
pub fn create(items: &[PathBuf], folder: &Path) -> Result<PathBuf, String> {
    let first = items.first().ok_or("Nothing to compress.")?;
    let stem = if items.len() == 1 && first.is_file() {
        first.file_stem()
    } else {
        first.file_name()
    };
    let stem = stem.ok_or("That can't be compressed.")?.to_string_lossy();
    let mut list = Vec::new();
    for path in items {
        let name = path
            .file_name()
            .ok_or("A whole drive can't be compressed.")?;
        gather(path, name.to_string_lossy().into_owned(), &mut list)?;
    }
    let name = free_name(&format!("{stem}.zip"), |n| folder.join(n).exists());
    let target = folder.join(name);
    let temporary = folder.join(format!(".prism-{}.tmp", std::process::id()));
    let mut file = File::create_new(&temporary).map_err(say)?;
    let result = write(&mut file, &list);
    drop(file);
    let result = result.and_then(|()| fs::rename(&temporary, &target).map_err(say));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map(|()| target)
}

struct Packed {
    // Path parts, already checked.
    parts: Vec<String>,
    dir: bool,
    method: u16,
    crc: u32,
    packed: u64,
    full: u64,
    offset: u64,
    time: (u16, u16),
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

// Older zips store names in the system's console code page.
fn name_of(bytes: &[u8], utf8: bool) -> String {
    if utf8 || bytes.is_ascii() {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(
            1, // The OEM code page.
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    String::from_utf16_lossy(&wide[..n.max(0) as usize])
}

// Refuses any name that could land outside the folder being made.
fn parts_of(name: &str) -> Result<Vec<String>, String> {
    let name = name.replace('\\', "/");
    let trimmed = name.strip_suffix('/').unwrap_or(&name);
    let parts: Vec<String> = trimmed.split('/').map(String::from).collect();
    if parts.iter().any(|p| bad_name(p).is_some()) {
        return Err(format!("That zip holds an unsafe name: {name}"));
    }
    Ok(parts)
}

fn contents(file: &mut File) -> Result<Vec<Packed>, String> {
    let length = file.metadata().map_err(say)?.len();
    let tail_len = length.min(65_557);
    file.seek(SeekFrom::Start(length - tail_len)).map_err(say)?;
    let mut tail = vec![0; tail_len as usize];
    file.read_exact(&mut tail).map_err(say)?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| u32_at(&tail, i) == END)
        .ok_or("That isn't a zip file.")?;
    let count = u16_at(&tail, end + 10);
    let (size, at) = (u32_at(&tail, end + 12), u32_at(&tail, end + 16));
    if count == u16::MAX || size == u32::MAX || at == u32::MAX {
        return Err("That zip is too large to extract here. Use More options.".into());
    }
    if u64::from(at) + u64::from(size) > length {
        return Err(DAMAGED.into());
    }
    file.seek(SeekFrom::Start(at.into())).map_err(say)?;
    let mut directory = vec![0; size as usize];
    file.read_exact(&mut directory).map_err(say)?;
    let mut out = Vec::new();
    let mut i = 0;
    for _ in 0..count {
        if i + 46 > directory.len() || u32_at(&directory, i) != CENTRAL {
            return Err(DAMAGED.into());
        }
        let d = &directory[i..];
        let flags = u16_at(d, 8);
        let method = u16_at(d, 10);
        let (n, extra, comment) = (
            u16_at(d, 28) as usize,
            u16_at(d, 30) as usize,
            u16_at(d, 32) as usize,
        );
        if d.len() < 46 + n {
            return Err(DAMAGED.into());
        }
        if flags & 1 != 0 {
            return Err("That zip is password protected. Use More options.".into());
        }
        if !matches!(method, 0 | 8) {
            return Err("That zip is packed in a way not supported here.".into());
        }
        let name = name_of(&d[46..46 + n], flags & UTF8 != 0);
        let (packed, full, offset) = (u32_at(d, 20), u32_at(d, 24), u32_at(d, 42));
        if [packed, full, offset].contains(&u32::MAX) {
            return Err("That zip is too large to extract here. Use More options.".into());
        }
        out.push(Packed {
            parts: parts_of(&name)?,
            dir: name.ends_with('/') || name.ends_with('\\'),
            method,
            crc: u32_at(d, 16),
            packed: packed.into(),
            full: full.into(),
            offset: offset.into(),
            time: (u16_at(d, 12), u16_at(d, 14)),
        });
        i += 46 + n + extra + comment;
    }
    Ok(out)
}

fn unpack(
    file: &mut File,
    list: &[Packed],
    into: &Path,
    mark: Option<&[u8]>,
) -> Result<(), String> {
    for item in list {
        let mut target = into.to_path_buf();
        target.extend(&item.parts);
        if item.dir {
            fs::create_dir_all(&target).map_err(say)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(say)?;
        }
        let mut header = [0; 30];
        file.seek(SeekFrom::Start(item.offset)).map_err(say)?;
        file.read_exact(&mut header).map_err(say)?;
        if u32_at(&header, 0) != LOCAL {
            return Err(DAMAGED.into());
        }
        let skip = u16_at(&header, 26) as i64 + u16_at(&header, 28) as i64;
        file.seek(SeekFrom::Current(skip)).map_err(say)?;
        let raw = Read::by_ref(file).take(item.packed);
        let data: Box<dyn Read + '_> = if item.method == 0 {
            Box::new(raw)
        } else {
            Box::new(DeflateDecoder::new(raw))
        };
        // One byte more than promised shows that the promise was false.
        let mut source = Counted {
            inner: data.take(item.full + 1),
            crc: crc32fast::Hasher::new(),
            n: 0,
        };
        let mut out = File::create_new(&target).map_err(say)?;
        io::copy(&mut source, &mut out).map_err(say)?;
        if source.n != item.full || source.crc.finalize() != item.crc {
            return Err(DAMAGED.into());
        }
        if let Some(when) = system_time(item.time.0, item.time.1) {
            let _ = out.set_modified(when);
        }
        drop(out);
        // Files from the internet stay marked, so Windows still warns.
        if let Some(mark) = mark {
            let mut stream = target.into_os_string();
            stream.push(":Zone.Identifier");
            let _ = fs::write(stream, mark);
        }
    }
    Ok(())
}

// Extracts into a new folder, named after the zip, inside `to`.
pub fn extract(zip: &Path, to: &Path) -> Result<PathBuf, String> {
    let stem = zip
        .file_stem()
        .ok_or("That isn't a zip file.")?
        .to_string_lossy();
    let mut file = File::open(zip).map_err(say)?;
    let list = contents(&mut file)?;
    let mut stream = zip.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let mark = fs::read(stream).ok();
    let temporary = to.join(format!(".prism-{}.tmp", std::process::id()));
    fs::create_dir(&temporary).map_err(say)?;
    let result = unpack(&mut file, &list, &temporary, mark.as_deref()).and_then(|()| {
        let name = free_name(&stem, |n| to.join(n).exists());
        let target = to.join(name);
        fs::rename(&temporary, &target).map_err(say)?;
        Ok(target)
    });
    if result.is_err() {
        // Only the folder made just above.
        let _ = fs::remove_dir_all(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("prism-zip-{tag}-{}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn a_zip_comes_back_as_it_went_in() {
        let root = scratch("round");
        fs::create_dir_all(root.join("in/empty")).unwrap();
        fs::write(root.join("in/履歴書 résumé.txt"), "hello ".repeat(500)).unwrap();
        fs::write(root.join("in/none"), "").unwrap();
        let zip = create(&[root.join("in")], &root).unwrap();
        assert_eq!(zip, root.join("in.zip"));
        assert!(fs::metadata(&zip).unwrap().len() < 1000);
        let out = extract(&zip, &root).unwrap();
        assert_eq!(out, root.join("in (2)"));
        let text = fs::read_to_string(out.join("in/履歴書 résumé.txt")).unwrap();
        assert_eq!(text, "hello ".repeat(500));
        assert!(out.join("in/empty").is_dir());
        assert_eq!(fs::read(out.join("in/none")).unwrap(), b"");
        assert_eq!(
            create(&[root.join("in")], &root).unwrap(),
            root.join("in (2).zip")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_name_that_climbs_out_is_refused_and_leaves_nothing() {
        let root = scratch("climb");
        fs::create_dir_all(root.join("xx")).unwrap();
        fs::write(root.join("xx/a.txt"), "no").unwrap();
        fs::create_dir_all(root.join("into")).unwrap();
        let zip = create(&[root.join("xx")], &root).unwrap();
        let mut bytes = fs::read(&zip).unwrap();
        for i in 0..bytes.len() - 3 {
            if &bytes[i..i + 3] == b"xx/" {
                bytes[i..i + 2].copy_from_slice(b"..");
            }
        }
        fs::write(&zip, bytes).unwrap();
        assert!(
            extract(&zip, &root.join("into"))
                .unwrap_err()
                .contains("unsafe")
        );
        assert_eq!(fs::read_dir(root.join("into")).unwrap().count(), 0);
        for bad in ["/a", r"C:\a", "a/../b", "a:stream", "con/x"] {
            assert!(parts_of(bad).is_err(), "{bad}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
