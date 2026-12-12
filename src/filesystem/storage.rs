//! Read-only filesystem capacity and cancellable allocated-byte analysis.
use std::{
    collections::BTreeSet,
    ffi::CString,
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

pub const LABELS: [&str; 9] = [
    "Apps",
    "Developer",
    "Photos",
    "Movies",
    "Documents",
    "Music",
    "System & other",
    "Caches",
    "Trash",
];
#[derive(Clone, Debug)]
pub struct Capacity {
    pub root: PathBuf,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub reserved: u64,
}

fn unescape_mount(value: &str) -> String {
    value
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}
fn root_from_mounts(path: &Path, text: &str) -> PathBuf {
    text.lines()
        .filter_map(|line| line.split_whitespace().nth(4))
        .map(|value| PathBuf::from(unescape_mount(value)))
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.as_os_str().len())
        .unwrap_or_else(|| PathBuf::from("/"))
}
pub fn capacity(path: &Path) -> Result<Capacity, String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let root = root_from_mounts(
        &path,
        &fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?,
    );
    let name = CString::new(root.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(name.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let stats = unsafe { stats.assume_init() };
    let block = stats.f_frsize as u64;
    let total = (stats.f_blocks as u64).saturating_mul(block);
    let free = (stats.f_bfree as u64).saturating_mul(block).min(total);
    let available = (stats.f_bavail as u64).saturating_mul(block).min(free);
    if total == 0 {
        return Err(
            "This filesystem does not report storage capacity. Open a disk-backed folder.".into(),
        );
    }
    Ok(Capacity {
        root,
        total,
        used: total - free,
        available,
        reserved: free - available,
    })
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub bytes: [u64; 9],
    pub files: u64,
    pub unreadable: u64,
    pub largest: [Vec<(PathBuf, u64)>; 9],
    pub stopped: bool,
}

pub fn category(path: &Path) -> usize {
    let parts = path
        .components()
        .map(|p| p.as_os_str().to_string_lossy().to_lowercase())
        .collect::<Vec<_>>();
    if parts.iter().any(|p| p == "trash") {
        return 8;
    }
    if parts
        .iter()
        .any(|p| p == ".cache" || p == "cache" || p == "caches")
    {
        return 7;
    }
    if parts.iter().any(|p| {
        matches!(
            p.as_str(),
            "node_modules" | "target" | ".git" | ".cargo" | ".rustup" | ".npm" | ".gradle"
        )
    }) {
        return 1;
    }
    if parts.iter().any(|p| {
        matches!(
            p.as_str(),
            "applications" | "bin" | "sbin" | "opt" | "flatpak"
        )
    }) {
        return 0;
    }
    if ["/usr", "/etc", "/boot", "/var", "/lib", "/lib64"]
        .iter()
        .any(|root| path.starts_with(root))
    {
        return 6;
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "avif" | "raw" | "svg" => 2,
        "mp4" | "mkv" | "mov" | "avi" | "webm" => 3,
        "pdf" | "doc" | "docx" | "odt" | "txt" | "md" | "csv" | "xls" | "xlsx" | "ppt" | "pptx" => {
            4
        }
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "opus" => 5,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cpp" | "h" | "java" => 1,
        "appimage" | "flatpak" => 0,
        _ => {
            if parts.iter().any(|p| {
                matches!(
                    p.as_str(),
                    "applications" | "bin" | "sbin" | "opt" | "flatpak"
                )
            }) {
                0
            } else {
                6
            }
        }
    }
}

pub fn analyze(
    root: &Path,
    cancel: &AtomicBool,
    mut report: impl FnMut(&Summary),
) -> Result<Summary, String> {
    let root_meta = root.symlink_metadata().map_err(|e| e.to_string())?;
    let device = root_meta.dev();
    let mut stack = vec![fs::read_dir(root).map_err(|e| e.to_string())?];
    let mut visited = BTreeSet::from([(device, root_meta.ino())]);
    let mut result = Summary::default();
    result.bytes[6] = root_meta.blocks().saturating_mul(512);
    let mut last = Instant::now();
    while let Some(entries) = stack.last_mut() {
        if cancel.load(Ordering::Relaxed) {
            result.stopped = true;
            break;
        }
        let entry = match entries.next() {
            Some(Ok(entry)) => entry,
            Some(Err(_)) => {
                result.unreadable += 1;
                continue;
            }
            None => {
                stack.pop();
                continue;
            }
        };
        let path = entry.path();
        let Ok(meta) = path.symlink_metadata() else {
            result.unreadable += 1;
            continue;
        };
        if meta.dev() != device || meta.file_type().is_symlink() {
            continue;
        }
        if (meta.is_dir() || meta.nlink() > 1) && !visited.insert((meta.dev(), meta.ino())) {
            continue;
        }
        if meta.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => stack.push(entries),
                Err(_) => result.unreadable += 1,
            }
        }
        if !meta.is_dir() && !meta.is_file() {
            continue;
        }
        let kind = if meta.is_dir() { 6 } else { category(&path) };
        let bytes = meta.blocks().saturating_mul(512);
        result.bytes[kind] = result.bytes[kind].saturating_add(bytes);
        if meta.is_file() {
            result.files += 1;
            let largest = &mut result.largest[kind];
            if largest.len() < 30 || largest.last().is_some_and(|(_, size)| bytes > *size) {
                largest.push((path, bytes));
                largest.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
                largest.truncate(30);
            }
        }
        if last.elapsed().as_millis() >= 250 {
            report(&result);
            last = Instant::now();
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mount_roots_use_longest_boundary_and_decode_escaped_paths() {
        let text =
            "1 0 8:1 / / rw - ext4 /dev/test rw\n2 1 8:2 / /home/a\\040b rw - ext4 /dev/other rw";
        assert_eq!(
            root_from_mounts(Path::new("/home/a b/files"), text),
            PathBuf::from("/home/a b")
        );
        assert_eq!(
            root_from_mounts(Path::new("/home/a bc"), text),
            PathBuf::from("/")
        );
    }
    #[test]
    fn categories_count_allocated_bytes_without_following_links() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("photo.png");
        fs::write(&file, vec![1; 8192]).unwrap();
        fs::hard_link(&file, temp.path().join("copy.png")).unwrap();
        std::os::unix::fs::symlink(temp.path(), temp.path().join("loop")).unwrap();
        let result = analyze(temp.path(), &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(result.files, 1);
        assert_eq!(result.bytes[2], file.metadata().unwrap().blocks() * 512);
        assert_eq!(category(Path::new("/home/a/.cache/picture.png")), 7);
        assert_eq!(
            category(Path::new("/home/a/.local/share/Trash/files/a.png")),
            8
        );
        assert!(
            analyze(temp.path(), &AtomicBool::new(true), |_| {})
                .unwrap()
                .stopped
        );
    }
    #[test]
    fn capacity_is_consistent() {
        let stats = capacity(Path::new("/tmp")).unwrap();
        assert!(stats.total > 0);
        assert_eq!(stats.total, stats.used + stats.available + stats.reserved);
    }
}
