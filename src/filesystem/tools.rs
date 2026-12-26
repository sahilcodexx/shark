//! Bounded-memory folder tools shared by the browser UI.
use super::jobs::rename_no_replace;
use crate::models::FileEntry;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Default)]
pub struct Search {
    pub words: Vec<String>,
    pub extensions: Vec<String>,
    pub min: Option<u64>,
    pub max: Option<u64>,
    pub after: Option<std::time::SystemTime>,
    pub before: Option<std::time::SystemTime>,
}

impl Search {
    pub fn parse(query: &str) -> Result<Self, String> {
        let mut search = Self::default();
        for token in query.split_whitespace() {
            if let Some(value) = token.strip_prefix("ext:") {
                search.extensions = value
                    .split(',')
                    .map(|s| s.trim_start_matches('.').to_lowercase())
                    .collect();
                if search.extensions.iter().any(String::is_empty) {
                    return Err("Enter an extension after ext:".into());
                }
            } else if let Some(value) = token.strip_prefix("min:") {
                search.min = Some(parse_size(value)?);
            } else if let Some(value) = token.strip_prefix("max:") {
                search.max = Some(parse_size(value)?);
            } else if let Some(value) = token.strip_prefix("after:") {
                search.after = Some(parse_date(value)?);
            } else if let Some(value) = token.strip_prefix("before:") {
                search.before = Some(parse_date(value)?);
            } else {
                search.words.push(token.to_lowercase());
            }
        }
        if search
            .min
            .zip(search.max)
            .is_some_and(|(min, max)| min > max)
        {
            return Err("Minimum size must be smaller than maximum size".into());
        }
        if search.after.zip(search.before).is_some_and(|(a, b)| a > b) {
            return Err("The start date must precede the end date".into());
        }
        Ok(search)
    }

    pub fn matches(&self, entry: &FileEntry) -> bool {
        self.words
            .iter()
            .all(|word| entry.name_lower.contains(word))
            && (self.extensions.is_empty()
                || entry.path.extension().is_some_and(|extension| {
                    self.extensions
                        .iter()
                        .any(|expected| extension.to_string_lossy().eq_ignore_ascii_case(expected))
                }))
            && self
                .min
                .is_none_or(|min| !entry.is_directory && entry.size >= min)
            && self
                .max
                .is_none_or(|max| !entry.is_directory && entry.size <= max)
            && self
                .after
                .is_none_or(|date| entry.modified.is_some_and(|time| time >= date))
            && self
                .before
                .is_none_or(|date| entry.modified.is_some_and(|time| time < date))
    }
}

fn parse_size(value: &str) -> Result<u64, String> {
    let value = value.to_ascii_lowercase();
    let end = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let multiplier = match &value[end..] {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1024 * 1024,
        "g" | "gb" | "gib" => 1024 * 1024 * 1024,
        _ => return Err("Use sizes such as 500KB or 2MB".into()),
    };
    value[..end]
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(multiplier))
        .ok_or_else(|| "Enter a whole size such as 500KB".into())
}

fn parse_date(value: &str) -> Result<std::time::SystemTime, String> {
    let date = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| "Use dates in YYYY-MM-DD format")?;
    let time = date
        .and_hms_opt(0, 0, 0)
        .ok_or("Date is outside the supported range")?
        .and_utc();
    Ok(time.into())
}

