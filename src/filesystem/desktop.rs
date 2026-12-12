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
    run_command(command, None, cancel, None)
}

fn run_command(
    mut command: Command,
    input: Option<String>,
    cancel: &AtomicBool,
    timeout: Option<Duration>,
) -> Result<(), String> {
    let error_file = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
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
        let output = stage.path().join("contents");
        fs::create_dir(&output).map_err(|e| e.to_string())?;
        let mut cmd = Command::new("bsdtar");
        // libarchive rejects traversal through symlinks and parent-directory entries.
        cmd.args(["-x", "--no-same-owner", "--no-same-permissions", "-f"])
            .arg(&paths[0])
            .arg("-C")
            .arg(&output);
        command(cmd, cancel)?;
        output
    } else {
        let output = stage.path().join("Archive.zip");
        let mut cmd = Command::new("bsdtar");
        cmd.args(["--format=zip", "-cf"]).arg(&output);
        for path in paths {
            let parent = path.parent().ok_or("No parent directory")?;
            let name = path.file_name().ok_or("Missing file name")?;
            cmd.arg("-C").arg(parent).arg(Path::new(".").join(name));
        }
        command(cmd, cancel)?;
        output
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let stem = if extract {
        paths[0]
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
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
    pub size: u64,
    #[serde(default)]
    pub children: Vec<Drive>,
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
    let result = Command::new("lsblk")
        .args([
            "--json",
            "--paths",
            "--bytes",
            "--output",
            "NAME,LABEL,MOUNTPOINTS,FSTYPE,SIZE",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).into());
    }
    let devices: Devices = serde_json::from_slice(&result.stdout).map_err(|e| e.to_string())?;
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
    run_command(cmd, None, cancel, Some(Duration::from_secs(60)))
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
    run_command(cmd, input, cancel, None)
}

pub enum Preview {
    Image(PathBuf, Option<tempfile::TempDir>),
    Text(String),
    External,
}

pub fn preview(path: &Path, kind: &str, cancel: &AtomicBool) -> Result<Preview, String> {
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
            cmd.args(["-f", "1", "-singlefile", "-scale-to", "1100", "-png"])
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
        command(cmd, cancel)?;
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
    fn desktop_timeout_stops_waiting() {
        let mut command = Command::new("sleep");
        command.arg("2");
        assert!(
            run_command(
                command,
                None,
                &AtomicBool::new(false),
                Some(Duration::from_millis(10))
            )
            .unwrap_err()
            .contains("timed out")
        );
    }
}
