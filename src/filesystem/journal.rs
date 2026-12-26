//! Crash-safe transfer journal so interrupted copy/move batches can be resumed.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub paths: Vec<PathBuf>,
    pub destination: PathBuf,
    pub moving: bool,
}

fn journal_path() -> PathBuf {
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("shark")
        .join("transfer_journal.json")
}

fn load_from(path: &Path) -> Vec<JournalEntry> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_to(path: &Path, entries: &[JournalEntry]) {
    if entries.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let _ = std::fs::create_dir_all(parent);
        if let Ok(data) = serde_json::to_vec(entries)
            && let Ok(mut file) = tempfile::NamedTempFile::new_in(parent)
            && file
                .write_all(&data)
                .and_then(|_| file.as_file().sync_all())
                .is_ok()
        {
            let _ = file.persist(path);
        }
    }
}

fn clear_at(path: &Path) {
    let _ = std::fs::remove_file(path);
}

pub fn load() -> Vec<JournalEntry> {
    load_from(&journal_path())
}

pub fn save(entries: &[JournalEntry]) {
    save_to(&journal_path(), entries);
}

pub fn clear() {
    clear_at(&journal_path());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("transfer_journal.json");
        assert!(load_from(&path).is_empty());

        let entries = vec![
            JournalEntry {
                paths: vec![PathBuf::from("/tmp/a.txt"), PathBuf::from("/tmp/b.txt")],
                destination: PathBuf::from("/tmp/dest1"),
                moving: true,
            },
            JournalEntry {
                paths: vec![PathBuf::from("/tmp/c.txt")],
                destination: PathBuf::from("/tmp/dest2"),
                moving: false,
            },
        ];

        save_to(&path, &entries);
        assert!(path.is_file());
        assert_eq!(load_from(&path), entries);
    }

    #[test]
    fn empty_save_and_clear_remove_journal_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transfer_journal.json");
        let entries = vec![JournalEntry {
            paths: vec![PathBuf::from("/tmp/a.txt")],
            destination: PathBuf::from("/tmp/dest"),
            moving: false,
        }];

        save_to(&path, &entries);
        assert!(path.exists());

        save_to(&path, &[]);
        assert!(!path.exists());
        assert!(load_from(&path).is_empty());

        save_to(&path, &entries);
        assert!(path.exists());
        clear_at(&path);
        assert!(!path.exists());
        clear_at(&path);
        assert!(!path.exists());
    }

    #[test]
    fn corrupt_or_invalid_json_returns_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transfer_journal.json");

        std::fs::write(&path, "{not valid json").unwrap();
        assert!(load_from(&path).is_empty());

        std::fs::write(&path, r#"{"unexpected": 123}"#).unwrap();
        assert!(load_from(&path).is_empty());
    }
}
