//! XDG application discovery; launching stays with the desktop's command tools.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

fn command(program: &str, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub fn list(path: &Path) -> Result<(String, Vec<Application>), String> {
    let mime = command(
        "xdg-mime",
        &["query".as_ref(), "filetype".as_ref(), path.as_os_str()],
    )?;
    let roots = dirs::data_local_dir()
        .into_iter()
        .chain(std::env::split_paths(
            &std::env::var_os("XDG_DATA_DIRS")
                .unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
        ))
        .map(|p| p.join("applications"))
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let mut apps = Vec::new();
    for root in roots {
        let mut pending = vec![root.clone()];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    pending.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "desktop") {
                    continue;
                }
                let id = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('/', "-");
                if !seen.insert(id.clone()) {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if let Some(name) = parse(&text, &mime) {
                    apps.push(Application { id, name, path });
                }
            }
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    Ok((mime, apps))
}

fn parse(text: &str, mime: &str) -> Option<String> {
    let mut active = false;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            active = line == "[Desktop Entry]";
        } else if active {
            if let Some((k, v)) = line.split_once('=') {
                values.insert(k, v);
            }
        }
    }
    if values.get("Type") != Some(&"Application")
        || values.get("Hidden") == Some(&"true")
        || values.get("NoDisplay") == Some(&"true")
        || !values.contains_key("Exec")
        || !values
            .get("MimeType")
            .is_some_and(|s| s.split(';').any(|t| t == mime))
    {
        return None;
    }
    values
        .get("Name")
        .filter(|s| !s.is_empty())
        .map(|s| (*s).to_owned())
}

pub fn launch(app: &Application, file: &Path, mime: &str, remember: bool) -> Result<(), String> {
    command(
        "gio",
        &["launch".as_ref(), app.path.as_os_str(), file.as_os_str()],
    )?;
    if remember {
        command(
            "xdg-mime",
            &["default".as_ref(), app.id.as_ref(), mime.as_ref()],
        )
        .map_err(|error| {
            format!("File opened, but the default application was not saved: {error}")
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_entries_match_mime_and_respect_hidden_overrides() {
        let entry = "[Desktop Entry]\nType=Application\nName=Editor\nExec=editor %f\nMimeType=text/plain;\n";
        assert_eq!(parse(entry, "text/plain").as_deref(), Some("Editor"));
        assert!(parse(entry, "image/png").is_none());
        assert!(parse(&format!("{entry}Hidden=true\n"), "text/plain").is_none());
        assert!(parse("[Desktop Entry]\nType=Link\nName=X", "text/plain").is_none());
    }
}
