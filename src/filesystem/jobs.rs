//! Cancellable transfers with staging, measured progress, and reversible completed moves.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Collision {
    KeepBoth,
    Replace,
    Skip,
}

pub struct Transfer {
    pub source: PathBuf,
    pub target: PathBuf,
    pub collision: Collision,
}

pub enum Event {
    Progress {
        bytes: u64,
        total: u64,
        items: usize,
        count: usize,
        name: String,
    },
    Done {
        undo: Vec<Undo>,
        errors: Vec<String>,
        cancelled: bool,
        failed: Vec<PathBuf>,
    },
}

pub struct Undo {
    from: PathBuf,
    to: PathBuf,
    stamp: Vec<u8>,
    backup: Option<tempfile::TempDir>,
    trash_info: Option<PathBuf>,
}

fn cancelled(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"))
    } else {
        Ok(())
    }
}

pub fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn walk(
    path: &Path,
    visit: &mut impl FnMut(&Path, &fs::Metadata) -> io::Result<()>,
) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    visit(path, &meta)?;
    if meta.is_dir() {
        let mut children = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        children.sort_by_key(|entry| entry.file_name());
        for entry in children {
            walk(&entry.path(), visit)?;
        }
    }
    Ok(())
}

fn stamp(path: &Path) -> io::Result<Vec<u8>> {
    let mut hash = Sha256::new();
    walk(path, &mut |entry, meta| {
        hash.update(
            entry
                .strip_prefix(path)
                .unwrap_or(entry)
                .as_os_str()
                .as_bytes(),
        );
        for value in [
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.mtime() as u64,
            meta.mtime_nsec() as u64,
            meta.mode() as u64,
        ] {
            hash.update(value.to_le_bytes());
        }
        Ok(())
    })?;
    Ok(hash.finalize().to_vec())
}

pub fn record_move(from: PathBuf, to: PathBuf) -> io::Result<Undo> {
    Ok(Undo {
        stamp: stamp(&to)?,
        from,
        to,
        backup: None,
        trash_info: None,
    })
}

pub fn undo(action: &Undo, cancel: &AtomicBool) -> Result<(), String> {
    let result = (|| -> io::Result<()> {
        cancelled(cancel)?;
        if stamp(&action.to)? != action.stamp {
            return Err(io::Error::other(
                "The item changed since this operation. Undo was stopped.",
            ));
        }
        if action.from.symlink_metadata().is_ok() {
            return Err(io::Error::other(
                "The original location already contains an item.",
            ));
        }
        if let Some(parent) = action.from.parent() {
            fs::create_dir_all(parent)?;
        }
        move_item(&action.to, &action.from, cancel)?;
        if let Some(backup) = &action.backup {
            rename_no_replace(&backup.path().join("original"), &action.to)?;
        }
        if let Some(info) = &action.trash_info {
            fs::remove_file(info)?;
        }
        Ok(())
    })();
    result.map_err(|error| error.to_string())
}

struct Progress<'a> {
    bytes: u64,
    total: u64,
    items: usize,
    count: usize,
    cancel: &'a AtomicBool,
    send: &'a dyn Fn(Event),
    last: std::time::Instant,
}

impl Progress<'_> {
    fn report(&mut self, name: &Path, force: bool) {
        if force || self.last.elapsed().as_millis() >= 80 {
            (self.send)(Event::Progress {
                bytes: self.bytes,
                total: self.total,
                items: self.items,
                count: self.count,
                name: name
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            });
            self.last = std::time::Instant::now();
        }
    }

    fn copy(&mut self, source: &Path, target: &Path) -> io::Result<()> {
        cancelled(self.cancel)?;
        let meta = source.symlink_metadata()?;
        if meta.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(source)?, target)?;
        } else if meta.is_dir() {
            fs::create_dir(target)?;
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                self.copy(&entry.path(), &target.join(entry.file_name()))?;
            }
            fs::set_permissions(target, fs::Permissions::from_mode(meta.mode() & 0o777))?;
        } else if meta.is_file() {
            let mut input = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(source)?;
            let before = input.metadata()?;
            if !before.is_file() {
                return Err(io::Error::other("Source changed type"));
            }
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)?;
            let mut buffer = [0u8; 128 * 1024];
            loop {
                cancelled(self.cancel)?;
                let size = input.read(&mut buffer)?;
                if size == 0 {
                    break;
                }
                output.write_all(&buffer[..size])?;
                self.bytes += size as u64;
                self.report(source, false);
            }
            let after = input.metadata()?;
            if before.len() != after.len()
                || before.mtime() != after.mtime()
                || before.mtime_nsec() != after.mtime_nsec()
            {
                return Err(io::Error::other("Source changed while it was being copied"));
            }
            output.set_permissions(fs::Permissions::from_mode(meta.mode() & 0o777))?;
            output.sync_all()?;
        } else {
            return Err(io::Error::other("Special device files cannot be copied"));
        }
        Ok(())
    }
}

