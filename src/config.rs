//! Configuration module for the Shark file manager.
//! Handles application settings and preferences persistence.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeFilter {
    #[default]
    All,
    Folders,
    Documents,
    Images,
    Media,
    Code,
    Archives,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateFilter {
    #[default]
    Any,
    Today,
    Last7Days,
    Last30Days,
    ThisYear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeFilter {
    #[default]
    Any,
    Small,  // < 1 MB
    Medium, // 1 MB - 100 MB
    Large,  // > 100 MB
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTab {
    pub path: PathBuf,
    #[serde(default)]
    pub scroll_y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSearch {
    pub root: PathBuf,
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderView {
    pub view: String,
    pub sort: String,
    pub reversed: bool,
    pub folders_first: bool,
    pub zoom: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDef {
    pub name: String,
    pub color: String,
}

pub fn default_tag_defs() -> Vec<TagDef> {
    [
        ("Important", "ff453a"),
        ("Urgent", "ff9f0a"),
        ("Review", "ffd60a"),
        ("Work", "30d158"),
        ("Personal", "0a84ff"),
        ("Ideas", "bf5af2"),
    ]
    .into_iter()
    .map(|(name, color)| TagDef {
        name: name.to_string(),
        color: color.to_string(),
    })
    .collect()
}

/// Application configuration settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub productivity: crate::filesystem::productivity::Preferences,
    /// The last visited directory path
    pub last_directory: Option<PathBuf>,
    /// Show hidden files
    pub show_hidden: bool,
    /// View mode: "grid" or "list"
    pub view_mode: String,
    /// Sort column: "name", "size", "modified", "type"
    pub sort_by: String,
    /// Sort reversed (descending)
    pub sort_reversed: bool,
    #[serde(default = "default_folders_first")]
    pub sort_folders_first: bool,
    #[serde(default)]
    pub type_filter: TypeFilter,
    #[serde(default)]
    pub date_filter: DateFilter,
    #[serde(default)]
    pub size_filter: SizeFilter,
    /// User bookmarks
    pub bookmarks: Vec<PathBuf>,
    #[serde(default)]
    pub tags: std::collections::BTreeMap<PathBuf, Vec<String>>,
    #[serde(default = "default_tag_defs")]
    pub tag_defs: Vec<TagDef>,
    /// Window default width
    pub window_width: i32,
    /// Window default height
    pub window_height: i32,
    /// Background opacity mode: "solid" (plain simple background) or "glass" (translucent acrylic/glass)
    #[serde(default = "default_background_mode")]
    pub background_mode: String,
    /// Theme appearance mode: "system", "light", "dark"
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Previous default inode/directory handler so disabling Shark restores it
    #[serde(default)]
    pub previous_file_manager: Option<String>,
    /// Interface font size in pixels (default 14.0)
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    #[serde(default)]
    pub session_tabs: Vec<SessionTab>,
    #[serde(default)]
    pub active_tab: usize,
    #[serde(default)]
    pub split_path: Option<PathBuf>,
    #[serde(default)]
    pub active_on_right: bool,
    #[serde(default)]
    pub saved_searches: Vec<SavedSearch>,
    #[serde(default)]
    pub folder_views: std::collections::BTreeMap<PathBuf, FolderView>,
    #[serde(default)]
    pub shortcuts: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub high_contrast: bool,
    #[serde(default = "default_true")]
    pub enable_thumbnails: bool,
    #[serde(default)]
    pub show_col_permissions: bool,
    #[serde(default)]
    pub show_col_owner: bool,
    #[serde(default)]
    pub show_col_ext: bool,
}

fn default_true() -> bool {
    true
}

fn default_folders_first() -> bool {
    true
}

fn default_background_mode() -> String {
    "frosted".to_string()
}

fn default_theme() -> String {
    "system".to_string()
}

fn default_zoom() -> f32 {
    110.
}

fn default_font_size() -> f32 {
    14.0
}

impl Default for Config {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let default_bookmarks = vec![
            home.join("Documents"),
            home.join("Downloads"),
            home.join("Pictures"),
            home.join("Music"),
            home.join("Videos"),
        ]
        .into_iter()
        .filter(|p| p.exists())
        .collect();

        Self {
            productivity: Default::default(),
            last_directory: Some(home),
            show_hidden: false,
            view_mode: "grid".to_string(),
            sort_by: "name".to_string(),
            sort_reversed: false,
            sort_folders_first: true,
            type_filter: TypeFilter::default(),
            date_filter: DateFilter::default(),
            size_filter: SizeFilter::default(),
            bookmarks: default_bookmarks,
            tags: Default::default(),
            tag_defs: default_tag_defs(),
            window_width: 1024,
            window_height: 700,
            background_mode: "frosted".to_string(),
            theme: "system".to_string(),
            previous_file_manager: None,
            font_size: 14.0,
            zoom: default_zoom(),
            session_tabs: Vec::new(),
            active_tab: 0,
            split_path: None,
            active_on_right: false,
            saved_searches: Vec::new(),
            folder_views: Default::default(),
            shortcuts: Default::default(),
            reduced_motion: false,
            high_contrast: false,
            enable_thumbnails: true,
            show_col_permissions: false,
            show_col_owner: false,
            show_col_ext: false,
        }
    }
}

impl Config {
    pub fn standard_folders() -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for path in [
            dirs::document_dir(),
            dirs::download_dir(),
            dirs::picture_dir(),
            dirs::audio_dir(),
            dirs::video_dir(),
        ]
        .into_iter()
        .flatten()
        {
            if path.is_dir() && !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths
    }
}

impl Config {
    /// Get the configuration file path: ~/.config/shark/config.json
    fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("shark")
            .join("config.json")
    }

    /// Load configuration from disk, backing up malformed files instead of silently overwriting them.
    pub fn load() -> Self {
        Self::load_with_warning().0
    }

    /// Load configuration from disk along with an optional user-facing warning if loading failed.
    pub fn load_with_warning() -> (Self, Option<String>) {
        Self::load_from_path(&Self::config_path())
    }

    fn load_from_path(path: &Path) -> (Self, Option<String>) {
        let content = match std::fs::read_to_string(path) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(err) => {
                return (
                    Self::default(),
                    Some(format!(
                        "Could not read settings at {}: {err}. Using defaults.",
                        path.display()
                    )),
                );
            }
        };
        match serde_json::from_str::<Config>(&content) {
            Ok(config) => (config, None),
            Err(err) => {
                let warning = match Self::backup_corrupt_config(path) {
                    Ok(backup) => format!(
                        "Settings file was invalid ({err}). Original backed up to {}. Using defaults.",
                        backup.display()
                    ),
                    Err(backup_err) => format!(
                        "Settings file was invalid ({err}) and could not be backed up ({backup_err}). Original left untouched; using defaults."
                    ),
                };
                (Self::default(), Some(warning))
            }
        }
    }

    fn backup_corrupt_config(path: &Path) -> std::io::Result<PathBuf> {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "config.json".to_string());
        for attempt in 0..100u32 {
            let backup_name = if attempt == 0 {
                format!("{name}.bak-{secs}")
            } else {
                format!("{name}.bak-{secs}-{attempt}")
            };
            let backup = parent.join(backup_name);
            match crate::filesystem::jobs::rename_no_replace(path, &backup) {
                Ok(()) => return Ok(backup),
                Err(err) if err.raw_os_error() == Some(libc::EEXIST) => continue,
                Err(err) => return Err(err),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "Could not pick a backup filename",
        ))
    }

    fn is_unrecoverable(path: &Path) -> bool {
        match std::fs::read_to_string(path) {
            Ok(content) => serde_json::from_str::<Config>(&content).is_err(),
            Err(err) => err.kind() != std::io::ErrorKind::NotFound,
        }
    }

    /// Atomically read-modify-write config on disk under an in-process mutex so
    /// unrelated fields updated by other actions/windows are not clobbered.
    pub fn update<F: FnOnce(&mut Config)>(f: F) -> Option<Config> {
        static CONFIG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = CONFIG_LOCK.lock().ok()?;
        let path = Self::config_path();
        if Self::is_unrecoverable(&path) {
            log::warn!(
                "Refusing to overwrite unreadable or invalid config at {}",
                path.display()
            );
            return None;
        }
        let mut config = match std::fs::read_to_string(&path) {
            Ok(content) => serde_json::from_str::<Config>(&content).ok()?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return None,
        };
        f(&mut config);
        config.write_to_path(&path);
        Some(config)
    }

    /// Save configuration to disk unless an unreadable or malformed file is still present.
    pub fn save(&self) {
        let path = Self::config_path();
        if Self::is_unrecoverable(&path) {
            log::warn!(
                "Refusing to overwrite unreadable or invalid config at {}",
                path.display()
            );
            return;
        }
        self.write_to_path(&path);
    }

    fn write_to_path(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            use std::io::Write;
            if let Some(parent) = path.parent() {
                if let Ok(mut file) = tempfile::NamedTempFile::new_in(parent) {
                    if file
                        .write_all(&json)
                        .and_then(|_| file.as_file().sync_all())
                        .is_ok()
                    {
                        let _ = file.persist(path);
                    }
                }
            }
        }
    }

    /// Get current starting directory (fallback to user home).
    pub fn current_directory(&self) -> PathBuf {
        if let Some(ref dir) = self.last_directory
            && dir.exists()
            && dir.is_dir()
        {
            return dir.clone();
        }
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
    }

    pub fn toggle_tag(&mut self, path: &Path, label: &str) {
        let tags = self.tags.entry(path.to_path_buf()).or_default();
        if let Some(index) = tags.iter().position(|tag| tag == label) {
            tags.remove(index);
        } else {
            tags.push(label.to_owned());
        }
        if tags.is_empty() {
            self.tags.remove(path);
        }
    }

    /// Add a path to bookmarks if not already present.
    pub fn add_bookmark<P: AsRef<Path>>(&mut self, path: P) {
        let path_buf = path.as_ref().to_path_buf();
        if !self.bookmarks.contains(&path_buf) {
            self.bookmarks.push(path_buf);
            self.save();
        }
    }

    /// Remove a path from bookmarks.
    pub fn remove_bookmark<P: AsRef<Path>>(&mut self, path: P) {
        let path_buf = path.as_ref();
        self.bookmarks.retain(|p| p != path_buf);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_config_is_backed_up_with_warning() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.json");
        std::fs::write(&path, "{not valid json").unwrap();

        let (cfg, warning) = Config::load_from_path(&path);
        assert!(warning.is_some());
        assert_eq!(cfg.view_mode, "grid");
        assert!(!path.exists());

        let backups: Vec<_> = std::fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().starts_with("config.json.bak-"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            std::fs::read_to_string(backups[0].path()).unwrap(),
            "{not valid json"
        );
    }

    #[test]
    fn missing_config_returns_default_without_warning() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("missing.json");
        let (_, warning) = Config::load_from_path(&path);
        assert!(warning.is_none());
    }
}
