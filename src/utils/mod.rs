//! Utility functions for the Shark file manager.

use md5::{Digest, Md5};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Convert bytes to human-readable size string.
pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TB: f64 = 1024.0 * 1024.0 * 1024.0 * 1024.0;

    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else if bytes == 1 {
        "1 byte".to_string()
    } else {
        format!("{} bytes", bytes)
    }
}

/// Format SystemTime to readable string.
pub fn format_date(time: Option<SystemTime>) -> String {
    let Some(time) = time else {
        return "Unknown".to_string();
    };
    let dt: chrono::DateTime<chrono::Local> = time.into();
    dt.format("%Y-%m-%d %H:%M").to_string()
}

/// Format Unix file permissions to standard rwxrwxrwx string.
pub fn format_permissions(mode: u32, is_dir: bool) -> String {
    if mode == 0 {
        return "---------".to_string();
    }

    let dir_char = if is_dir { 'd' } else { '-' };
    let user_r = if mode & 0o400 != 0 { 'r' } else { '-' };
    let user_w = if mode & 0o200 != 0 { 'w' } else { '-' };
    let user_x = if mode & 0o100 != 0 { 'x' } else { '-' };

    let group_r = if mode & 0o040 != 0 { 'r' } else { '-' };
    let group_w = if mode & 0o020 != 0 { 'w' } else { '-' };
    let group_x = if mode & 0o010 != 0 { 'x' } else { '-' };

    let other_r = if mode & 0o004 != 0 { 'r' } else { '-' };
    let other_w = if mode & 0o002 != 0 { 'w' } else { '-' };
    let other_x = if mode & 0o001 != 0 { 'x' } else { '-' };

    format!(
        "{}{}{}{}{}{}{}{}{}{}",
        dir_char, user_r, user_w, user_x, group_r, group_w, group_x, other_r, other_w, other_x
    )
}

/// Get user-friendly description for MIME content type.
pub fn get_content_type_description(mime: &str, is_dir: bool) -> String {
    if is_dir {
        return "Folder".to_string();
    }

    match mime {
        "text/plain" => "Plain Text Document".to_string(),
        "text/x-rust" => "Rust Source File".to_string(),
        "text/x-python" => "Python Script".to_string(),
        "text/x-c" => "C Source Code".to_string(),
        "text/x-c++" => "C++ Source Code".to_string(),
        "application/javascript" => "JavaScript File".to_string(),
        "text/html" => "HTML Document".to_string(),
        "text/css" => "CSS Stylesheet".to_string(),
        "application/json" => "JSON Document".to_string(),
        "application/toml" => "TOML Configuration".to_string(),
        "application/yaml" => "YAML Document".to_string(),
        "application/xml" => "XML Document".to_string(),
        "application/pdf" => "PDF Document".to_string(),
        "application/zip" => "Zip Archive".to_string(),
        "application/x-archive" => "Compressed Archive".to_string(),
        "application/x-shellscript" => "Shell Script".to_string(),
        "application/x-executable" => "Executable Program".to_string(),
        "application/vnd.appimage" => "AppImage".to_string(),
        "image/png" => "PNG Image".to_string(),
        "image/jpeg" => "JPEG Image".to_string(),
        "image/gif" => "GIF Image".to_string(),
        "image/svg+xml" => "SVG Vector Graphic".to_string(),
        "image/webp" => "WebP Image".to_string(),
        "video/mp4" => "MP4 Video".to_string(),
        "audio/mpeg" => "MP3 Audio".to_string(),
        _ => {
            if mime.starts_with("image/") {
                "Image".to_string()
            } else if mime.starts_with("video/") {
                "Video".to_string()
            } else if mime.starts_with("audio/") {
                "Audio".to_string()
            } else if mime.starts_with("text/") {
                "Text Document".to_string()
            } else {
                "File".to_string()
            }
        }
    }
}

/// Natural alphanumeric comparison so "file2" sorts before "file10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(ac), Some(bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut a_digits = String::new();
                while let Some(c) = ai.next_if(|c| c.is_ascii_digit()) {
                    a_digits.push(c);
                }
                let mut b_digits = String::new();
                while let Some(c) = bi.next_if(|c| c.is_ascii_digit()) {
                    b_digits.push(c);
                }
                let a_trim = a_digits.trim_start_matches('0');
                let b_trim = b_digits.trim_start_matches('0');
                let ord = a_trim
                    .len()
                    .cmp(&b_trim.len())
                    .then_with(|| a_trim.cmp(b_trim))
                    .then_with(|| a_digits.len().cmp(&b_digits.len()));
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(ac), Some(bc)) => {
                let ord = ac
                    .to_ascii_lowercase()
                    .cmp(&bc.to_ascii_lowercase());
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Resolve POSIX uid/gid to user and group names with numeric fallback.
pub fn resolve_owner_group(uid: u32, gid: u32) -> (String, String) {
    use std::ffi::CStr;
    let user = unsafe {
        let mut pwd = std::mem::zeroed::<libc::passwd>();
        let mut buf = vec![0i8; 4096];
        let mut result = std::ptr::null_mut();
        if libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result) == 0
            && !result.is_null()
            && !pwd.pw_name.is_null()
        {
            CStr::from_ptr(pwd.pw_name).to_string_lossy().into_owned()
        } else {
            uid.to_string()
        }
    };
    let group = unsafe {
        let mut grp = std::mem::zeroed::<libc::group>();
        let mut buf = vec![0i8; 4096];
        let mut result = std::ptr::null_mut();
        if libc::getgrgid_r(gid, &mut grp, buf.as_mut_ptr(), buf.len(), &mut result) == 0
            && !result.is_null()
            && !grp.gr_name.is_null()
        {
            CStr::from_ptr(grp.gr_name).to_string_lossy().into_owned()
        } else {
            gid.to_string()
        }
    };
    (user, group)
}