fn apply_rename_template(
    template: &str,
    stem: &str,
    ext: &str,
    counter: Option<u64>,
    date: &str,
) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open + 1..];
        let Some(close) = rest.find('}') else {
            out.push('{');
            break;
        };
        let token = &rest[..close];
        rest = &rest[close + 1..];
        match token {
            "name" => out.push_str(stem),
            "ext" => out.push_str(ext),
            "date" => out.push_str(date),
            "upper" => out.push_str(&stem.to_uppercase()),
            "lower" => out.push_str(&stem.to_lowercase()),
            "title" => {
                let mut cap = true;
                for ch in stem.chars() {
                    if ch.is_alphanumeric() {
                        if cap {
                            out.extend(ch.to_uppercase());
                            cap = false;
                        } else {
                            out.extend(ch.to_lowercase());
                        }
                    } else {
                        out.push(ch);
                        cap = true;
                    }
                }
            }
            "counter" => {
                if let Some(n) = counter {
                    out.push_str(&n.to_string());
                }
            }
            t if t.starts_with("counter:") => {
                if let Some(n) = counter
                    && let Ok(width) = t["counter:".len()..].parse::<usize>()
                {
                    out.push_str(&format!("{n:0width$}", width = width.min(12)));
                }
            }
            other => {
                out.push('{');
                out.push_str(other);
                out.push('}');
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn rename_plan(
    paths: &[PathBuf],
    find: &str,
    replace: &str,
    prefix: &str,
    start: &str,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let number = if start.is_empty() {
        None
    } else {
        Some(
            start
                .parse::<u64>()
                .map_err(|_| "Numbering must start with a whole number")?,
        )
    };
    let mut targets = std::collections::BTreeSet::new();
    let mut plan = Vec::new();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    for (index, path) in paths.iter().enumerate() {
        let raw_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("A selected filename is not valid Unicode")?;
        let current_counter = match number {
            Some(start) => Some(
                start
                    .checked_add(index as u64)
                    .ok_or("Numbering is too large")?,
            ),
            None => None,
        };
        let name = if find.is_empty() {
            raw_name.to_owned()
        } else {
            raw_name.replace(find, replace)
        };
        if name.contains(['/', '\0']) {
            return Err("A new filename contains a slash or is empty".into());
        }
        let name = if prefix.contains('{') {
            let name_path = Path::new(&name);
            let stem = name_path.file_stem().unwrap_or_default().to_string_lossy();
            let ext = name_path
                .extension()
                .map(|e| e.to_string_lossy())
                .unwrap_or_default();
            let expanded = apply_rename_template(prefix, &stem, &ext, current_counter, &today);
            if !prefix.contains("{ext}")
                && !ext.is_empty()
                && !expanded.ends_with(&format!(".{ext}"))
            {
                format!("{expanded}.{ext}")
            } else {
                expanded
            }
        } else if let Some(n) = current_counter {
            let name = Path::new(&name);
            let stem = name.file_stem().unwrap_or_default().to_string_lossy();
            let ext = name
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            format!("{prefix}{stem} {n}{ext}")
        } else {
            format!("{prefix}{name}")
        };
        if name.is_empty() || matches!(name.as_str(), "." | "..") || name.contains(['/', '\0']) {
            return Err("A new filename contains a slash or is empty".into());
        }
        let target = path.with_file_name(name);
        if !targets.insert(target.clone()) || (target != *path && target.symlink_metadata().is_ok())
        {
            return Err(format!(
                "{} already exists or would be created twice",
                target.display()
            ));
        }
        if target != *path {
            plan.push((path.clone(), target));
        }
    }
    Ok(plan)
}

pub fn rename_batch(
    plan: Vec<(PathBuf, PathBuf)>,
    cancel: &AtomicBool,
) -> Result<Vec<super::jobs::Undo>, String> {
    let mut completed: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (source, target) in &plan {
        let result = if cancel.load(Ordering::Relaxed) {
            Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"))
        } else {
            rename_no_replace(source, target)
        };
        if let Err(error) = result {
            let mut failed = Vec::new();
            for (from, to) in completed.iter().rev() {
                if rename_no_replace(to, from).is_err() {
                    failed.push(to.display().to_string());
                }
            }
            return Err(if failed.is_empty() {
                error.to_string()
            } else {
                format!(
                    "{error}. Some renamed items remain at {}",
                    failed.join(", ")
                )
            });
        }
        completed.push((source.clone(), target.clone()));
    }
    completed
        .into_iter()
        .map(|(from, to)| super::jobs::record_move(from, to).map_err(|e| e.to_string()))
        .collect()
}

pub struct Duplicates {
    pub groups: Vec<Vec<PathBuf>>,
    pub unreadable: usize,
}

const DUPLICATE_PREHASH_THRESHOLD: u64 = 64 * 1024;
const DUPLICATE_PREHASH_BYTES: usize = 4096;

fn hash_file_bounded<const BUF: usize>(
    path: &Path,
    max_bytes: Option<usize>,
    cancel: &AtomicBool,
    inodes: &mut std::collections::BTreeSet<(u64, u64)>,
) -> io::Result<Option<[u8; 32]>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let before = file.metadata()?;
    if !before.is_file() || !inodes.insert((before.dev(), before.ino())) {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; BUF];
    let mut remaining = max_bytes;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"));
        }
        let max_read = remaining.map_or(BUF, |r| r.min(BUF));
        if max_read == 0 {
            break;
        }
        let n = match file.read(&mut buffer[..max_read]) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        if let Some(ref mut r) = remaining {
            *r -= n;
        }
    }
    let after = file.metadata()?;
    if before.len() != after.len()
        || before.mtime() != after.mtime()
        || before.mtime_nsec() != after.mtime_nsec()
    {
        return Err(io::Error::other("File changed during comparison"));
    }
    Ok(Some(hash.finalize().into()))
}

