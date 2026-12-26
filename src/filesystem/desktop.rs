//! Desktop integrations run on background workers.
use serde::Deserialize;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub fn command(command: Command, cancel: &AtomicBool) -> Result<(), String> {
    run_command(command, None, cancel, None, None, None)
}

pub(crate) fn command_with_timeout(
    command: Command,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<(), String> {
    run_command(command, None, cancel, Some(timeout), None, None)
}

fn run_command(
    mut command: Command,
    input: Option<String>,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
    output: Option<&fs::File>,
    max_output_bytes: Option<u64>,
) -> Result<(), String> {
    let error_file = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(match output {
            Some(file) => Stdio::from(file.try_clone().map_err(|e| e.to_string())?),
            None => Stdio::null(),
        })
        .stderr(error_file.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("Could not start the desktop tool: {e}"))?;
    if let Some(input) = input {
        use std::io::Write;
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input.as_bytes());
        }
    }
    let started = std::time::Instant::now();
    loop {
        if let (Some(file), Some(limit)) = (output, max_output_bytes)
            && file.metadata().map(|m| m.len() > limit).unwrap_or(true)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Archive listing exceeds the 16 MiB preview limit".into());
        }
        if timeout.is_some_and(|limit| started.elapsed() >= limit) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The desktop tool timed out. Check authentication or try again.".into());
        }
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return Ok(());
            }
            use std::io::Seek;
            let mut file = error_file;
            let _ = file.rewind();
            let mut detail = String::new();
            let _ = file.take(4096).read_to_string(&mut detail);
            return Err(if detail.trim().is_empty() {
                format!("Desktop tool failed ({status})")
            } else {
                detail.trim().into()
            });
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

#[derive(Clone)]
pub struct ArchiveMember {
    pub path: PathBuf,
    pub directory: bool,
}
pub fn archive_members(path: &Path, cancel: &AtomicBool) -> Result<Vec<ArchiveMember>, String> {
    use std::io::{Read, Seek};
    let mut output = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut cmd = Command::new("bsdtar");
    cmd.arg("-tf").arg(path);
    run_command(
        cmd,
        None,
        cancel,
        Some(Duration::from_secs(60)),
        Some(&output),
        Some(16 * 1024 * 1024),
    )?;
    output.rewind().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    output
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("Archive listing exceeds the 16 MiB preview limit".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "Archive member names are not valid UTF-8")?;
    parse_archive_members(&text, cancel)
}

fn parse_archive_members(text: &str, cancel: &AtomicBool) -> Result<Vec<ArchiveMember>, String> {
    let mut members = Vec::new();
    for line in text.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let path = PathBuf::from(line);
        if path.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }) {
            return Err("Archive contains an unsafe member path".into());
        }
        let path = path
            .components()
            .filter(|c| matches!(c, std::path::Component::Normal(_)))
            .collect::<PathBuf>();
        if !path.as_os_str().is_empty() {
            members.push(ArchiveMember {
                path,
                directory: line.ends_with('/'),
            });
        }
        if members.len() > 50_000 {
            return Err("Archive has more than 50,000 entries; preview is limited".into());
        }
    }
    members.sort_by(|a, b| a.path.cmp(&b.path));
    members.dedup_by(|a, b| a.path == b.path && a.directory == b.directory);
    Ok(members)
}

pub fn is_archive_path(path: &Path, content_type: &str) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    content_type.contains("archive")
        || content_type.contains("zip")
        || [
            ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".tzst", ".tar",
            ".7z", ".rar", ".gz", ".xz", ".zst",
        ]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