/// Format free disk space for a given path using POSIX statvfs.
pub fn get_disk_free_space<P: AsRef<Path>>(path: P) -> Option<String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let cpath = CString::new(path.as_ref().as_os_str().as_bytes()).ok()?;
    unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(cpath.as_ptr(), &mut stat) == 0 {
            let free_bytes = stat.f_bavail as u64 * stat.f_frsize as u64;
            return Some(format_size(free_bytes));
        }
    }
    None
}

/// Check if a file is an image based on MIME type or file extension.
pub fn is_image_entry(content_type: &str, path: &Path) -> bool {
    if content_type.starts_with("image/") {
        return true;
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        matches!(
            ext.to_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "tiff" | "tif" | "avif"
        )
    } else {
        false
    }
}

/// Check if a file is a video based on MIME type or file extension.
pub fn is_video_entry(content_type: &str, path: &Path) -> bool {
    if content_type.starts_with("video/") {
        return true;
    }
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        matches!(
            ext.to_lowercase().as_str(),
            "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "m4v" | "3gp" | "ts" | "mpg" | "mpeg"
        )
    } else {
        false
    }
}

/// Check if an entry is previewable media (image or video).
pub fn is_previewable_media(content_type: &str, path: &Path) -> bool {
    is_image_entry(content_type, path) || is_video_entry(content_type, path)
}

/// RFC 2396 percent-encode path for Freedesktop URI standard.
pub fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        match *b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*b as char);
            }
            byte => {
                use std::fmt::Write;
                let _ = write!(out, "%{:02X}", byte);
            }
        }
    }
    out
}

fn thumbnails_cache_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|c| c.join("thumbnails"))
}

fn is_thumbnail_fresh(source: &Path, thumb: &Path) -> bool {
    let Ok(src_mtime) = std::fs::metadata(source).and_then(|m| m.modified()) else {
        return false;
    };
    let Ok(thumb_mtime) = std::fs::metadata(thumb).and_then(|m| m.modified()) else {
        return false;
    };
    thumb_mtime >= src_mtime
}

/// Find a cached Freedesktop thumbnail on disk in $XDG_CACHE_HOME/thumbnails/.
/// Supports both RFC 2396 percent-encoded URIs (Dolphin/GNOME) and raw URIs.
pub fn find_cached_thumbnail_path(path: &Path) -> Option<PathBuf> {
    let thumbs_root = thumbnails_cache_root()?;

    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let p1 = canonical.to_string_lossy();
    let p2 = path.to_string_lossy();

    let mut hashes = Vec::with_capacity(4);
    for p in [&p1, &p2] {
        let enc_uri = format!("file://{}", percent_encode_path(p));
        hashes.push(format!("{:x}", Md5::digest(enc_uri.as_bytes())));
        let raw_uri = format!("file://{}", p);
        hashes.push(format!("{:x}", Md5::digest(raw_uri.as_bytes())));
    }

    for folder in ["large", "normal", "x-large"] {
        let dir = thumbs_root.join(folder);
        for h in &hashes {
            let p = dir.join(format!("{}.png", h));
            if p.exists() && is_thumbnail_fresh(path, &p) {
                return Some(p);
            }
        }
    }
    None
}

