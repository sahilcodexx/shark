//! Read-only file integrity and folder comparison tools.
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
fn stamp(meta: &fs::Metadata) -> (u64, u64, u64, i64, i64, i64, i64) {
    (
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}
pub fn checksum(
    path: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<String, String> {
    check(cancel)?;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| e.to_string())?;
    let before = file.metadata().map_err(|e| e.to_string())?;
    if !before.is_file() {
        return Err("Choose a regular file; links and special files are not hashed".into());
    }
    let mut hash = Sha256::new();
    let mut buffer = [0; 128 * 1024];
    let mut count = 0;
    let mut last = Instant::now();
    loop {
        check(cancel)?;
        let size = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if size == 0 {
            break;
        }
        hash.update(&buffer[..size]);
        count += size as u64;
        if last.elapsed().as_millis() >= 100 {
            progress(count, before.len());
            last = Instant::now();
        }
    }
    if stamp(&before) != stamp(&file.metadata().map_err(|e| e.to_string())?) {
        return Err("File changed while its checksum was calculated; try again".into());
    }
    check(cancel)?;
    progress(count, before.len());
    Ok(format!("{:x}", hash.finalize()))
}

pub fn expected_checksum(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Enter exactly 64 hexadecimal characters for SHA-256".into());
    }
    Ok(text.to_ascii_lowercase())
}

#[derive(Clone)]
enum Node {
    Folder,
    File(u64),
    Link,
    Other,
    Unreadable,
}
struct Tree {
    nodes: BTreeMap<PathBuf, Node>,
    unreadable: Vec<PathBuf>,
}
fn inventory(root: &Path, cancel: &AtomicBool) -> Result<Tree, String> {
    let mut result = Tree {
        nodes: BTreeMap::new(),
        unreadable: Vec::new(),
    };
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        check(cancel)?;
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => {
                let relative = directory.strip_prefix(root).unwrap().to_owned();
                result.unreadable.push(relative.clone());
                result.nodes.insert(relative, Node::Unreadable);
                continue;
            }
        };
        for entry in entries {
            check(cancel)?;
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_owned();
            let node = match path.symlink_metadata() {
                Err(_) => {
                    result.unreadable.push(relative.clone());
                    Node::Unreadable
                }
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        Node::Link
                    } else if meta.is_dir() {
                        pending.push(path);
                        Node::Folder
                    } else if meta.is_file() {
                        Node::File(meta.len())
                    } else {
                        Node::Other
                    }
                }
            };
            result.nodes.insert(relative, node);
            if result.nodes.len() > 50_000 {
                return Err("A folder has more than 50,000 entries; narrow the comparison".into());
            }
        }
    }
    Ok(result)
}
#[derive(Clone)]
pub struct Difference {
    pub relative: PathBuf,
    pub status: String,
    pub different: bool,
    pub target: PathBuf,
}
pub fn compare(
    left: &Path,
    right: &Path,
    contents: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
) -> Result<Vec<Difference>, String> {
    let left = left.canonicalize().map_err(|e| e.to_string())?;
    let right = right.canonicalize().map_err(|e| e.to_string())?;
    if !left.is_dir() || !right.is_dir() || left == right {
        return Err("Choose two different folders".into());
    }
    let a = inventory(&left, cancel)?;
    let b = inventory(&right, cancel)?;
    let paths = a
        .nodes
        .keys()
        .chain(b.nodes.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    let count = paths.len();
    let mut result = Vec::with_capacity(count);
    for (index, path) in paths.into_iter().enumerate() {
        check(cancel)?;
        progress(index, count);
        let l = a.nodes.get(&path);
        let r = b.nodes.get(&path);
        let (status, different) = match (l, r) {
            (None, _) if a.unreadable.iter().any(|p| path.starts_with(p)) => {
                ("Unknown: left folder unreadable".into(), true)
            }
            (_, None) if b.unreadable.iter().any(|p| path.starts_with(p)) => {
                ("Unknown: right folder unreadable".into(), true)
            }
            (None, _) => ("Right only".into(), true),
            (_, None) => ("Left only".into(), true),
            (Some(Node::Unreadable), _) | (_, Some(Node::Unreadable)) => {
                ("Unreadable".into(), true)
            }
            (Some(Node::Link), _) | (_, Some(Node::Link)) => ("Link skipped".into(), true),
            (Some(Node::Other), _) | (_, Some(Node::Other)) => {
                ("Special file skipped".into(), true)
            }
            (Some(Node::Folder), Some(Node::Folder)) => ("Folder".into(), false),
            (Some(Node::File(x)), Some(Node::File(y))) if x != y => ("Different size".into(), true),
            (Some(Node::File(_)), Some(Node::File(_))) if contents => {
                match (
                    checksum(&left.join(&path), cancel, |_, _| {}),
                    checksum(&right.join(&path), cancel, |_, _| {}),
                ) {
                    (Ok(x), Ok(y)) if x == y => ("Identical contents".into(), false),
                    (Ok(_), Ok(_)) => ("Different contents".into(), true),
                    _ => ("Unreadable or changed during comparison".into(), true),
                }
            }
            (Some(Node::File(_)), Some(Node::File(_))) => {
                ("Same size; contents not verified".into(), false)
            }
            _ => ("Different type".into(), true),
        };
        result.push(Difference {
            relative: path.clone(),
            status,
            different,
            target: if l.is_some() {
                left.join(&path)
            } else {
                right.join(&path)
            },
        });
    }
    check(cancel)?;
    progress(count, count);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checksums_match_known_vector_and_reject_links_and_bad_input() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("file");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            checksum(&path, &AtomicBool::new(false), |_, _| {}).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(checksum(&path, &AtomicBool::new(true), |_, _| {}).is_err());
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(checksum(&link, &AtomicBool::new(false), |_, _| {}).is_err());
        assert!(expected_checksum("wrong").is_err());
        assert_eq!(expected_checksum(&"A".repeat(64)).unwrap(), "a".repeat(64));
    }
    #[test]
    fn comparison_distinguishes_equal_size_from_equal_contents_and_avoids_link_cycles() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        fs::write(a.path().join("same-size"), b"abc").unwrap();
        fs::write(b.path().join("same-size"), b"xyz").unwrap();
        fs::write(a.path().join("only-left"), b"x").unwrap();
        std::os::unix::fs::symlink(a.path(), a.path().join("loop")).unwrap();
        let quick = compare(
            a.path(),
            b.path(),
            false,
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        assert!(
            quick
                .iter()
                .any(|d| d.status == "Same size; contents not verified")
        );
        let full = compare(a.path(), b.path(), true, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(full.iter().any(|d| d.status == "Different contents"));
        assert!(full.iter().any(|d| d.status == "Left only"));
        assert!(compare(a.path(), a.path(), true, &AtomicBool::new(false), |_, _| {}).is_err());
    }
}