fn remove(path: &Path) -> io::Result<()> {
    if path.symlink_metadata()?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn move_item(source: &Path, target: &Path, cancel: &AtomicBool) -> io::Result<()> {
    match rename_no_replace(source, target) {
        Ok(()) => Ok(()),
        Err(error) if error.raw_os_error() == Some(libc::EXDEV) => {
            let stage = tempfile::tempdir_in(
                target
                    .parent()
                    .ok_or_else(|| io::Error::other("No destination folder"))?,
            )?;
            let payload = stage.path().join("payload");
            let mut progress = Progress {
                bytes: 0,
                total: 0,
                items: 0,
                count: 1,
                cancel,
                send: &|_| {},
                last: std::time::Instant::now(),
            };
            progress.copy(source, &payload)?;
            cancelled(cancel)?;
            rename_no_replace(&payload, target)?;
            remove(source)
        }
        Err(error) => Err(error),
    }
}

pub fn run(plans: Vec<Transfer>, moving: bool, cancel: Arc<AtomicBool>, send: impl Fn(Event)) {
    let mut total = 0u64;
    let mut sizes = std::collections::HashMap::new();
    for plan in &plans {
        if plan.collision != Collision::Skip {
            let mut size = 0u64;
            let _ = walk(&plan.source, &mut |_, meta| {
                cancelled(&cancel)?;
                if meta.is_file() {
                    size = size.saturating_add(meta.len());
                }
                Ok(())
            });
            total = total.saturating_add(size);
            sizes.insert(plan.source.clone(), size);
        }
    }
    let mut progress = Progress {
        bytes: 0,
        total,
        items: 0,
        count: plans.len(),
        cancel: &cancel,
        send: &send,
        last: std::time::Instant::now(),
    };
    let mut undo = Vec::new();
    let mut errors = Vec::new();
    let mut failed = Vec::new();
    for plan in plans {
        if cancel.load(Ordering::Relaxed) {
            failed.push(plan.source.clone());
            continue;
        }
        if plan.collision == Collision::Skip {
            progress.items += 1;
            continue;
        }
        let result = (|| -> io::Result<()> {
            if plan.source == plan.target {
                return Ok(());
            }
            let parent = plan
                .target
                .parent()
                .ok_or_else(|| io::Error::other("No destination folder"))?;
            if plan.source.symlink_metadata()?.is_dir()
                && parent
                    .canonicalize()?
                    .starts_with(plan.source.canonicalize()?)
            {
                return Err(io::Error::other("A folder cannot be placed inside itself"));
            }
            let stage = tempfile::tempdir_in(parent)?;
            let payload = stage.path().join("payload");
            // Stage copies before touching an existing destination.
            if !moving || plan.source.symlink_metadata()?.dev() != parent.metadata()?.dev() {
                let before = if moving {
                    Some(stamp(&plan.source)?)
                } else {
                    None
                };
                progress.copy(&plan.source, &payload)?;
                if let Some(before) = before {
                    if before != stamp(&plan.source)? {
                        return Err(io::Error::other("Source folder changed during the move"));
                    }
                }
            }
            cancelled(&cancel)?;
            let mut backup = None;
            if plan.target.symlink_metadata().is_ok() && plan.collision == Collision::Replace {
                let dir = tempfile::tempdir_in(parent)?;
                rename_no_replace(&plan.target, &dir.path().join("original"))?;
                backup = Some(dir);
            }
            let commit = if payload.symlink_metadata().is_ok() {
                rename_no_replace(&payload, &plan.target)
                    .and_then(|_| if moving { remove(&plan.source) } else { Ok(()) })
            } else {
                rename_no_replace(&plan.source, &plan.target).map(|_| {
                    progress.bytes = progress
                        .bytes
                        .saturating_add(sizes.get(&plan.source).copied().unwrap_or(0));
                })
            };
            if let Err(error) = commit {
                if let Some(dir) = &backup {
                    if rename_no_replace(&dir.path().join("original"), &plan.target).is_err() {
                        let retained = backup.take().unwrap().keep();
                        return Err(io::Error::other(format!(
                            "{error}. Original preserved at {}",
                            retained.display()
                        )));
                    }
                }
                return Err(error);
            }
            if moving {
                let mut action = record_move(plan.source.clone(), plan.target.clone())?;
                action.backup = backup;
                undo.push(action);
            }
            Ok(())
        })();
        if let Err(error) = result {
            errors.push(format!("{}: {error}", plan.source.display()));
            failed.push(plan.source.clone());
        }
        progress.items += 1;
        progress.report(&plan.target, true);
    }
    send(Event::Done {
        undo,
        errors,
        cancelled: cancel.load(Ordering::Relaxed),
        failed,
    });
}

pub fn trash_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Trash")
}

