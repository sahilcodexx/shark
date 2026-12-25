//! File operations (delete, rename, create folder, open) for Shark.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Generate a unique destination path if a conflict exists (e.g. "report (1).pdf").
pub fn get_unique_path(parent: &Path, name: &str) -> PathBuf {
    let target = parent.join(name);
    if !target.exists() {
        return target;
    }

    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|e| e.to_str());

    let mut counter = 1;
    loop {
        let new_name = match ext {
            Some(e) => format!("{} ({}).{}", stem, counter, e),
            None => format!("{} ({})", stem, counter),
        };
        let candidate = parent.join(new_name);
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Open a path with the desktop default application (xdg-open).
pub fn open_path(path: &Path) {
    let _ = std::process::Command::new("xdg-open")
        .arg(path)
        .spawn();
}

/// Sum the logical size of regular files without following symbolic links.
pub fn folder_size(path: &Path, cancelled: &AtomicBool) -> std::io::Result<u64> {
    let mut pending = vec![path.to_path_buf()];
    let mut bytes = 0u64;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory)? {
            if cancelled.load(Ordering::Relaxed) {
                return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
            }
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_file() {
                bytes = bytes.saturating_add(metadata.len());
            } else if metadata.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    Ok(bytes)
}

/// Ask the desktop portal to pick an application for a regular file.
pub async fn open_file_with(path: &Path) -> Result<(), String> {
    use ashpd::desktop::{ResponseError, open_uri::OpenFileRequest};
    use std::os::unix::fs::OpenOptionsExt;

    if !path.is_file() {
        return Err("Select a regular file to open with another application.".into());
    }
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK)
        .open(path).map_err(|error| error.to_string())?;
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err("The selected item is no longer a regular file.".into());
    }
    let result = match OpenFileRequest::default().ask(true).send_file(&file).await {
        Ok(request) => request.response(),
        Err(error) => Err(error),
    };
    match result {
        Ok(()) | Err(ashpd::Error::Response(ResponseError::Cancelled)) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

/// Open path in terminal.
pub fn open_in_terminal(path: &Path) {
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    let _ = std::process::Command::new("xdg-terminal-exec")
        .current_dir(folder)
        .spawn()
        .or_else(|_| {
            let term = std::env::var("TERMINAL").unwrap_or_else(|_| "x-terminal-emulator".to_string());
            std::process::Command::new(&term)
                .current_dir(folder)
                .spawn()
        })
        .or_else(|_| {
            std::process::Command::new("alacritty")
                .current_dir(folder)
                .spawn()
        })
        .or_else(|_| {
            std::process::Command::new("gnome-terminal")
                .arg(format!("--working-directory={}", folder.display()))
                .spawn()
        })
        .or_else(|_| {
            std::process::Command::new("xterm")
                .current_dir(folder)
                .spawn()
        });
}

/// Permanently delete files or directories without moving to trash.
pub fn delete_paths_permanent(paths: &[PathBuf]) -> Result<usize, String> {
    let mut deleted = 0;
    for path in paths {
        if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(path)
                .map_err(|e| format!("Failed to delete directory {:?}: {}", path, e))?;
        } else {
            std::fs::remove_file(path)
                .map_err(|e| format!("Failed to delete file {:?}: {}", path, e))?;
        }
        deleted += 1;
    }
    Ok(deleted)
}

/// Rename a file or directory.
pub fn rename_path(src: &Path, new_name: &str) -> Result<PathBuf, String> {
    if new_name.trim().is_empty() {
        return Err("Filename cannot be empty".to_string());
    }
    if matches!(new_name, "." | "..") || new_name.contains('/') || new_name.contains('\0') {
        return Err("Filename contains invalid characters".to_string());
    }

    let parent = src.parent().ok_or_else(|| "Source has no parent".to_string())?;
    let dst = parent.join(new_name);

    if dst == src {
        return Ok(dst);
    }

    use std::os::unix::ffi::OsStrExt;
    let source = std::ffi::CString::new(src.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let target = std::ffi::CString::new(dst.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // Both C strings stay alive for the call. NOREPLACE also protects dangling symlinks.
    let result = unsafe {
        libc::renameat2(libc::AT_FDCWD, source.as_ptr(), libc::AT_FDCWD, target.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if result != 0 {
        return Err(format!("Rename failed: {}", std::io::Error::last_os_error()));
    }
    Ok(dst)
}

/// Create a new folder.
pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    if name.trim().is_empty() {
        return Err("Folder name cannot be empty".to_string());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("Folder name contains invalid characters".to_string());
    }

    let target = parent.join(name);
    if target.exists() {
        return Err(format!("A folder named '{}' already exists", name));
    }

    std::fs::create_dir_all(&target).map_err(|e| format!("Failed to create folder: {}", e))?;
    Ok(target)
}
