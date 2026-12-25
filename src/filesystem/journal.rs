//! Crash-safe transfer journal so interrupted copy/move batches can be resumed.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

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

pub fn load() -> Vec<JournalEntry> {
    let path = journal_path();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(entries: &[JournalEntry]) {
    let path = journal_path();
    if entries.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
        if let Ok(data) = serde_json::to_vec(entries)
            && let Ok(mut file) = tempfile::NamedTempFile::new_in(parent)
            && file.write_all(&data).and_then(|_| file.as_file().sync_all()).is_ok()
        {
            let _ = file.persist(path);
        }
    }
}

pub fn clear() {
    let _ = std::fs::remove_file(journal_path());
}
