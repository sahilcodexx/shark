use shark::filesystem::operations::folder_size;
use shark::filesystem::*;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

struct TempTestDir {
    path: PathBuf,
}

impl TempTestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("shark_test_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("Failed to create test dir");
        Self { path }
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn test_create_folder() {
    let temp = TempTestDir::new("create_test");

    let folder_path = create_folder(&temp.path, "TestFolder").expect("Should create folder");
    assert!(folder_path.exists());
    assert!(folder_path.is_dir());

    // Conflict test: creating same folder again fails
    assert!(create_folder(&temp.path, "TestFolder").is_err());
}

#[test]
fn test_rename_path() {
    let temp = TempTestDir::new("rename_test");

    let file_path = temp.path.join("original.txt");
    fs::write(&file_path, b"").expect("Should create file");
    let renamed = rename_path(&file_path, "renamed.txt").expect("Should rename file");

    assert!(!file_path.exists());
    assert!(renamed.exists());
    assert_eq!(renamed.file_name().unwrap(), "renamed.txt");
}

#[test]
fn test_unique_path() {
    let temp = TempTestDir::new("unique_path_test");

    let initial = temp.path.join("data.txt");
    fs::write(&initial, b"").expect("Should create file");
    assert!(initial.exists());

    let unique1 = get_unique_path(&temp.path, "data.txt");
    assert_eq!(unique1, temp.path.join("data (1).txt"));

    fs::write(temp.path.join("data (1).txt"), b"").unwrap();
    let unique2 = get_unique_path(&temp.path, "data.txt");
    assert_eq!(unique2, temp.path.join("data (2).txt"));
}

#[test]
fn test_delete_permanent() {
    let temp = TempTestDir::new("delete_test");

    let file1 = temp.path.join("file1.txt");
    fs::write(&file1, b"").expect("create file1");
    let folder1 = create_folder(&temp.path, "folder1").expect("create folder1");
    fs::write(folder1.join("nested.txt"), b"").expect("create nested file");

    let deleted = delete_paths_permanent(&[file1.clone(), folder1.clone()]).expect("delete paths");
    assert_eq!(deleted, 2);
    assert!(!file1.exists());
    assert!(!folder1.exists());
}

#[test]
fn rename_preserves_existing_destination_even_if_symlink_is_dangling() {
    let temp = TempTestDir::new("rename_conflict");
    let source = temp.path.join("source.txt");
    let destination = temp.path.join("target.txt");
    std::fs::write(&source, "keep source").unwrap();
    std::os::unix::fs::symlink(temp.path.join("missing"), &destination).unwrap();

    assert!(rename_path(&source, "target.txt").is_err());
    assert!(destination.is_symlink());
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "keep source");
}

#[test]
fn folder_size_counts_nested_files_without_following_links() {
    let temp = TempTestDir::new("properties_size");
    let child = temp.path.join("nested");
    std::fs::create_dir(&child).unwrap();
    std::fs::write(temp.path.join("one"), b"123").unwrap();
    std::fs::write(child.join("two"), b"12345").unwrap();
    std::os::unix::fs::symlink(&temp.path, child.join("loop")).unwrap();
    assert_eq!(folder_size(&temp.path, &AtomicBool::new(false)).unwrap(), 8);
}

#[test]
fn get_unique_path_avoids_broken_symlinks() {
    let temp = TempTestDir::new("unique_broken_symlink");
    std::os::unix::fs::symlink(temp.path.join("missing_target"), temp.path.join("link.txt"))
        .unwrap();
    std::os::unix::fs::symlink(
        temp.path.join("missing_target_1"),
        temp.path.join("link (1).txt"),
    )
    .unwrap();
    std::os::unix::fs::symlink(temp.path.join("missing_dir"), temp.path.join("folder")).unwrap();

    assert_eq!(
        get_unique_path(&temp.path, "link.txt"),
        temp.path.join("link (2).txt")
    );
    assert_eq!(
        get_unique_path(&temp.path, "folder"),
        temp.path.join("folder (1)")
    );
}

#[test]
fn create_folder_rejects_broken_symlinks_special_names_and_missing_parent() {
    let temp = TempTestDir::new("create_folder_edge");
    let dangling = temp.path.join("dangling");
    std::os::unix::fs::symlink(temp.path.join("missing"), &dangling).unwrap();

    let err = create_folder(&temp.path, "dangling").unwrap_err();
    assert!(err.contains("already exists"));
    assert!(dangling.is_symlink());

    assert!(create_folder(&temp.path, ".").is_err());
    assert!(create_folder(&temp.path, "..").is_err());
    assert!(create_folder(&temp.path, "   ").is_err());
    assert!(create_folder(&temp.path, "a/b").is_err());
    assert!(create_folder(&temp.path, "a\0b").is_err());

    let missing_parent = temp.path.join("missing_parent");
    assert!(create_folder(&missing_parent, "child").is_err());
    assert!(!missing_parent.exists());
}
