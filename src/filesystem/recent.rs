//! Linux XBEL recent files reader (`~/.local/share/recently-used.xbel`).

use crate::models::file_entry::FileEntry;
use std::path::PathBuf;

const MAX_RECENT_ITEMS: usize = 200;

/// Load recently used local files sorted newest-first.
pub fn load_recent() -> Vec<FileEntry> {
    let Some(data_dir) = dirs::data_local_dir() else {
        return Vec::new();
    };
    load_from_file(&data_dir.join("recently-used.xbel"))
}

pub fn load_from_file(path: &std::path::Path) -> Vec<FileEntry> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = parse_xbel(&content);
    // Newest modified timestamp first (ISO-8601 sorts lexicographically).
    found.sort_by(|a, b| b.0.cmp(&a.0));

    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (_, item_path) in found {
        if entries.len() >= MAX_RECENT_ITEMS {
            break;
        }
        if !seen.insert(item_path.clone()) || !item_path.exists() {
            continue;
        }
        if let Ok(entry) = FileEntry::from_path(&item_path) {
            entries.push(entry);
        }
    }
    entries
}

fn parse_xbel(xml: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(idx) = rest.find("<bookmark ") {
        rest = &rest[idx + 10..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let attrs = &rest[..end];
        rest = &rest[end + 1..];
        let Some(href) = extract_attr(attrs, "href") else {
            continue;
        };
        let Some(raw_path) = href.strip_prefix("file://") else {
            continue;
        };
        let decoded = percent_decode(&unescape_xml(raw_path));
        if decoded.is_empty() || !decoded.starts_with('/') {
            continue;
        }
        let modified = extract_attr(attrs, "modified")
            .or_else(|| extract_attr(attrs, "visited"))
            .unwrap_or_default();
        out.push((modified, PathBuf::from(decoded)));
    }
    out
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let pattern = format!("{name}=\"");
    let start = attrs.find(&pattern)? + pattern.len();
    let tail = &attrs[start..];
    let end = tail.find('"')?;
    Some(tail[..end].to_string())
}

fn unescape_xml(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders_xbel_bookmarks() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0">
  <bookmark href="file:///tmp/my%20doc%20&amp;%20notes.txt" modified="2026-01-01T10:00:00Z"/>
  <bookmark href="https://example.com/skip" modified="2026-01-03T10:00:00Z"/>
  <bookmark href="file:///tmp/newer.png" modified="2026-01-02T10:00:00Z"/>
</xbel>"#;
        let parsed = parse_xbel(xml);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].1, PathBuf::from("/tmp/my doc & notes.txt"));
        assert_eq!(parsed[1].1, PathBuf::from("/tmp/newer.png"));
    }
}
