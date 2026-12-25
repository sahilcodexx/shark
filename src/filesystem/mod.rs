//! Filesystem module for the Shark file manager.

pub mod cache;
pub mod operations;
pub mod desktop;
pub mod tools;
pub mod jobs;
pub mod scanner;
pub mod watcher;
pub mod journal;
pub mod recent;

pub use cache::DirectoryCache;
pub use operations::{create_folder, delete_paths_permanent, get_unique_path, rename_path};
pub use scanner::{recursive_search_async, scan_directory_async, ScanMessage};

pub mod applications;

pub mod storage;

pub mod inspect;

pub mod productivity;
