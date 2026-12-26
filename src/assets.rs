use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

/// Embedded icon assets for Shark.
pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];
    };
}

icons!(
    "add-01",
    "app-window",
    "archive",
    "arrow-up",
    "audio",
    "bookmark",
    "book",
    "cancel-01",
    "check-hi",
    "chevron-down-hi",
    "chevron-left",
    "chevron-right",
    "clock",
    "code",
    "copy",
    "cpu",
    "database",
    "document",
    "download",
    "eject",
    "external-link",
    "eye",
    "file",
    "file-text",
    "filter",
    "folder-01",
    "folder",
    "git-branch",
    "globe",
    "grid",
    "hard-drive",
    "home",
    "image",
    "keyboard",
    "layers",
    "link",
    "list",
    "more-horizontal",
    "nav-archive",
    "nav-arrow-down",
    "nav-arrow-up",
    "nav-code",
    "nav-compare",
    "nav-desktop",
    "nav-documents",
    "nav-globe",
    "nav-moon",
    "nav-music",
    "nav-pictures",
    "nav-sun",
    "nav-terminal",
    "nav-tools",
    "nav-videos",
    "palette",
    "pdf",
    "pencil",
    "play",
    "rotate-ccw",
    "rotate-cw",
    "search",
    "server",
    "settings",
    "sidebar-left",
    "sliders",
    "table",
    "tag",
    "terminal",
    "trash",
    "video",
);

const PNG_ASSETS: &[(&str, &[u8])] = &[
    (
        "folder-blue.png",
        include_bytes!("../assets/icons/folder-blue.png"),
    ),
    (
        "folder-green.png",
        include_bytes!("../assets/icons/folder-green.png"),
    ),
    (
        "folder-lime.png",
        include_bytes!("../assets/icons/folder-lime.png"),
    ),
    (
        "folder-orange.png",
        include_bytes!("../assets/icons/folder-orange.png"),
    ),
    (
        "folder-red.png",
        include_bytes!("../assets/icons/folder-red.png"),
    ),
    (
        "folder-yellow.png",
        include_bytes!("../assets/icons/folder-yellow.png"),
    ),
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = PNG_ASSETS.iter().find(|(n, _)| *n == path) {
            return Ok(Some(Cow::Borrowed(*bytes)));
        }
        let name = path.trim_end_matches(".svg");
        Ok(ICONS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}
