use shark::models::FileEntry;
use std::path::Path;

#[test]
fn test_format_size() {
    assert_eq!(shark::utils::format_size(0), "0 bytes");
    assert_eq!(shark::utils::format_size(1), "1 byte");
    assert_eq!(shark::utils::format_size(1023), "1023 bytes");
    assert_eq!(shark::utils::format_size(1024), "1.0 KB");
    assert_eq!(shark::utils::format_size(1024 * 1024), "1.0 MB");
    assert_eq!(shark::utils::format_size(1024 * 1024 * 1024), "1.0 GB");
}

#[test]
fn test_format_permissions() {
    assert_eq!(shark::utils::format_permissions(0o755, true), "drwxr-xr-x");
    assert_eq!(shark::utils::format_permissions(0o644, false), "-rw-r--r--");
    assert_eq!(shark::utils::format_permissions(0o777, false), "-rwxrwxrwx");
}

#[test]
fn test_determine_icon() {
    assert_eq!(FileEntry::determine_icon("inode/directory", true, false, "Documents"), "folder");
    assert_eq!(FileEntry::determine_icon("inode/directory", true, false, "Downloads"), "folder");
    assert_eq!(FileEntry::determine_icon("inode/directory", true, false, "some_folder"), "folder");
    assert_eq!(FileEntry::determine_icon("image/png", false, false, "photo.png"), "image");
    assert_eq!(FileEntry::determine_icon("video/mp4", false, false, "movie.mp4"), "video");
    assert_eq!(FileEntry::determine_icon("application/pdf", false, false, "doc.pdf"), "pdf");
    assert_eq!(FileEntry::determine_icon("application/zip", false, false, "archive.zip"), "archive");
    assert_eq!(FileEntry::determine_icon("audio/mpeg", false, false, "song.mp3"), "audio");
    assert_eq!(FileEntry::determine_icon("text/x-rust", false, false, "main.rs"), "code");
}

#[test]
fn test_guess_content_type() {
    assert_eq!(FileEntry::guess_content_type("pdf"), "application/pdf");
    assert_eq!(FileEntry::guess_content_type("zip"), "application/zip");
    assert_eq!(FileEntry::guess_content_type("mp3"), "audio/mpeg");
    assert_eq!(FileEntry::guess_content_type("mp4"), "video/mp4");
    assert_eq!(FileEntry::guess_content_type("rs"), "text/x-rust");
    assert_eq!(FileEntry::guess_content_type("png"), "image/png");
}

#[test]
fn test_from_path() {
    let cargo_toml = Path::new("Cargo.toml");
    let entry = FileEntry::from_path(cargo_toml).expect("Cargo.toml should exist");

    assert_eq!(entry.name, "Cargo.toml");
    assert!(!entry.is_directory);
    assert!(!entry.is_hidden);
    assert!(entry.size > 0);
    assert_eq!(entry.content_type, "application/toml");
}

#[test]
fn test_sorting_entries() {
    let mut entries = vec![
        FileEntry {
            name: "zeta.txt".to_string(),
            name_lower: "zeta.txt".to_string(),
            path: std::path::PathBuf::from("/zeta.txt"),
            is_directory: false,
            is_symlink: false,
            is_hidden: false,
            size: 500,
            modified: Some(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(100)),
            created: None,
            permissions: 0o644,
            owner: "user".to_string(),
            group: "user".to_string(),
            icon_name: "text-x-generic",
            content_type: "text/plain",
        },
        FileEntry {
            name: "alpha.png".to_string(),
            name_lower: "alpha.png".to_string(),
            path: std::path::PathBuf::from("/alpha.png"),
            is_directory: false,
            is_symlink: false,
            is_hidden: false,
            size: 1500,
            modified: Some(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(300)),
            created: None,
            permissions: 0o644,
            owner: "user".to_string(),
            group: "user".to_string(),
            icon_name: "image-x-generic",
            content_type: "image/png",
        },
        FileEntry {
            name: "Folder B".to_string(),
            name_lower: "folder b".to_string(),
            path: std::path::PathBuf::from("/Folder B"),
            is_directory: true,
            is_symlink: false,
            is_hidden: false,
            size: 4096,
            modified: Some(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(200)),
            created: None,
            permissions: 0o755,
            owner: "user".to_string(),
            group: "user".to_string(),
            icon_name: "folder",
            content_type: "inode/directory",
        },
    ];

    use shark::ui::{MainWindow, SortBy};
    let sizes = std::collections::BTreeMap::from([(std::path::PathBuf::from("/Folder B"), Some(100))]);

    // Directories first, then name ascending
    entries.sort_by(|a, b| MainWindow::compare_browser_entries(a, b, SortBy::Name, false, true, &sizes));
    assert_eq!(entries[0].name, "Folder B");
    assert_eq!(entries[1].name, "alpha.png");
    assert_eq!(entries[2].name, "zeta.txt");

    // Folders mixed with files, name descending
    entries.sort_by(|a, b| MainWindow::compare_browser_entries(a, b, SortBy::Name, true, false, &sizes));
    assert_eq!(entries[0].name, "zeta.txt");
    assert_eq!(entries[1].name, "Folder B");
    assert_eq!(entries[2].name, "alpha.png");

    // Directories first, then size descending
    entries.sort_by(|a, b| MainWindow::compare_browser_entries(a, b, SortBy::Size, true, true, &sizes));
    assert_eq!(entries[0].name, "Folder B");
    assert_eq!(entries[1].name, "alpha.png");
    assert_eq!(entries[2].name, "zeta.txt");

    // Folders mixed, size ascending uses cached folder size
    entries.sort_by(|a, b| MainWindow::compare_browser_entries(a, b, SortBy::Size, false, false, &sizes));
    assert_eq!(entries[0].name, "Folder B");
    assert_eq!(entries[1].name, "zeta.txt");
    assert_eq!(entries[2].name, "alpha.png");

    // Modified ascending (folders mixed)
    entries.sort_by(|a, b| MainWindow::compare_browser_entries(a, b, SortBy::Modified, false, false, &sizes));
    assert_eq!(entries[0].name, "zeta.txt");
    assert_eq!(entries[1].name, "Folder B");
    assert_eq!(entries[2].name, "alpha.png");

    // Type ascending (folders mixed)
    entries.sort_by(|a, b| MainWindow::compare_browser_entries(a, b, SortBy::Type, false, false, &sizes));
    assert_eq!(entries[0].name, "alpha.png");
    assert_eq!(entries[1].name, "Folder B");
    assert_eq!(entries[2].name, "zeta.txt");
}