pub fn trash(paths: &[PathBuf], cancel: &AtomicBool) -> Result<Vec<Undo>, String> {
    let root = trash_root();
    fs::create_dir_all(root.join("files")).map_err(|e| e.to_string())?;
    fs::create_dir_all(root.join("info")).map_err(|e| e.to_string())?;
    for folder in [&root, &root.join("files"), &root.join("info")] {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let mut actions = Vec::new();
    for path in paths {
        let result = (|| -> io::Result<Undo> {
            cancelled(cancel)?;
            let absolute = path
                .parent()
                .ok_or_else(|| io::Error::other("No parent"))?
                .canonicalize()?
                .join(path.file_name().unwrap());
            let name = absolute.file_name().unwrap().to_string_lossy();
            let mut target = root.join("files").join(name.as_ref());
            let mut number = 1;
            loop {
                if target.symlink_metadata().is_err()
                    && !root
                        .join("info")
                        .join(format!(
                            "{}.trashinfo",
                            target.file_name().unwrap().to_string_lossy()
                        ))
                        .exists()
                {
                    break;
                }
                target = root.join("files").join(format!("{name}.{number}"));
                number += 1;
            }
            let info = root.join("info").join(format!(
                "{}.trashinfo",
                target.file_name().unwrap().to_string_lossy()
            ));
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&info)?;
            let encoded = percent_encode(absolute.as_os_str().as_bytes());
            write!(
                file,
                "[Trash Info]\nPath={encoded}\nDeletionDate={}\n",
                chrono::Local::now().format("%Y-%m-%dT%H:%M:%S")
            )?;
            file.sync_all()?;
            if let Err(error) = move_item(&absolute, &target, cancel) {
                let _ = fs::remove_file(&info);
                return Err(error);
            }
            let mut action = record_move(absolute, target)?;
            action.trash_info = Some(info);
            Ok(action)
        })();
        match result {
            Ok(action) => actions.push(action),
            Err(error) => {
                // Roll back a partial batch so Trash never silently loses restore metadata.
                for action in actions {
                    let _ = undo(&action, &AtomicBool::new(false));
                }
                return Err(error.to_string());
            }
        }
    }
    Ok(actions)
}

fn percent_encode(bytes: &[u8]) -> String {
    let mut text = String::new();
    for byte in bytes {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            text.push(*byte as char);
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

pub fn deletion_date(path: &Path) -> Result<String, String> {
    let name = path.file_name().ok_or("No filename")?;
    let info = trash_root()
        .join("info")
        .join(format!("{}.trashinfo", name.to_string_lossy()));
    let text = std::fs::read_to_string(info).map_err(|e| e.to_string())?;
    text.lines()
        .find_map(|line| line.strip_prefix("DeletionDate="))
        .map(|s| s.replace('T', " "))
        .ok_or("Deletion date missing".into())
}

pub fn original_path(item: &Path) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStringExt;
    let root = trash_root();
    if item.parent() != Some(root.join("files").as_path()) {
        return Err("Select an item in Trash".into());
    }
    let info = root.join("info").join(format!(
        "{}.trashinfo",
        item.file_name().ok_or("Missing name")?.to_string_lossy()
    ));
    let text = fs::read_to_string(info).map_err(|e| e.to_string())?;
    let encoded = text
        .lines()
        .find_map(|line| line.strip_prefix("Path="))
        .ok_or("Original location is missing")?;
    let mut bytes = Vec::new();
    let mut input = encoded.as_bytes().iter().copied();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let hex = [
                input.next().ok_or("Broken location")?,
                input.next().ok_or("Broken location")?,
            ];
            bytes.push(
                u8::from_str_radix(
                    std::str::from_utf8(&hex).map_err(|_| "Broken location")?,
                    16,
                )
                .map_err(|_| "Broken location")?,
            );
        } else {
            bytes.push(byte);
        }
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    if !path.is_absolute() {
        return Err("Original location is not absolute".into());
    }
    Ok(path)
}