pub fn duplicates(root: &Path, cancel: &AtomicBool) -> Result<Duplicates, String> {
    let mut sizes = BTreeMap::<u64, Vec<PathBuf>>::new();
    let mut pending = vec![root.to_owned()];
    let mut unreadable = 0;
    while let Some(directory) = pending.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let Ok(entries) = fs::read_dir(directory) else {
            unreadable += 1;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                unreadable += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                unreadable += 1;
                continue;
            };
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() {
                sizes.entry(meta.len()).or_default().push(entry.path());
            }
        }
    }
    let mut groups = Vec::new();
    for (file_size, paths) in sizes.into_iter().filter(|(_, paths)| paths.len() > 1) {
        let candidate_buckets: Vec<Vec<PathBuf>> = if file_size > DUPLICATE_PREHASH_THRESHOLD {
            let mut prehashes = BTreeMap::<[u8; 32], Vec<PathBuf>>::new();
            let mut pre_inodes = std::collections::BTreeSet::new();
            for path in paths {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                match hash_file_bounded::<DUPLICATE_PREHASH_BYTES>(
                    &path,
                    Some(DUPLICATE_PREHASH_BYTES),
                    cancel,
                    &mut pre_inodes,
                ) {
                    Ok(Some(hash)) => prehashes.entry(hash).or_default().push(path),
                    Ok(None) => {}
                    Err(_) if cancel.load(Ordering::Relaxed) => return Err("Cancelled".into()),
                    Err(_) => unreadable += 1,
                }
            }
            prehashes
                .into_values()
                .filter(|bucket| bucket.len() > 1)
                .collect()
        } else {
            vec![paths]
        };

        for bucket in candidate_buckets {
            let mut hashes = BTreeMap::<[u8; 32], Vec<PathBuf>>::new();
            let mut full_inodes = std::collections::BTreeSet::new();
            for path in bucket {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                match hash_file_bounded::<{ 128 * 1024 }>(&path, None, cancel, &mut full_inodes) {
                    Ok(Some(hash)) => hashes.entry(hash).or_default().push(path),
                    Ok(None) => {}
                    Err(_) if cancel.load(Ordering::Relaxed) => return Err("Cancelled".into()),
                    Err(_) => unreadable += 1,
                }
            }
            groups.extend(hashes.into_values().filter(|paths| paths.len() > 1));
        }
    }
    Ok(Duplicates { groups, unreadable })
}