pub fn strip_archive_extension(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    for suffix in [
        ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".tgz", ".txz", ".tbz2", ".tzst", ".zip",
        ".tar", ".7z", ".rar", ".gz", ".xz", ".zst",
    ] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

pub fn extract_member(
    archive_path: &Path,
    member: &Path,
    directory: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    if member.components().any(|c| {
        !matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return Err("Archive member path is unsafe".into());
    }
    let stage = tempfile::tempdir_in(directory).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("bsdtar");
    cmd.args(["-x", "--no-same-owner", "--no-same-permissions", "-f"])
        .arg(archive_path)
        .arg("-C")
        .arg(stage.path())
        .arg("--")
        .arg(member);
    command_with_timeout(cmd, cancel, Duration::from_secs(60))?;
    let extracted = stage.path().join(member);
    if !extracted.exists() {
        return Err("Archive member was not found".into());
    }
    let name = member
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("Missing member name")?;
    let target = super::operations::get_unique_path(directory, &name);
    super::jobs::rename_no_replace(&extracted, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

pub fn archive(
    paths: &[PathBuf],
    directory: &Path,
    extract: bool,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    if paths.is_empty() {
        return Err("Select files first".into());
    }
    let stage = tempfile::tempdir_in(directory).map_err(|e| e.to_string())?;
    let result = if extract {
        if paths.len() != 1 {
            return Err("Select one archive to extract".into());
        }
        let lower = paths[0].to_string_lossy().to_ascii_lowercase();
        let single_codec = if !lower.ends_with(".tar.gz") && lower.ends_with(".gz") {
            Some("gzip")
        } else if !lower.ends_with(".tar.xz") && lower.ends_with(".xz") {
            Some("xz")
        } else if !lower.ends_with(".tar.zst") && lower.ends_with(".zst") {
            Some("zstd")
        } else {
            None
        };
        if let Some(tool) = single_codec {
            let output_path = stage.path().join("decompressed");
            let file = fs::File::create(&output_path).map_err(|e| e.to_string())?;
            let mut cmd = Command::new(tool);
            cmd.args(["-dc", "--"]).arg(&paths[0]);
            run_command(
                cmd,
                None,
                cancel,
                Some(Duration::from_secs(60)),
                Some(&file),
                None,
            )?;
            output_path
        } else {
            let output = stage.path().join("contents");
            fs::create_dir(&output).map_err(|e| e.to_string())?;
            let mut cmd = Command::new("bsdtar");
            // libarchive rejects traversal through symlinks and parent-directory entries.
            cmd.args(["-x", "--no-same-owner", "--no-same-permissions", "-f"])
                .arg(&paths[0])
                .arg("-C")
                .arg(&output);
            command_with_timeout(cmd, cancel, Duration::from_secs(120))?;
            output
        }
    } else {
        let output = stage.path().join("Archive.zip");
        let mut cmd = Command::new("bsdtar");
        cmd.args(["--format=zip", "-cf"]).arg(&output);
        for path in paths {
            let parent = path.parent().ok_or("No parent directory")?;
            let name = path.file_name().ok_or("Missing file name")?;
            cmd.arg("-C").arg(parent).arg(Path::new(".").join(name));
        }
        command_with_timeout(cmd, cancel, Duration::from_secs(120))?;
        output
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let stem = if extract {
        strip_archive_extension(&paths[0])
    } else {
        "Archive.zip".into()
    };
    let target = super::operations::get_unique_path(directory, &stem);
    super::jobs::rename_no_replace(&result, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

#[derive(Clone, Deserialize)]
pub struct Drive {
    pub name: String,
    pub label: Option<String>,
    #[serde(default)]
    pub mountpoints: Vec<Option<String>>,
    pub fstype: Option<String>,
    #[serde(default)]
    pub parttypename: Option<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub children: Vec<Drive>,
    #[serde(skip)]
    pub usage: Option<(u64, u64)>,
}

fn stat_usage(mount: &Path) -> Option<(u64, u64)> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let cpath = CString::new(mount.as_os_str().as_bytes()).ok()?;
    unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(cpath.as_ptr(), &mut stat) == 0 {
            let total = stat.f_blocks as u64 * stat.f_frsize as u64;
            let avail = stat.f_bavail as u64 * stat.f_frsize as u64;
            if total > 0 {
                return Some((total.saturating_sub(avail), total));
            }
        }
    }
    None
}

impl Drive {
    pub fn mount(&self) -> Option<PathBuf> {
        self.mountpoints
            .iter()
            .flatten()
            .filter(|value| value.starts_with('/'))
            .min_by_key(|value| value.len())
            .map(PathBuf::from)
    }
    pub fn is_system_partition(&self) -> bool {
        if self.mount().is_some() {
            return false;
        }
        let has_label = self.label.as_deref().is_some_and(|l| !l.trim().is_empty());
        if has_label {
            return false;
        }
        let part_type = self.parttypename.as_deref().unwrap_or("").to_lowercase();
        if part_type.contains("efi")
            || part_type.contains("reserved")
            || part_type.contains("recovery")
            || part_type.contains("bios boot")
            || part_type.contains("swap")
        {
            return true;
        }
        // Hide unlabeled unmounted partitions under 2 GiB (typically boot/EFI/MSR/recovery).
        self.size < 2 * 1024 * 1024 * 1024
    }

    pub fn title(&self) -> String {
        if self.mount().as_deref() == Some(Path::new("/")) {
            return format!(
                "System ({})",
                Path::new(&self.name)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            );
        }
        self.label
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.name.clone())
    }
}

pub fn drives() -> Result<Vec<Drive>, String> {
    #[derive(Deserialize)]
    struct Devices {
        blockdevices: Vec<Drive>,
    }
    let mut cmd = Command::new("lsblk");
    cmd.args([
        "--json",
        "--paths",
        "--bytes",
        "--output",
        "NAME,LABEL,MOUNTPOINTS,FSTYPE,PARTTYPENAME,SIZE",
    ]);
    let stdout = capture_with_timeout(cmd, &AtomicBool::new(false), Duration::from_secs(10))?;
    let devices: Devices = serde_json::from_slice(&stdout).map_err(|e| e.to_string())?;
    fn flatten(drives: Vec<Drive>, result: &mut Vec<Drive>) {
        for mut drive in drives {
            flatten(std::mem::take(&mut drive.children), result);
            if drive
                .fstype
                .as_deref()
                .is_some_and(|fs| !matches!(fs, "swap" | "squashfs" | "crypto_LUKS"))
                && !drive.mount().is_some_and(|p| {
                    p.starts_with("/boot") || p.starts_with("/var") || p.starts_with("/usr")
                })
            {
                drive.usage = drive.mount().and_then(|m| stat_usage(&m));
                result.push(drive);
            }
        }
    }
    let mut result = Vec::new();
    flatten(devices.blockdevices, &mut result);
    Ok(result)
}

pub fn mount_drive(device: &str, unmount: bool, cancel: &AtomicBool) -> Result<(), String> {
    if !device.starts_with("/dev/") {
        return Err("Select a block device".into());
    }
    let mut cmd = Command::new("udisksctl");
    cmd.arg(if unmount { "unmount" } else { "mount" })
        .arg("-b")
        .arg(device);
    run_command(cmd, None, cancel, Some(Duration::from_secs(60)), None, None)
}

pub fn open_drive(device: &str, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let find = || {
        drives()?
            .into_iter()
            .find(|drive| drive.name == device)
            .ok_or_else(|| "The device is no longer connected. Refresh Devices.".to_string())
    };
    if let Some(path) = find()?.mount() {
        return Ok(path);
    }
    mount_drive(device, false, cancel)?;
    find()?.mount().ok_or_else(|| {
        "The volume mounted, but its folder was not reported. Refresh Devices.".into()
    })
}

impl Drive {
    pub fn can_unmount(&self) -> bool {
        self.mount().is_some_and(|path| {
            !matches!(path.to_str(), Some("/" | "/home" | "/usr" | "/var"))
                && !path.starts_with("/boot")
        })
    }
}

pub fn connect(uri: &str, password: &str, cancel: &AtomicBool) -> Result<(), String> {
    if !uri.starts_with("smb://") && !uri.starts_with("sftp://") {
        return Err("Enter an smb:// or sftp:// address".into());
    }
    let authority = uri
        .split_once("://")
        .unwrap()
        .1
        .split('/')
        .next()
        .unwrap_or_default();
    if authority.is_empty() {
        return Err("Enter the server hostname".into());
    }
    if password.contains(['\r', '\n']) {
        return Err("Passwords cannot contain line breaks".into());
    }
    if let Some((user, _)) = authority.split_once('@') {
        if user.contains(':') {
            return Err("Enter your password in the password field".into());
        }
    } else if !password.is_empty() {
        return Err("Include your username in the address, such as sftp://name@server".into());
    }
    let input = if password.is_empty() {
        None
    } else if uri.starts_with("smb://") {
        // With the username in the URI, gio asks for the default domain and password.
        Some(format!("\n{password}\n"))
    } else {
        Some(format!("{password}\n"))
    };
    let mut cmd = Command::new("gio");
    cmd.env("LC_ALL", "C").args(["mount", uri]);
    run_command(
        cmd,
        input,
        cancel,
        Some(Duration::from_secs(30)),
        None,
        None,
    )
}

pub enum Preview {
    Image(PathBuf, Option<tempfile::TempDir>),
    Text(String),
    External,
}

pub fn preview(path: &Path, kind: &str, cancel: &AtomicBool) -> Result<Preview, String> {
    preview_page(path, kind, 1, cancel)
}

pub fn preview_metadata(path: &Path, kind: &str, cancel: &AtomicBool) -> Option<String> {
    if kind.starts_with("image/") && kind != "image/svg+xml" {
        return image::image_dimensions(path)
            .ok()
            .map(|(w, h)| format!("{w} × {h} px"));
    }
    if kind.starts_with("video/") || kind.starts_with("audio/") {
        let mut cmd = Command::new("ffprobe");
        cmd.args([
            "-v",
            "error",
            "-show_entries",
            "format=duration,bit_rate:stream=width,height",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path);
        let data = capture_with_timeout(cmd, cancel, Duration::from_secs(5)).ok()?;
        let text = String::from_utf8_lossy(&data);
        let mut parts = Vec::new();
        let (mut width, mut height) = (None, None);
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("width=") {
                width = Some(v.to_string());
            } else if let Some(v) = line.strip_prefix("height=") {
                height = Some(v.to_string());
            } else if let Some(v) = line.strip_prefix("duration=")
                && let Ok(secs) = v.parse::<f64>()
            {
                let total = secs.round() as u64;
                parts.push(format!("{}:{:02}", total / 60, total % 60));
            } else if let Some(v) = line.strip_prefix("bit_rate=")
                && let Ok(bps) = v.parse::<u64>()
            {
                parts.push(format!("{} kbps", bps / 1000));
            }
        }
        if let (Some(w), Some(h)) = (width, height) {
            parts.insert(0, format!("{w} × {h}"));
        }
        return (!parts.is_empty()).then(|| parts.join(" · "));
    }
    None
}

pub fn preview_page(
    path: &Path,
    kind: &str,
    page: usize,
    cancel: &AtomicBool,
) -> Result<Preview, String> {
    if kind.starts_with("image/") {
        if kind == "image/svg+xml" {
            if path.metadata().map_err(|e| e.to_string())?.len() > 4 * 1024 * 1024 {
                return Err("This SVG is too large for Quick Look. Use Open File.".into());
            }
            return Ok(Preview::Image(path.into(), None));
        }
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let output = temp.path().join("preview.png");
        let mut reader = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(192 * 1024 * 1024);
        reader.limits(limits);
        reader
            .decode()
            .map_err(|e| e.to_string())?
            .thumbnail(1100, 800)
            .save(&output)
            .map_err(|e| e.to_string())?;
        return Ok(Preview::Image(output, Some(temp)));
    }
    if kind == "application/pdf" || kind.starts_with("video/") {
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let output = temp.path().join("preview.png");
        let mut cmd = if kind == "application/pdf" {
            let mut cmd = Command::new("pdftoppm");
            let page_str = page.max(1).to_string();
            cmd.args(["-f", &page_str, "-singlefile", "-scale-to", "1100", "-png"])
                .arg(path)
                .arg(temp.path().join("preview"));
            cmd
        } else {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-v", "error", "-i"])
                .arg(path)
                .args([
                    "-frames:v",
                    "1",
                    "-vf",
                    "scale=1100:800:force_original_aspect_ratio=decrease",
                    "-y",
                ])
                .arg(&output);
            cmd
        };
        cmd.stdin(Stdio::null());
        command_with_timeout(cmd, cancel, Duration::from_secs(30))?;
        return Ok(Preview::Image(output, Some(temp)));
    }
    if kind.starts_with("text/")
        || matches!(
            kind,
            "application/json" | "application/javascript" | "application/toml" | "application/yaml"
        )
    {
        let mut text = Vec::new();
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .map_err(|e| e.to_string())?;
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("Select a regular file".into());
        }
        file.take(128 * 1024)
            .read_to_end(&mut text)
            .map_err(|e| e.to_string())?;
        return Ok(Preview::Text(String::from_utf8_lossy(&text).into()));
    }
    Ok(Preview::External)
}

use std::os::unix::fs::OpenOptionsExt;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("notes.txt");
        fs::write(&source, "hello").unwrap();
        let zip = archive(&[source], temp.path(), false, &AtomicBool::new(false)).unwrap();
        let folder = archive(&[zip], temp.path(), true, &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(folder.join("notes.txt")).unwrap(), b"hello");
    }
    #[test]
    fn extraction_rejects_parent_paths() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("notes"), "data").unwrap();
        let output = root.path().join("bad.tar");
        let result = Command::new("bsdtar")
            .args(["-cf"])
            .arg(&output)
            .args(["--format=ustar", "-s", ",notes,../escaped,"])
            .arg("-C")
            .arg(root.path())
            .arg("notes")
            .status()
            .unwrap();
        assert!(result.success());
        assert!(archive(&[output], root.path(), true, &AtomicBool::new(false)).is_err());
        assert!(!root.path().join("escaped").exists());
    }

    #[test]
    fn network_addresses_are_validated_before_connecting() {
        let cancel = AtomicBool::new(false);
        assert!(connect("file:///etc", "", &cancel).is_err());
        assert!(connect("sftp://", "", &cancel).is_err());
        assert!(connect("sftp://user:secret@server", "", &cancel).is_err());
        assert!(connect("sftp://server", "secret", &cancel).is_err());
    }

    #[test]
    fn strip_archive_extension_handles_double_extensions() {
        assert_eq!(
            strip_archive_extension(Path::new("backup.tar.gz")),
            "backup"
        );
        assert_eq!(strip_archive_extension(Path::new("src.tar.zst")), "src");
        assert_eq!(strip_archive_extension(Path::new("notes.tgz")), "notes");
        assert_eq!(strip_archive_extension(Path::new("archive.zip")), "archive");
        assert!(is_archive_path(
            Path::new("x.tar.zst"),
            "application/octet-stream"
        ));
        assert!(is_archive_path(
            Path::new("x.rar"),
            "application/octet-stream"
        ));
    }

    #[test]
    fn decompresses_gzip_files_larger_than_16_mib() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let raw = temp.path().join("large.bin");
        let total_bytes: usize = 17 * 1024 * 1024;
        {
            let mut file = fs::File::create(&raw).unwrap();
            let chunk = vec![0x5a_u8; 1024 * 1024];
            for _ in 0..17 {
                file.write_all(&chunk).unwrap();
            }
        }
        let status = Command::new("gzip").arg("-1").arg(&raw).status().unwrap();
        assert!(status.success());

        let gz = temp.path().join("large.bin.gz");
        assert!(gz.is_file());
        let extracted = archive(&[gz], temp.path(), true, &AtomicBool::new(false)).unwrap();
        assert_eq!(extracted, raw);
        assert_eq!(extracted.metadata().unwrap().len(), total_bytes as u64);
    }
}

