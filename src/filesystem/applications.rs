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
    pub terminal: bool,
    pub exec: String,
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
                if let Some((name, exec, terminal)) = parse(&text, &mime) {
                    apps.push(Application {
                        id,
                        name,
                        path,
                        terminal,
                        exec,
                    });
                }
            }
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    Ok((mime, apps))
}

fn parse(text: &str, mime: &str) -> Option<(String, String, bool)> {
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
    let name = values.get("Name").filter(|s| !s.is_empty())?.to_string();
    let exec = values.get("Exec")?.to_string();
    let terminal = values
        .get("Terminal")
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    Some((name, exec, terminal))
}

fn spawn_in_terminal(program: &str, args: &[String]) -> Result<(), String> {
    let try_spawn = |term: &str, prefix: &[&str]| {
        Command::new(term)
            .args(prefix)
            .arg(program)
            .args(args)
            .spawn()
    };
    let env_term = std::env::var("TERMINAL").ok();
    let mut last_err = None;
    let attempts: Vec<(&str, Vec<&str>)> = [
        ("xdg-terminal-exec", vec![]),
        ("alacritty", vec!["-e"]),
        ("kitty", vec![]),
        ("wezterm", vec!["start", "--"]),
        ("foot", vec![]),
        ("gnome-terminal", vec!["--"]),
        ("xterm", vec!["-e"]),
    ]
    .into_iter()
    .collect();
    if let Some(term) = env_term.as_deref() {
        match try_spawn(term, &["-e"]) {
            Ok(_) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }
    for (term, prefix) in attempts {
        match try_spawn(term, &prefix) {
            Ok(_) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }
    Err(format!(
        "Could not launch terminal for {program}: {}",
        last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "no terminal emulator found".into())
    ))
}

pub fn launch(app: &Application, file: &Path, mime: &str, remember: bool) -> Result<(), String> {
    if app.terminal {
        let mut parts = app.exec.split_whitespace();
        let program = parts
            .next()
            .ok_or_else(|| format!("{} has no executable command", app.name))?;
        let mut args = Vec::new();
        let mut inserted_file = false;
        let file_str = file.to_string_lossy().into_owned();
        for token in parts {
            match token {
                "%f" | "%F" | "%u" | "%U" => {
                    args.push(file_str.clone());
                    inserted_file = true;
                }
                t if t.starts_with('%') => {}
                other => args.push(other.to_owned()),
            }
        }
        if !inserted_file {
            args.push(file_str);
        }
        spawn_in_terminal(program, &args)?;
    } else {
        command(
            "gio",
            &["launch".as_ref(), app.path.as_os_str(), file.as_os_str()],
        )?;
    }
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
        assert_eq!(
            parse(entry, "text/plain"),
            Some(("Editor".into(), "editor %f".into(), false))
        );
        let term = "[Desktop Entry]\nType=Application\nName=Neovim\nExec=nvim %F\nTerminal=true\nMimeType=text/markdown;\n";
        assert_eq!(
            parse(term, "text/markdown"),
            Some(("Neovim".into(), "nvim %F".into(), true))
        );
        assert!(parse(entry, "image/png").is_none());
        assert!(parse(&format!("{entry}Hidden=true\n"), "text/plain").is_none());
        assert!(parse("[Desktop Entry]\nType=Link\nName=X", "text/plain").is_none());
    }
}