pub fn restore(item: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let original = original_path(item)?;
    if let Some(parent) = original.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    move_item(item, &original, cancel).map_err(|e| e.to_string())?;
    fs::remove_file(trash_root().join("info").join(format!(
        "{}.trashinfo",
        item.file_name().unwrap().to_string_lossy()
    )))
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn copy_cancel_replace_and_move_undo() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let target = root.path().join("target");
        fs::write(&source, b"new bytes").unwrap();
        fs::write(&target, b"old bytes").unwrap();
        let events = Mutex::new(Vec::new());
        run(
            vec![Transfer {
                source: source.clone(),
                target: target.clone(),
                collision: Collision::Replace,
            }],
            true,
            Arc::new(AtomicBool::new(false)),
            |event| events.lock().unwrap().push(event),
        );
        assert_eq!(fs::read(&target).unwrap(), b"new bytes");
        assert!(!source.exists());
        let Event::Done {
            undo: actions,
            errors,
            cancelled: stopped,
            ..
        } = events.into_inner().unwrap().pop().unwrap()
        else {
            panic!()
        };
        assert!(errors.is_empty() && !stopped);
        undo(
            &actions.into_iter().next().unwrap(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"new bytes");
        assert_eq!(fs::read(&target).unwrap(), b"old bytes");
        run(
            vec![Transfer {
                source: source.clone(),
                target: root.path().join("cancelled"),
                collision: Collision::KeepBoth,
            }],
            false,
            Arc::new(AtomicBool::new(true)),
            |_| {},
        );
        assert!(!root.path().join("cancelled").exists());
        assert!(source.exists());
    }

    #[test]
    fn refuses_recursive_destination_and_changed_undo() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let events = Mutex::new(Vec::new());
        run(
            vec![Transfer {
                source: folder.clone(),
                target: folder.join("nested"),
                collision: Collision::KeepBoth,
            }],
            false,
            Arc::new(AtomicBool::new(false)),
            |event| events.lock().unwrap().push(event),
        );
        assert!(!folder.join("nested").exists());
        let from = root.path().join("before");
        let to = root.path().join("after");
        fs::write(&to, b"original").unwrap();
        let action = record_move(from.clone(), to.clone()).unwrap();
        fs::write(&to, b"changed").unwrap();
        assert!(undo(&action, &AtomicBool::new(false)).is_err());
        assert!(!from.exists());
        assert_eq!(fs::read(to).unwrap(), b"changed");
    }
    #[test]
    fn cancellation_interrupts_file_copy_before_commit() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("large");
        let staged = root.path().join("staged");
        fs::write(&source, vec![7u8; 512 * 1024]).unwrap();
        let cancel = AtomicBool::new(false);
        let send = |_: Event| cancel.store(true, Ordering::Relaxed);
        let mut progress = Progress {
            bytes: 0,
            total: 512 * 1024,
            items: 0,
            count: 1,
            cancel: &cancel,
            send: &send,
            last: std::time::Instant::now() - std::time::Duration::from_secs(1),
        };
        assert_eq!(
            progress.copy(&source, &staged).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(source.metadata().unwrap().len(), 512 * 1024);
        assert!(staged.metadata().unwrap().len() < 512 * 1024);
    }
    #[test]
    fn transfer_retry_only_includes_failed_sources() {
        let root = tempfile::tempdir().unwrap();
        let good = root.path().join("good");
        let missing = root.path().join("missing");
        fs::write(&good, b"data").unwrap();
        let events = std::cell::RefCell::new(Vec::new());
        run(
            vec![
                Transfer {
                    source: good.clone(),
                    target: root.path().join("copied"),
                    collision: Collision::KeepBoth,
                },
                Transfer {
                    source: missing.clone(),
                    target: root.path().join("other"),
                    collision: Collision::KeepBoth,
                },
            ],
            false,
            Arc::new(AtomicBool::new(false)),
            |event| events.borrow_mut().push(event),
        );
        let Event::Done { failed, errors, .. } = events.into_inner().pop().unwrap() else {
            panic!()
        };
        assert_eq!(failed, vec![missing]);
        assert_eq!(errors.len(), 1);
        assert_eq!(fs::read(root.path().join("copied")).unwrap(), b"data");
        let events = std::cell::RefCell::new(Vec::new());
        run(
            vec![Transfer {
                source: good.clone(),
                target: root.path().join("cancelled"),
                collision: Collision::KeepBoth,
            }],
            false,
            Arc::new(AtomicBool::new(true)),
            |event| events.borrow_mut().push(event),
        );
        let Event::Done {
            failed, cancelled, ..
        } = events.into_inner().pop().unwrap()
        else {
            panic!()
        };
        assert!(cancelled);
        assert_eq!(failed, vec![good]);
        assert!(!root.path().join("cancelled").exists());
    }
}