#[cfg(test)]
mod volume_tests {
    use super::*;
    #[test]
    fn root_volume_opens_as_system_without_eject() {
        let drive:Drive=serde_json::from_str(r#"{"name":"/dev/nvme0n1p5","label":null,"fstype":"ext4","mountpoints":["/home","/"],"size":512000000000}"#).unwrap();
        assert_eq!(drive.mount().unwrap(), PathBuf::from("/"));
        assert!(drive.title().starts_with("System"));
        assert!(!drive.can_unmount());
        let drive:Drive=serde_json::from_str(r#"{"name":"/dev/test","label":"Data","fstype":"ext4","mountpoints":["/run/media/user/Data"]}"#).unwrap();
        assert!(drive.can_unmount());
        assert_eq!(drive.title(), "Data");
    }
    #[test]
    fn system_partition_detection_hides_tiny_unlabeled_unmounted_volumes() {
        let efi: Drive = serde_json::from_str(r#"{"name":"/dev/nvme0n1p4","label":null,"fstype":"vfat","mountpoints":[null],"size":536870912}"#).unwrap();
        assert!(efi.is_system_partition());
        let labeled: Drive = serde_json::from_str(r#"{"name":"/dev/sdb1","label":"Backup","fstype":"ext4","mountpoints":[null],"size":536870912}"#).unwrap();
        assert!(!labeled.is_system_partition());
        let big: Drive = serde_json::from_str(r#"{"name":"/dev/nvme0n1p2","label":null,"fstype":"ntfs","mountpoints":[null],"size":100000000000}"#).unwrap();
        assert!(!big.is_system_partition());
    }
    #[test]
    fn desktop_timeout_stops_waiting() {
        let mut command = Command::new("sleep");
        command.arg("2");
        assert!(
            run_command(
                command,
                None,
                &AtomicBool::new(false),
                Some(Duration::from_millis(10)),
                None,
                None,
            )
            .unwrap_err()
            .contains("timed out")
        );
    }

    #[test]
    fn command_with_timeout_stops_hanging_process() {
        let mut command = Command::new("sleep");
        command.arg("2");
        assert!(
            command_with_timeout(command, &AtomicBool::new(false), Duration::from_millis(10))
                .unwrap_err()
                .contains("timed out")
        );
    }
    #[test]
    fn archive_preview_is_read_only_and_preserves_empty_directories() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir_all(source.join("empty")).unwrap();
        fs::write(source.join("note.txt"), b"hello").unwrap();
        let file = archive(&[source], root.path(), false, &AtomicBool::new(false)).unwrap();
        let before = fs::read_dir(root.path()).unwrap().count();
        let members = archive_members(&file, &AtomicBool::new(false)).unwrap();
        assert!(
            members
                .iter()
                .any(|m| m.path == Path::new("source/empty") && m.directory)
        );
        assert!(
            members
                .iter()
                .any(|m| m.path == Path::new("source/note.txt") && !m.directory)
        );
        assert_eq!(before, fs::read_dir(root.path()).unwrap().count());
    }
    #[test]
    fn archive_preview_rejects_traversal_and_limits_entry_count() {
        let cancel = AtomicBool::new(false);
        assert!(parse_archive_members("../escape\n", &cancel).is_err());
        assert!(parse_archive_members("/absolute\n", &cancel).is_err());
        assert!(parse_archive_members("safe\n", &AtomicBool::new(true)).is_err());
        let many = (0..50_001)
            .map(|n| format!("file-{n}\n"))
            .collect::<String>();
        assert!(parse_archive_members(&many, &cancel).is_err());
    }
}

pub fn capture(command: Command, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    capture_with_timeout(command, cancel, Duration::from_secs(60))
}

fn capture_with_timeout(
    command: Command,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    use std::io::Seek;
    let mut output = tempfile::tempfile().map_err(|e| e.to_string())?;
    run_command(
        command,
        None,
        cancel,
        Some(timeout),
        Some(&output),
        Some(16 * 1024 * 1024),
    )?;
    output.rewind().map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    output
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > 16 * 1024 * 1024 {
        return Err("Command output exceeds 16 MiB".into());
    }
    Ok(data)
}