/// Generate a thumbnail into $XDG_CACHE_HOME/thumbnails/normal/ in a background worker.
pub fn generate_thumbnail_file(path: &Path, content_type: &str, _size: u64) -> Option<PathBuf> {
    if content_type == "application/vnd.appimage" {
        return crate::appimage_icon::thumbnail(path);
    }
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path_str = canonical.to_string_lossy();
    let enc_uri = format!("file://{}", percent_encode_path(&path_str));
    let hash = format!("{:x}", Md5::digest(enc_uri.as_bytes()));
    let normal_cache = thumbnails_cache_root()?.join("normal");
    let _ = std::fs::create_dir_all(&normal_cache);
    let target_thumb = normal_cache.join(format!("{}.png", hash));

    if target_thumb.exists() && is_thumbnail_fresh(path, &target_thumb) {
        return Some(target_thumb);
    }

    // 1. Video thumbnail via ffmpegthumbnailer or ffmpeg
    if is_video_entry(content_type, path) {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let timeout = std::time::Duration::from_secs(15);

        let mut thumb_cmd = std::process::Command::new("ffmpegthumbnailer");
        let saved = tempfile::Builder::new()
            .suffix(".png")
            .tempfile_in(&normal_cache)
            .ok()
            .and_then(|tmp| {
                thumb_cmd
                    .arg("-i")
                    .arg(path)
                    .arg("-o")
                    .arg(tmp.path())
                    .arg("-s")
                    .arg("256")
                    .arg("-c")
                    .arg("png");
                if crate::filesystem::desktop::command_with_timeout(thumb_cmd, &cancel, timeout)
                    .is_ok()
                    && tmp.path().metadata().map(|m| m.len() > 0).unwrap_or(false)
                {
                    tmp.persist(&target_thumb).ok().map(|_| target_thumb.clone())
                } else {
                    None
                }
            });
        if saved.is_some() {
            return saved;
        }

        let mut ff_cmd = std::process::Command::new("ffmpeg");
        let saved = tempfile::Builder::new()
            .suffix(".png")
            .tempfile_in(&normal_cache)
            .ok()
            .and_then(|tmp| {
                ff_cmd
                    .arg("-ss")
                    .arg("00:00:01")
                    .arg("-i")
                    .arg(path)
                    .arg("-vframes")
                    .arg("1")
                    .arg("-vf")
                    .arg("scale=256:-1")
                    .arg("-y")
                    .arg(tmp.path());
                if crate::filesystem::desktop::command_with_timeout(ff_cmd, &cancel, timeout)
                    .is_ok()
                    && tmp.path().metadata().map(|m| m.len() > 0).unwrap_or(false)
                {
                    tmp.persist(&target_thumb).ok().map(|_| target_thumb.clone())
                } else {
                    None
                }
            });
        if saved.is_some() {
            return saved;
        }
    }

    // 2. Image thumbnail via image crate downsampled to 256x256
    if is_image_entry(content_type, path) {
        if let Ok(reader) = image::ImageReader::open(path) {
            if let Ok(mut reader) = reader.with_guessed_format() {
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(16384);
                limits.max_image_height = Some(16384);
                limits.max_alloc = Some(192 * 1024 * 1024);
                reader.limits(limits);
                if let Ok(img) = reader.decode() {
                    let thumb = img.thumbnail(256, 256);
                    if let Ok(mut tmp) = tempfile::Builder::new()
                        .suffix(".png")
                        .tempfile_in(&normal_cache)
                    {
                        use std::io::Write;
                        if thumb.write_to(&mut tmp, image::ImageFormat::Png).is_ok()
                            && tmp.flush().is_ok()
                            && tmp.persist(&target_thumb).is_ok()
                        {
                            return Some(target_thumb);
                        }
                    }
                }
            }
        }
    }

    None
}

/// Truncate a long filename in the middle so its file extension stays visible.
pub fn middle_truncate(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars || max_chars < 6 {
        return name.to_string();
    }
    let ext_len = name
        .rfind('.')
        .filter(|&dot| dot > 0)
        .map(|dot| name[dot..].chars().count())
        .filter(|&len| len <= 10 && len < chars.len() / 2)
        .unwrap_or(0);
    let tail = if ext_len > 0 {
        ext_len + ((max_chars - ext_len - 1) / 3).min(4)
    } else {
        (max_chars - 1) / 3
    };
    let head = max_chars.saturating_sub(tail + 1);
    if head == 0 {
        return name.to_string();
    }
    let mut out = String::with_capacity(max_chars + 3);
    for ch in &chars[..head] {
        out.push(*ch);
    }
    out.push('…');
    for ch in &chars[chars.len() - tail..] {
        out.push(*ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_truncate_preserves_extensions() {
        assert_eq!(middle_truncate("short.txt", 20), "short.txt");
        let truncated = middle_truncate("d43bb67805fdf333b3ae8da0c30da44b.jpg", 18);
        assert!(truncated.contains('…'));
        assert!(truncated.ends_with(".jpg"));
        assert!(truncated.chars().count() <= 18);
        let no_ext = middle_truncate("Minimal_BlackWhite_Japanese_Torii_Gate", 18);
        assert!(no_ext.contains('…'));
        assert!(no_ext.chars().count() <= 18);
    }

    #[test]
    fn thumbnail_freshness_detects_newer_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("photo.png");
        let thumb = dir.path().join("thumb.png");
        std::fs::write(&source, b"old").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&thumb, b"cached").unwrap();
        assert!(is_thumbnail_fresh(&source, &thumb));

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&source, b"updated").unwrap();
        assert!(!is_thumbnail_fresh(&source, &thumb));
    }

    #[test]
    fn natural_sort_orders_numeric_runs_properly() {
        let mut names = vec!["file10.txt", "file2.txt", "file1.txt", "File03.txt"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["file1.txt", "file2.txt", "File03.txt", "file10.txt"]);
    }
}
