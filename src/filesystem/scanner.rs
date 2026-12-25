//! Asynchronous, incremental directory scanner for the Shark file manager.

use crate::models::file_entry::FileEntry;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// Messages sent from the background scanner to the UI thread.
#[derive(Debug)]
pub enum ScanMessage {
    /// A progressive batch of loaded file entries.
    Batch(Vec<FileEntry>),
    /// Scanning has finished successfully with totals.
    Completed {
        total_items: usize,
        total_bytes: u64,
    },
    /// Scanning encountered an error.
    Error(String),
}

/// Asynchronously scans a directory in a background worker thread.
/// Uses native Linux POSIX readdir / getdents64 for maximum speed (<1ms scanning),
/// delivering the first screenful of items immediately and the rest progressively.
pub fn scan_directory_async(
    dir: PathBuf,
    cancellable: Arc<AtomicBool>,
    sender: Sender<ScanMessage>,
) {
    std::thread::spawn(move || {
        if cancellable.load(Ordering::Relaxed) {
            return;
        }

        let dir_to_scan = if dir.to_string_lossy().starts_with("trash://") {
            dirs::data_local_dir()
                .map(|p| p.join("Trash/files"))
                .unwrap_or_else(|| dir.clone())
        } else {
            dir
        };

        if dirs::data_local_dir().is_some_and(|data| dir_to_scan == data.join("Trash/files"))
            && matches!(std::fs::symlink_metadata(&dir_to_scan), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            let _ = sender.send(ScanMessage::Completed { total_items: 0, total_bytes: 0 });
            return;
        }

        if let Err(e) = scan_with_native_fs(&dir_to_scan, &cancellable, &sender) {
            let _ = sender.send(ScanMessage::Error(e.to_string()));
        }
    });
}

/// High-speed native directory scanner using std::fs::read_dir (POSIX getdents64).
fn scan_with_native_fs(
    dir: &Path,
    cancellable: &Arc<AtomicBool>,
    sender: &Sender<ScanMessage>,
) -> std::io::Result<()> {
    if !dir.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Path does not exist: {}", dir.display()),
        ));
    }

    let read_dir = std::fs::read_dir(dir)?;
    let mut entries = Vec::with_capacity(128);
    let mut total_items = 0;
    let mut total_bytes = 0;

    for res in read_dir {
        if cancellable.load(Ordering::Relaxed) {
            return Ok(());
        }

        if let Ok(fs_entry) = res {
            if let Ok(entry) = FileEntry::from_dir_entry(&fs_entry) {
                total_items += 1;
                total_bytes += entry.size;
                entries.push(entry);

                // Send the first batch (48 items) immediately so the screen paints instantly (<1ms),
                // then stream progressive batches of 128 items so large folders stay silky smooth.
                if (entries.len() >= 48 && total_items == entries.len()) || entries.len() >= 128 {
                    let batch = std::mem::replace(&mut entries, Vec::with_capacity(256));
                    let _ = sender.send(ScanMessage::Batch(batch));
                }
            }
        }
    }

    if cancellable.load(Ordering::Relaxed) {
        return Ok(());
    }

    if !entries.is_empty() {
        let _ = sender.send(ScanMessage::Batch(entries));
    }

    let _ = sender.send(ScanMessage::Completed {
        total_items,
        total_bytes,
    });

    Ok(())
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut retry) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            retry = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            retry += 1;
            ti = retry;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Asynchronously search directory recursively for items matching a query string.
pub fn recursive_search_async(
    dir: PathBuf,
    query: String,
    cancellable: Arc<AtomicBool>,
    sender: Sender<ScanMessage>,
) {
    recursive_search_with_options(dir, query, false, false, true, usize::MAX, cancellable, sender);
}

/// Configurable recursive search supporting default/gitignore skips, glob patterns, and caps.
#[allow(clippy::too_many_arguments)]
pub fn recursive_search_with_options(
    dir: PathBuf,
    query: String,
    ignore_junk: bool,
    case_sensitive: bool,
    show_hidden: bool,
    max_results: usize,
    cancellable: Arc<AtomicBool>,
    sender: Sender<ScanMessage>,
) {
    std::thread::spawn(move || {
        if cancellable.load(Ordering::Relaxed) {
            return;
        }

        if !dir.exists() {
            let _ = sender.send(ScanMessage::Error(format!(
                "Path does not exist: {}",
                dir.display()
            )));
            return;
        }

        let trimmed = query.trim();
        let q = if case_sensitive {
            trimmed.to_string()
        } else {
            trimmed.to_lowercase()
        };
        let is_glob = q.contains('*') || q.contains('?');
        let mut stack = vec![dir];
        let mut entries = Vec::with_capacity(64);
        let mut total_items = 0;
        let mut total_bytes = 0;

        while let Some(current_dir) = stack.pop() {
            if cancellable.load(Ordering::Relaxed) || total_items >= max_results {
                break;
            }
            let ignored: Vec<String> = if ignore_junk {
                std::fs::read_to_string(current_dir.join(".gitignore"))
                    .ok()
                    .map(|text| {
                        text.lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
                            .map(|l| l.trim_end_matches('/').to_string())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            if let Ok(read_dir) = std::fs::read_dir(&current_dir) {
                for res in read_dir {
                    if cancellable.load(Ordering::Relaxed) || total_items >= max_results {
                        break;
                    }

                    if let Ok(fs_entry) = res
                        && let Ok(entry) = FileEntry::from_dir_entry(&fs_entry)
                    {
                        if !show_hidden && entry.is_hidden {
                            continue;
                        }
                        if ignore_junk
                            && (matches!(
                                entry.name.as_str(),
                                ".git" | "node_modules" | "target" | ".cache"
                            ) || ignored.iter().any(|pat| glob_match(pat, &entry.name)))
                        {
                            continue;
                        }
                        if entry.is_directory && !entry.is_symlink {
                            stack.push(entry.path.clone());
                        }

                        let hay = if case_sensitive {
                            &entry.name
                        } else {
                            &entry.name_lower
                        };
                        let matches = if is_glob {
                            glob_match(&q, hay)
                        } else {
                            hay.contains(&q)
                        };
                        if matches {
                            total_items += 1;
                            total_bytes += entry.size;
                            entries.push(entry);

                            if entries.len() >= 64 {
                                let batch =
                                    std::mem::replace(&mut entries, Vec::with_capacity(64));
                                let _ = sender.send(ScanMessage::Batch(batch));
                            }
                        }
                    }
                }
            }
        }

        if !entries.is_empty() {
            let _ = sender.send(ScanMessage::Batch(entries));
        }

        let _ = sender.send(ScanMessage::Completed {
            total_items,
            total_bytes,
        });
    });
}