pub fn chmod(path: &Path, permissions: u32) -> io::Result<()> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)?;
    if file.metadata()?.file_type().is_symlink() {
        return Err(io::Error::other(
            "Edit permissions on the link target instead",
        ));
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        format!("/proc/self/fd/{}", file.as_raw_fd()),
        fs::Permissions::from_mode(permissions & 0o7777),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_and_rename_validation() {
        assert!(Search::parse("ext:png min:2MB max:1MB").is_err());
        assert!(Search::parse("after:no-date").is_err());
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("draft.txt");
        fs::write(&source, b"abc").unwrap();
        let entry = FileEntry::from_path(&source).unwrap();
        assert!(
            Search::parse("draft ext:txt min:2")
                .unwrap()
                .matches(&entry)
        );
        assert!(!Search::parse("ext:png").unwrap().matches(&entry));
        let plan = rename_plan(&[source.clone()], "draft", "report", "", "1").unwrap();
        let to = plan[0].1.clone();
        let undo = rename_batch(plan, &AtomicBool::new(false)).unwrap();
        assert_eq!(to.file_name().unwrap(), "report 1.txt");
        super::super::jobs::undo(&undo[0], &AtomicBool::new(false)).unwrap();
        assert!(source.is_file());
        assert!(rename_plan(&[source], "draft", "../bad", "", "").is_err());
    }

    #[test]
    fn duplicate_content_and_symlink_safety() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            fs::write(temp.path().join(name), b"same").unwrap();
        }
        fs::write(temp.path().join("c"), b"diff").unwrap();
        std::os::unix::fs::symlink(temp.path(), temp.path().join("loop")).unwrap();
        let result = duplicates(temp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].len(), 2);
        assert!(duplicates(temp.path(), &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn permissions_edit_keeps_link_targets_safe() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("file");
        fs::write(&file, b"data").unwrap();
        chmod(&file, 0o640).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(chmod(&link, 0o777).is_err());
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
    }

    #[test]
    fn bulk_rename_rolls_back_when_a_destination_appears() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        let b = temp.path().join("b");
        let ta = temp.path().join("renamed-a");
        let tb = temp.path().join("renamed-b");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        fs::write(&tb, b"occupied").unwrap();
        assert!(
            rename_batch(
                vec![(a.clone(), ta.clone()), (b.clone(), tb.clone())],
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert_eq!(fs::read(tb).unwrap(), b"occupied");
        assert!(!ta.exists());
    }

    #[test]
    fn bulk_rename_supports_templates_and_case_transforms() {
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("my photo.png");
        fs::write(&a, b"").unwrap();
        let plan = rename_plan(&[a.clone()], "", "", "{title}_{counter:03}", "7").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "My Photo_007.png");
        let plan = rename_plan(&[a], "", "", "{upper}.{ext}", "").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "MY PHOTO.png");
    }

    #[test]
    fn bulk_rename_applies_find_replace_before_templates() {
        let temp = tempfile::tempdir().unwrap();
        let photo = temp.path().join("my_draft_photo.png");
        let report = temp.path().join("draft report.jpeg");
        let notes = temp.path().join("notes.txt");
        let dotfile = temp.path().join(".bashrc");
        let tarball = temp.path().join("archive.tar.gz");
        for path in [&photo, &report, &notes, &dotfile, &tarball] {
            fs::write(path, b"").unwrap();
        }

        let plan = rename_plan(
            &[photo.clone()],
            "draft_",
            "final_",
            "{title}_{counter:02}",
            "3",
        )
        .unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "My_Final_Photo_03.png");

        let plan = rename_plan(&[report.clone()], "draft ", "", "{upper}.{ext}", "").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "REPORT.jpeg");

        let plan = rename_plan(&[report], ".jpeg", ".jpg", "{title}.{ext}", "").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "Draft Report.jpg");

        let plan = rename_plan(&[notes], ".txt", "", "{title}", "").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "Notes");

        let plan = rename_plan(&[dotfile], "bash", "zsh", "{lower}", "").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), ".zshrc");

        let plan = rename_plan(&[tarball], ".tar", "", "{upper}", "").unwrap();
        assert_eq!(plan[0].1.file_name().unwrap(), "ARCHIVE.gz");

        assert!(rename_plan(&[photo], "draft_", "../bad_", "{title}", "").is_err());
    }

    #[test]
    fn duplicate_large_files_prehash_and_full_hash() {
        let temp = tempfile::tempdir().unwrap();
        let large_dir = temp.path().join("large");
        fs::create_dir(&large_dir).unwrap();
        let large_size = 70 * 1024;
        let dup_a = large_dir.join("dup_a.bin");
        let dup_b = large_dir.join("dup_b.bin");
        let dup_a_link = large_dir.join("dup_a_hardlink.bin");
        let same_head = large_dir.join("same_head.bin");
        let diff_head = large_dir.join("diff_head.bin");

        let base = vec![0xAA_u8; large_size];
        fs::write(&dup_a, &base).unwrap();
        fs::write(&dup_b, &base).unwrap();
        fs::hard_link(&dup_a, &dup_a_link).unwrap();

        let mut same_head_data = vec![0xAA_u8; 4096];
        same_head_data.extend(std::iter::repeat_n(0xBB_u8, large_size - 4096));
        fs::write(&same_head, &same_head_data).unwrap();

        let mut diff_head_data = vec![0xCC_u8; 4096];
        diff_head_data.extend(std::iter::repeat_n(0xAA_u8, large_size - 4096));
        fs::write(&diff_head, &diff_head_data).unwrap();

        let boundary_dir = temp.path().join("boundary");
        fs::create_dir(&boundary_dir).unwrap();
        let boundary_size = 64 * 1024;
        let small_a = boundary_dir.join("small_a.bin");
        let small_b = boundary_dir.join("small_b.bin");
        let small_diff = boundary_dir.join("small_diff.bin");
        let small_data = vec![0x11_u8; boundary_size];
        fs::write(&small_a, &small_data).unwrap();
        fs::write(&small_b, &small_data).unwrap();
        let mut small_diff_data = small_data;
        small_diff_data[60_000] = 0x22;
        fs::write(&small_diff, &small_diff_data).unwrap();

        let result = duplicates(temp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(result.unreadable, 0);
        assert_eq!(result.groups.len(), 2);

        let large_group = result
            .groups
            .iter()
            .find(|g| g.contains(&dup_b))
            .expect("expected 70 KiB duplicate group");
        assert_eq!(large_group.len(), 2);
        assert!(large_group.contains(&dup_a) ^ large_group.contains(&dup_a_link));
        assert!(!large_group.contains(&same_head));
        assert!(!large_group.contains(&diff_head));

        let small_group = result
            .groups
            .iter()
            .find(|g| g.contains(&small_a))
            .expect("expected 64 KiB boundary duplicate group");
        assert_eq!(small_group.len(), 2);
        assert!(small_group.contains(&small_b));
        assert!(!small_group.contains(&small_diff));
    }
}
