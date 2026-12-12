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

/// Application configuration settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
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
            window_width: 1024,
            window_height: 700,
            background_mode: "frosted".to_string(),
            theme: "system".to_string(),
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

    /// Load configuration from disk, or return default if missing or invalid.
    pub fn load() -> Self {
        let path = Self::config_path();
        if path.exists()
            && let Ok(content) = std::fs::read_to_string(&path)
            && let Ok(config) = serde_json::from_str::<Config>(&content)
        {
            return config;
        }
        Self::default()
    }

    /// Save configuration to disk.
    pub fn save(&self) {
        let path = Self::config_path();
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
