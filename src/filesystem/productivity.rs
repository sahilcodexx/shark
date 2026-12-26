//! On-demand helpers; no indexer or resident subprocesses.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Preferences {
    #[serde(default)]
    pub workspaces: BTreeMap<String, Workspace>,
    #[serde(default)]
    pub actions: BTreeMap<String, Action>,
    #[serde(default)]
    pub folders: BTreeMap<PathBuf, FolderStyle>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workspace {
    pub tabs: Vec<crate::config::SessionTab>,
    pub active: usize,
    pub split: Option<PathBuf>,
    pub right: bool,
    pub views: BTreeMap<PathBuf, crate::config::FolderView>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Action {
    pub program: String,
    pub args: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FolderStyle {
    pub color: String,
    pub icon: String,
}
#[derive(Clone)]
pub struct Hit {
    pub path: PathBuf,
    pub line: usize,
    pub text: String,
}
fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
pub fn complete(text: &str, hidden: bool) -> Vec<PathBuf> {
    let expanded = if text == "~" {
        dirs::home_dir().unwrap_or_default()
    } else if let Some(rest) = text.strip_prefix("~/") {
        dirs::home_dir().unwrap_or_default().join(rest)
    } else {
        PathBuf::from(text)
    };
    let (root, prefix) = if text.ends_with('/') || text == "~" {
        (expanded, String::new())
    } else {
        (
            expanded.parent().unwrap_or(Path::new(".")).to_owned(),
            expanded
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        )
    };
    let prefix_lower = prefix.to_lowercase();
    let mut paths = fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .take(4096)
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.to_lowercase().starts_with(&prefix_lower) && (hidden || !name.starts_with('.'))
        })
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .take(256)
        .map(|e| e.path())
        .collect::<Vec<_>>();
    paths.sort_by_key(|p| {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        (!name.starts_with(&prefix), name.to_lowercase(), name)
    });
    paths.truncate(8);
    paths
}
pub fn templates() -> Vec<PathBuf> {
    let root = dirs::template_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Templates"));
    let mut paths = fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .take(128)
        .collect::<Vec<_>>();
    paths.sort();
    paths
}
pub fn create(directory: &Path, name: &str, template: Option<&Path>) -> Result<PathBuf, String> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err("Enter a file name without a slash".into());
    }
    let target = directory.join(name);
    if let Some(source) = template {
        use std::io::Read;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let input = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(source)
            .map_err(|e| e.to_string())?;
        let before = input.metadata().map_err(|e| e.to_string())?;
        if !before.is_file() || before.len() > 16 * 1024 * 1024 {
            return Err("Choose a regular template file up to 16 MiB".into());
        }
        let mut staged = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
        let mut limited = (&input).take(16 * 1024 * 1024 + 1);
        let bytes = std::io::copy(&mut limited, &mut staged).map_err(|e| e.to_string())?;
        let after = input.metadata().map_err(|e| e.to_string())?;
        if bytes > 16 * 1024 * 1024
            || before.len() != after.len()
            || before.modified().ok() != after.modified().ok()
        {
            return Err("Template changed while being copied; try again".into());
        }
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(
                before.permissions().mode() & 0o777,
            ))
            .map_err(|e| e.to_string())?;
        staged
            .persist_noclobber(&target)
            .map_err(|e| e.error.to_string())?;
    } else {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&target)
            .map_err(|e| e.to_string())?;
    }
    Ok(target)
}
pub fn search(root: &Path, needle: &str, cancel: &AtomicBool) -> Result<(Vec<Hit>, usize), String> {
    if needle.trim().is_empty() {
        return Err("Enter text to find".into());
    }
    if !root.is_dir() {
        return Err("Choose a folder".into());
    }
    let mut pending = vec![root.to_owned()];
    let (mut hits, mut scanned, mut skipped) = (Vec::new(), 0, 0);
    while let Some(dir) = pending.pop() {
        check(cancel)?;
        let entries = match fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for e in entries {
            check(cancel)?;
            let Ok(e) = e else {
                skipped += 1;
                continue;
            };
            scanned += 1;
            if scanned > 50000 {
                return Err("Search exceeds 50,000 entries; choose a smaller folder".into());
            }
            let Ok(meta) = e.path().symlink_metadata() else {
                skipped += 1;
                continue;
            };
            if meta.is_dir() {
                if e.file_name() != ".git" {
                    pending.push(e.path());
                }
                continue;
            }
            if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
                skipped += 1;
                continue;
            }
            use std::os::unix::fs::OpenOptionsExt;
            let file = match fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(e.path())
            {
                Ok(f) => f,
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            if !file.metadata().is_ok_and(|m| m.is_file()) {
                skipped += 1;
                continue;
            }
            use std::io::Read;
            let start = hits.len();
            let mut reader = BufReader::new(file.take(4 * 1024 * 1024));
            let mut bytes = Vec::new();
            let mut line = 0;
            loop {
                check(cancel)?;
                bytes.clear();
                match reader.read_until(b'\n', &mut bytes) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(_) => {
                        skipped += 1;
                        break;
                    }
                }
                line += 1;
                if bytes.contains(&0) {
                    hits.truncate(start);
                    skipped += 1;
                    break;
                }
                let Ok(text) = std::str::from_utf8(&bytes) else {
                    hits.truncate(start);
                    skipped += 1;
                    break;
                };
                if text.contains(needle) {
                    hits.push(Hit {
                        path: e.path(),
                        line,
                        text: text.trim_end().chars().take(240).collect(),
                    });
                    if hits.len() >= 1000 {
                        return Ok((hits, skipped));
                    }
                }
            }
        }
    }
    Ok((hits, skipped))
}
pub fn git_status(root: &Path, cancel: &AtomicBool) -> Result<BTreeMap<PathBuf, String>, String> {
    check(cancel)?;
    let mut locate = Command::new("git");
    locate
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-toplevel"]);
    let top = super::desktop::capture(locate, cancel)?;
    use std::os::unix::ffi::OsStrExt;
    let top = top.strip_suffix(b"\n").unwrap_or(&top);
    let repository = PathBuf::from(std::ffi::OsStr::from_bytes(top));
    let mut command = Command::new("git");
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(root)
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--ignored=matching",
            "--untracked-files=normal",
        ]);
    let bytes = super::desktop::capture(command, cancel)?;
    let mut result = BTreeMap::new();
    let mut rows = bytes.split(|b| *b == 0);
    while let Some(row) = rows.next() {
        check(cancel)?;
        if row.len() < 4 {
            continue;
        }
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(&row[3..]);
        let status = String::from_utf8_lossy(&row[..2]).into_owned();
        result.insert(repository.join(name), status.clone());
        if status.contains('R') || status.contains('C') {
            rows.next();
        }
    }
    Ok(result)
}
pub fn run_action(
    action: &Action,
    files: &[PathBuf],
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if action.program.trim().is_empty() {
        return Err("Choose an executable".into());
    }
    let mut command = Command::new(&action.program);
    command.current_dir(root);
    for arg in &action.args {
        match arg.as_str() {
            "{files}" => {
                command.args(files);
            }
            "{folder}" => {
                command.arg(root);
            }
            _ => {
                command.arg(arg);
            }
        }
    }
    super::desktop::command(command, cancel)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn creation_never_overwrites_or_escapes() {
        let t = tempfile::tempdir().unwrap();
        let p = create(t.path(), "test.txt", None).unwrap();
        assert!(create(t.path(), "test.txt", None).is_err());
        assert!(create(t.path(), "../bad", None).is_err());
        fs::write(&p, "template").unwrap();
        let copy = create(t.path(), "copy.txt", Some(&p)).unwrap();
        assert_eq!(fs::read_to_string(copy).unwrap(), "template");
    }
    #[test]
    fn bounded_search_skips_links_and_finds_lines() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("a"), "one\nfind me\n").unwrap();
        std::os::unix::fs::symlink(t.path(), t.path().join("cycle")).unwrap();
        let (h, _) = search(t.path(), "find", &AtomicBool::new(false)).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].line, 2);
        assert!(search(t.path(), "find", &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn completions_only_show_matching_directories() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("Photos")).unwrap();
        fs::write(t.path().join("Photo.txt"), "x").unwrap();
        assert_eq!(
            complete(&format!("{}/Pho", t.path().display()), false),
            vec![t.path().join("Photos")]
        );
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    #[test]
    fn actions_pass_arguments_without_shell_interpretation() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("literal; echo injected");
        run_action(
            &Action {
                program: "touch".into(),
                args: vec!["{files}".into()],
            },
            std::slice::from_ref(&file),
            t.path(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(file.exists());
        assert!(!t.path().join("injected").exists());
    }
    #[test]
    fn git_paths_are_repository_relative_even_from_subfolders() {
        let t = tempfile::tempdir().unwrap();
        assert!(
            Command::new("git")
                .arg("init")
                .arg("-q")
                .arg(t.path())
                .status()
                .unwrap()
                .success()
        );
        fs::create_dir(t.path().join("sub")).unwrap();
        let path = t.path().join("sub/name with spaces.txt");
        fs::write(&path, "a").unwrap();
        let result = git_status(&t.path().join("sub"), &AtomicBool::new(false)).unwrap();
        assert!(
            result
                .keys()
                .any(|p| p == &path || p == &t.path().join("sub/"))
        );
    }
    #[test]
    fn new_preferences_round_trip_and_defaults() {
        let p = Preferences::default();
        let text = serde_json::to_string(&p).unwrap();
        let p: Preferences = serde_json::from_str(&text).unwrap();
        assert!(p.actions.is_empty());
        assert!(
            serde_json::from_str::<Preferences>("{}")
                .unwrap()
                .folders
                .is_empty()
        );
    }
}
