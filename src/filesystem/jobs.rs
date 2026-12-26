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

pub const MAX_UNDO_STEPS: usize = 32;
pub const MAX_UNDO_BACKUP_BYTES: u64 = 256 * 1024 * 1024;

pub struct Undo {
    from: PathBuf,
    to: PathBuf,
    stamp: Vec<u8>,
    backup: Option<tempfile::TempDir>,
    backup_bytes: u64,
    trash_info: Option<PathBuf>,
}

impl Undo {
    pub fn backup_bytes(&self) -> u64 {
        self.backup_bytes
    }
}

fn path_size_capped(path: &Path, limit: u64) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(meta) = current.symlink_metadata() else {
            continue;
        };
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if let Ok(entries) = fs::read_dir(&current) {
                for entry in entries.flatten() {
                    stack.push(entry.path());
                }
            }
        } else {
            total = total.saturating_add(meta.len());
            if total > limit {
                return total;
            }
        }
    }
    total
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
        backup_bytes: 0,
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
    paused: &'a AtomicBool,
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
                wait_if_paused(self.cancel, self.paused)?;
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
            let idle_pause = AtomicBool::new(false);
            let mut progress = Progress {
                bytes: 0,
                total: 0,
                items: 0,
                count: 1,
                cancel,
                paused: &idle_pause,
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

fn wait_if_paused(cancel: &AtomicBool, paused: &AtomicBool) -> io::Result<()> {
    while paused.load(Ordering::Relaxed) {
        cancelled(cancel)?;
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    cancelled(cancel)
}

pub fn run(plans: Vec<Transfer>, moving: bool, cancel: Arc<AtomicBool>, send: impl Fn(Event)) {
    let paused = AtomicBool::new(false);
    run_pausable(plans, moving, &cancel, &paused, send);
}

pub fn run_pausable(
    plans: Vec<Transfer>,
    moving: bool,
    cancel: &AtomicBool,
    paused: &AtomicBool,
    send: impl Fn(Event),
) {
    let mut total = 0u64;
    let mut sizes = std::collections::HashMap::new();
    for plan in &plans {
        if plan.collision != Collision::Skip {
            let mut size = 0u64;
            let _ = walk(&plan.source, &mut |_, meta| {
                cancelled(cancel)?;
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
        cancel,
        paused,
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
        if wait_if_paused(cancel, paused).is_err() {
            failed.push(plan.source.clone());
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
            cancelled(cancel)?;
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
                if let Some(dir) = &backup {
                    let bytes =
                        path_size_capped(&dir.path().join("original"), MAX_UNDO_BACKUP_BYTES);
                    if bytes <= MAX_UNDO_BACKUP_BYTES {
                        let mut action = record_move(plan.source.clone(), plan.target.clone())?;
                        action.backup = backup;
                        action.backup_bytes = bytes;
                        undo.push(action);
                    }
                    // Otherwise drop `backup` now so large replaced items do not stay hidden in `.tmp*`.
                } else {
                    undo.push(record_move(plan.source.clone(), plan.target.clone())?);
                }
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

/// Choose the FreeDesktop Trash directory for `path`, preferring `<mount>/.Trash-$UID`
/// when `path` lives on a different writable filesystem than the home Trash.
pub fn trash_root_for_path(path: &Path) -> PathBuf {
    let default_root = trash_root();
    let Ok(meta) = path.symlink_metadata() else {
        return default_root;
    };
    let dev = meta.dev();
    let default_dev = default_root
        .ancestors()
        .find_map(|ancestor| ancestor.metadata().ok())
        .map(|m| m.dev());
    if default_dev == Some(dev) {
        return default_root;
    }
    let mut mount = if meta.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().unwrap_or(path).to_path_buf()
    };
    while let Some(parent) = mount.parent() {
        if parent == mount {
            break;
        }
        match parent.metadata() {
            Ok(pm) if pm.dev() == dev => mount = parent.to_path_buf(),
            _ => break,
        }
    }
    let uid = unsafe { libc::geteuid() };
    let shared = mount.join(".Trash");
    if let Ok(sm) = shared.symlink_metadata()
        && sm.is_dir()
        && !sm.is_symlink()
        && (sm.mode() & 0o1000) != 0
    {
        let candidate = shared.join(uid.to_string());
        if fs::create_dir_all(candidate.join("files")).is_ok()
            && fs::create_dir_all(candidate.join("info")).is_ok()
        {
            return candidate;
        }
    }
    let candidate = mount.join(format!(".Trash-{uid}"));
    if fs::create_dir_all(candidate.join("files")).is_ok()
        && fs::create_dir_all(candidate.join("info")).is_ok()
    {
        return candidate;
    }
    default_root
}

fn trash_root_for_item(item: &Path) -> PathBuf {
    item.parent()
        .and_then(|files| files.parent())
        .map(Path::to_path_buf)
        .unwrap_or_else(trash_root)
}

pub fn trash(paths: &[PathBuf], cancel: &AtomicBool) -> Result<Vec<Undo>, String> {
    let mut actions = Vec::new();
    for path in paths {
        let root = trash_root_for_path(path);
        fs::create_dir_all(root.join("files")).map_err(|e| e.to_string())?;
        fs::create_dir_all(root.join("info")).map_err(|e| e.to_string())?;
        for folder in [&root, &root.join("files"), &root.join("info")] {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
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
            let encoded = crate::utils::percent_encode_path(&absolute.to_string_lossy());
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

pub fn deletion_date(path: &Path) -> Result<String, String> {
    let name = path.file_name().ok_or("No filename")?;
    let info = trash_root_for_item(path)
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
    let root = trash_root_for_item(item);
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
    fs::remove_file(trash_root_for_item(item).join("info").join(format!(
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
        let paused = AtomicBool::new(false);
        let send = |_: Event| cancel.store(true, Ordering::Relaxed);
        let mut progress = Progress {
            bytes: 0,
            total: 512 * 1024,
            items: 0,
            count: 1,
            cancel: &cancel,
            paused: &paused,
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

/// Reverse a supported operation and return its inverse for session-local redo.
pub fn undo_reversible(action: &Undo, cancel: &AtomicBool) -> Result<Option<Undo>, String> {
    let reversible = action.backup.is_none() && action.trash_info.is_none();
    undo(action, cancel)?;
    if reversible {
        record_move(action.to.clone(), action.from.clone())
            .map(Some)
            .map_err(|e| e.to_string())
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod redo_tests {
    use super::*;
    #[test]
    fn reverse_moves_round_trip_and_preserve_collision_checks() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        let b = t.path().join("b");
        fs::write(&b, "data").unwrap();
        let undo = record_move(a.clone(), b.clone()).unwrap();
        let redo = undo_reversible(&undo, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert!(a.exists() && !b.exists());
        let undo = undo_reversible(&redo, &AtomicBool::new(false))
            .unwrap()
            .unwrap();
        assert!(b.exists() && !a.exists());
        fs::write(&a, "occupied").unwrap();
        assert!(undo_reversible(&undo, &AtomicBool::new(false)).is_err());
        assert_eq!(fs::read_to_string(a).unwrap(), "occupied");
        assert_eq!(fs::read_to_string(b).unwrap(), "data");
    }

    #[test]
    fn replace_move_tracks_backup_bytes_and_size_cap_stops_early() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("src.txt");
        let target = root.path().join("dst.txt");
        fs::write(&source, b"new").unwrap();
        fs::write(&target, b"old bytes").unwrap();
        let events = std::cell::RefCell::new(Vec::new());
        run(
            vec![Transfer {
                source,
                target,
                collision: Collision::Replace,
            }],
            true,
            Arc::new(AtomicBool::new(false)),
            |event| events.borrow_mut().push(event),
        );
        let Event::Done { undo, errors, .. } = events.into_inner().pop().unwrap() else {
            panic!()
        };
        assert!(errors.is_empty());
        assert_eq!(undo.len(), 1);
        assert_eq!(undo[0].backup_bytes(), 9);

        let dir = root.path().join("tree");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a"), vec![0u8; 64]).unwrap();
        fs::write(dir.join("b"), vec![0u8; 64]).unwrap();
        assert!(path_size_capped(&dir, 32) > 32);
        assert_eq!(path_size_capped(&dir, 256), 128);
    }

    #[test]
    fn trash_and_restore_handle_encoding_collisions_occupied_target_and_rollback() {
        if std::env::var_os("SHARK_TRASH_TEST_CHILD").is_none() {
            let data_home = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
    .args(["--exact", "filesystem::jobs::redo_tests::trash_and_restore_handle_encoding_collisions_occupied_target_and_rollback"])
    .env("XDG_DATA_HOME", data_home.path())
    .env("SHARK_TRASH_TEST_CHILD", "1")
    .status()
    .unwrap();
            assert!(status.success());
            return;
        }

        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("my files");
        fs::create_dir(&folder).unwrap();
        let file_a = folder.join("note.txt");
        fs::write(&file_a, b"first").unwrap();
        let cancel = AtomicBool::new(false);

        // First trash writes percent-encoded Path= and DeletionDate=.
        let actions = trash(&[file_a.clone()], &cancel).unwrap();
        assert!(!file_a.exists());
        let trashed_a = actions[0].to.clone();
        let info_a = actions[0].trash_info.clone().unwrap();
        let info_text = fs::read_to_string(&info_a).unwrap();
        assert!(info_text.contains("my%20files/note.txt"));
        assert_eq!(
            original_path(&trashed_a).unwrap(),
            file_a.canonicalize().unwrap_or(file_a.clone())
        );

        // Collision numbering keeps both trashed copies.
        fs::write(&file_a, b"second").unwrap();
        let actions2 = trash(&[file_a.clone()], &cancel).unwrap();
        let trashed_b = actions2[0].to.clone();
        assert_ne!(trashed_a, trashed_b);
        assert!(
            trashed_b
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(".1")
        );

        // Rollback when a later item fails leaves earlier files untouched with no leftover .trashinfo.
        let good = folder.join("good.txt");
        fs::write(&good, b"stay").unwrap();
        let missing = folder.join("missing.txt");
        assert!(trash(&[good.clone(), missing], &cancel).is_err());
        assert_eq!(fs::read(&good).unwrap(), b"stay");
        assert!(!trash_root().join("info/good.txt.trashinfo").exists());

        // Restore refuses an occupied destination and succeeds once free.
        fs::write(&file_a, b"occupied").unwrap();
        assert!(restore(&trashed_a, &cancel).is_err());
        assert_eq!(fs::read(&file_a).unwrap(), b"occupied");
        assert!(trashed_a.exists());

        fs::remove_file(&file_a).unwrap();
        restore(&trashed_a, &cancel).unwrap();
        assert_eq!(fs::read(&file_a).unwrap(), b"first");
        assert!(!trashed_a.exists());
        assert!(!info_a.exists());
    }
}
