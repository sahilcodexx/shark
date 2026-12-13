//! Everyday browsing preferences and desktop controls.
use super::*;
use crate::filesystem::applications::{self, Application};
use std::collections::{BTreeMap, VecDeque};

pub(super) const SHORTCUTS: &[(&str, &str)] = &[
    ("Search", "ctrl-f"),
    ("Location", "ctrl-l"),
    ("Hidden files", "ctrl-h"),
    ("Copy", "ctrl-c"),
    ("Cut", "ctrl-x"),
    ("Paste", "ctrl-v"),
    ("Select all", "ctrl-a"),
    ("New folder", "ctrl-shift-n"),
    ("Rename", "f2"),
    ("Trash", "delete"),
    ("Delete permanently", "shift-delete"),
    ("Back", "alt-left"),
    ("Forward", "alt-right"),
    ("Parent folder", "alt-up"),
    ("Refresh", "ctrl-r"),
    ("Properties", "ctrl-i"),
    ("New tab", "ctrl-t"),
    ("Close tab", "ctrl-w"),
    ("Next tab", "ctrl-tab"),
    ("Previous tab", "ctrl-shift-tab"),
    ("Split view", "ctrl-d"),
    ("Search filters", "ctrl-shift-h"),
    ("Undo", "ctrl-z"),
    ("Quick Look", "space"),
];

#[derive(Clone)]
pub(super) struct TransferRequest {
    pub paths: Vec<PathBuf>,
    pub destination: PathBuf,
    pub moving: bool,
}
pub(super) enum Panel {
    Apps(PathBuf),
    Disk,
    Shortcuts,
}
#[derive(Default)]
pub(super) struct Comfort {
    pub panel: Option<Panel>,
    pub overlay_mask: u16,
    pub panel_focus: Option<gpui::FocusHandle>,
    pub apps: Vec<Application>,
    pub mime: String,
    pub selected_app: usize,
    pub remember: bool,
    pub query: String,
    pub loading: bool,
    pub error: Option<String>,
    pub capture: Option<String>,
    pub shortcuts: BTreeMap<String, String>,
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub queue: VecDeque<TransferRequest>,
    pub retry: Option<TransferRequest>,
    pub halted: bool,
    pub trash_dates: BTreeMap<PathBuf, String>,
    pub tab_hover: Option<(usize, gpui::Task<()>)>,
}

pub(super) fn bind(
    shortcuts: &BTreeMap<String, String>,
    name: &str,
    value: &str,
) -> Result<BTreeMap<String, String>, String> {
    if !SHORTCUTS.iter().any(|(n, _)| *n == name) {
        return Err("Unknown command".into());
    }
    let key =
        gpui::Keystroke::parse(value).map_err(|_| "Use a key such as ctrl-shift-f".to_string())?;
    if matches!(key.key.as_str(), "escape" | "tab" | "enter")
        || (!key.modifiers.control
            && !key.modifiers.alt
            && !key.key.starts_with('f')
            && !matches!(key.key.as_str(), "space" | "delete"))
    {
        return Err("Use Ctrl, Alt, a function key, Space or Delete".into());
    }
    let value = key.unparse();
    if matches!(value.as_str(), "ctrl-k" | "ctrl-p" | "f5") {
        return Err("Reserved alternate shortcut; choose another key".into());
    }
    for (other, default) in SHORTCUTS {
        if *other != name && shortcuts.get(*other).map(String::as_str).unwrap_or(default) == value {
            return Err(format!("Already assigned to {other}"));
        }
    }
    let mut next = shortcuts.clone();
    next.insert(name.to_owned(), value);
    Ok(next)
}

impl MainWindow {
    pub(super) fn save_comfort(&self) {
        let mut config = crate::config::Config::load();
        config.shortcuts = self.comfort.shortcuts.clone();
        config.reduced_motion = self.comfort.reduced_motion;
        config.high_contrast = self.comfort.high_contrast;
        config.save();
    }
    pub(super) fn next_transfer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.as_ref().is_some_and(|o| o.busy) {
            return;
        }
        self.comfort.halted = false;
        if let Some(request) = self.comfort.queue.pop_front() {
            self.start_transfer(
                request.paths,
                request.destination,
                request.moving,
                window,
                cx,
            );
        }
    }
    pub(super) fn open_apps(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.comfort.panel = Some(Panel::Apps(path.clone()));
        self.comfort.loading = true;
        self.comfort.error = None;
        self.comfort.query.clear();
        self.comfort.apps.clear();
        self.comfort.selected_app = 0;
        self.comfort.remember = false;
        let check = path.clone();
        let job = cx
            .background_executor()
            .spawn(async move { applications::list(&path) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                if !matches!(&this.comfort.panel,Some(Panel::Apps(path)) if *path==check) {
                    return;
                }
                this.comfort.loading = false;
                match result {
                    Ok((mime, apps)) => {
                        this.comfort.mime = mime;
                        this.comfort.apps = apps;
                    }
                    Err(e) => this.comfort.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn launch_app(&mut self, cx: &mut Context<Self>) {
        if self.comfort.loading {
            return;
        }
        let Some(Panel::Apps(path)) = &self.comfort.panel else {
            return;
        };
        let Some(app) = self
            .comfort
            .apps
            .iter()
            .filter(|a| {
                a.name
                    .to_lowercase()
                    .contains(&self.comfort.query.to_lowercase())
            })
            .nth(self.comfort.selected_app)
            .cloned()
        else {
            self.comfort.error = Some("Select an application or use Desktop Chooser".into());
            cx.notify();
            return;
        };
        let path = path.clone();
        let check = path.clone();
        let mime = self.comfort.mime.clone();
        let remember = self.comfort.remember;
        self.comfort.loading = true;
        self.comfort.error = None;
        let job = cx
            .background_executor()
            .spawn(async move { applications::launch(&app, &path, &mime, remember) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                if !matches!(&this.comfort.panel,Some(Panel::Apps(path)) if *path==check) {
                    return;
                }
                this.comfort.loading = false;
                match result {
                    Ok(()) => this.comfort.panel = None,
                    Err(e) => this.comfort.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn comfort_keys(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.comfort.panel.is_none() {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.comfort.capture = None;
            self.comfort.panel = None;
            cx.notify();
            return true;
        }
        if let Some(name) = self.comfort.capture.clone() {
            if !matches!(key, "control" | "shift" | "alt" | "super") {
                match bind(&self.comfort.shortcuts, &name, &ev.keystroke.unparse()) {
                    Ok(next) => {
                        self.comfort.shortcuts = next;
                        self.comfort.capture = None;
                        self.comfort.error = None;
                        self.save_comfort();
                    }
                    Err(e) => self.comfort.error = Some(e),
                }
            }
        } else if matches!(self.comfort.panel, Some(Panel::Apps(_))) {
            match key {
                "enter" => self.launch_app(cx),
                "down" => {
                    let count = self
                        .comfort
                        .apps
                        .iter()
                        .filter(|a| {
                            a.name
                                .to_lowercase()
                                .contains(&self.comfort.query.to_lowercase())
                        })
                        .count();
                    self.comfort.selected_app =
                        (self.comfort.selected_app + 1).min(count.saturating_sub(1));
                }
                "up" => self.comfort.selected_app = self.comfort.selected_app.saturating_sub(1),
                "backspace" => {
                    self.comfort.query.pop();
                    self.comfort.selected_app = 0;
                }
                _ => {
                    if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt {
                        if let Some(text) = &ev.keystroke.key_char {
                            self.comfort.query.push_str(text);
                            self.comfort.selected_app = 0;
                        }
                    }
                }
            }
        } else if matches!(self.comfort.panel, Some(Panel::Shortcuts)) {
            if key == "backspace" {
                self.comfort.query.pop();
            } else if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt {
                if let Some(text) = &ev.keystroke.key_char {
                    self.comfort.query.push_str(text);
                }
            }
        }
        cx.notify();
        true
    }
    pub(super) fn render_comfort_settings(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .text_color(theme.text_primary)
            .text_size(px(13.))
            .flex()
            .flex_col()
            .gap_2()
            .py_3()
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(theme.text_primary)
                    .child("Accessibility & Shortcuts"),
            )
            .child(
                theme_button("reduce-motion", ButtonLook::Secondary, theme)
                    .child(format!(
                        "{} Reduce motion",
                        if self.comfort.reduced_motion {
                            "☑"
                        } else {
                            "☐"
                        }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.comfort.reduced_motion = !this.comfort.reduced_motion;
                        cx.set_reduce_motion(this.comfort.reduced_motion);
                        this.save_comfort();
                        cx.notify();
                    })),
            )
            .child(
                theme_button("high-contrast", ButtonLook::Secondary, theme)
                    .child(format!(
                        "{} High contrast",
                        if self.comfort.high_contrast {
                            "☑"
                        } else {
                            "☐"
                        }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.comfort.high_contrast = !this.comfort.high_contrast;
                        this.save_comfort();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(format!("File name text: {} px", self.font_size)),
                    )
                    .child(
                        theme_button("text-smaller", ButtonLook::Secondary, theme)
                            .child("A−")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.font_size = (this.font_size - 1.).max(11.);
                                this.save_config();
                                cx.notify();
                            })),
                    )
                    .child(
                        theme_button("text-larger", ButtonLook::Secondary, theme)
                            .child("A+")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.font_size = (this.font_size + 1.).min(24.);
                                this.save_config();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                theme_button("custom-shortcuts", ButtonLook::Secondary, theme)
                    .child("Keyboard Shortcuts…")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_settings_modal = false;
                        this.comfort.panel = Some(Panel::Shortcuts);
                        this.comfort.query.clear();
                        this.comfort.error = None;
                        cx.notify();
                    })),
            )
    }
    pub(super) fn render_comfort(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let panel = self.comfort.panel.as_ref()?;
        let title = match panel {
            Panel::Apps(_) => "Open With",
            Panel::Disk => "Disk Usage",
            Panel::Shortcuts => "Keyboard Shortcuts",
        };
        let mut body = div()
            .id("comfort-body")
            .max_h(px((self.window_size.1 as f32 - 230.).max(100.)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        match panel {
            Panel::Apps(path) => {
                body = body
                    .child(
                        div().text_size(px(13.)).text_color(theme.text_muted).child(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                        ),
                    )
                    .child(
                        div()
                            .p_2()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(theme.search_border)
                            .bg(theme.search_fill)
                            .child(if self.comfort.query.is_empty() {
                                "Type to filter apps…".into()
                            } else {
                                format!("{}|", self.comfort.query)
                            }),
                    );
                if self.comfort.loading {
                    body = body.child("Loading…");
                }
                let apps = self
                    .comfort
                    .apps
                    .iter()
                    .filter(|a| {
                        a.name
                            .to_lowercase()
                            .contains(&self.comfort.query.to_lowercase())
                    })
                    .collect::<Vec<_>>();
                if apps.is_empty() && !self.comfort.loading {
                    body =
                        body.child("No matching installed applications. Try the desktop chooser.");
                }
                for (index, app) in apps.into_iter().enumerate() {
                    body = body.child(
                        theme_button(("choose-app", index), ButtonLook::Ghost, theme)
                            .justify_start()
                            .bg(if index == self.comfort.selected_app {
                                theme.selection
                            } else {
                                gpui::transparent_black()
                            })
                            .child(app.name.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.comfort.selected_app = index;
                                cx.notify();
                            })),
                    );
                }
                body = body.child(
                    theme_button("remember-app", ButtonLook::Ghost, theme)
                        .justify_start()
                        .child(format!(
                            "{} Always use for {}",
                            if self.comfort.remember { "☑" } else { "☐" },
                            self.comfort.mime
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.comfort.remember = !this.comfort.remember;
                            cx.notify();
                        })),
                );
            }
            Panel::Shortcuts => {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child("Choose a command, then press its new shortcut. Escape closes."),
                );
                body = body.child(
                    div()
                        .p_2()
                        .rounded(px(6.))
                        .bg(theme.search_fill)
                        .border_1()
                        .border_color(theme.search_border)
                        .child(if self.comfort.query.is_empty() {
                            "Type to filter commands…".into()
                        } else {
                            format!("{}|", self.comfort.query)
                        }),
                );
                for (index, (name, default)) in
                    SHORTCUTS.iter().enumerate().filter(|(_, (name, _))| {
                        name.to_lowercase()
                            .contains(&self.comfort.query.to_lowercase())
                    })
                {
                    let name = name.to_string();
                    let target = name.clone();
                    let value = self
                        .comfort
                        .shortcuts
                        .get(&name)
                        .map(String::as_str)
                        .unwrap_or(default);
                    body = body.child(
                        theme_button(("shortcut", index), ButtonLook::Ghost, theme)
                            .justify_between()
                            .child(name.clone())
                            .child(if self.comfort.capture.as_ref() == Some(&name) {
                                "Press shortcut…".into()
                            } else {
                                value.to_owned()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.comfort.capture = Some(target.clone());
                                this.comfort.error = None;
                                cx.notify();
                            })),
                    );
                }
                body = body.child(
                    theme_button("reset-shortcuts", ButtonLook::Secondary, theme)
                        .child("Restore Defaults")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.comfort.shortcuts.clear();
                            this.comfort.capture = None;
                            this.comfort.error = None;
                            this.save_comfort();
                            cx.notify();
                        })),
                );
            }
            Panel::Disk => {
                let mut entries = self
                    .entries
                    .iter()
                    .filter(|e| !e.is_symlink)
                    .collect::<Vec<_>>();
                let size = |e: &FileEntry| {
                    if e.is_directory {
                        self.folder_sizes.get(&e.path).copied().flatten()
                    } else {
                        Some(e.size)
                    }
                };
                entries.sort_by_key(|e| std::cmp::Reverse(size(e).unwrap_or(0)));
                let total = entries
                    .iter()
                    .filter_map(|e| size(e))
                    .fold(0u64, u64::saturating_add);
                let pending = entries
                    .iter()
                    .filter(|e| e.is_directory && !self.folder_sizes.contains_key(&e.path))
                    .count();
                body = body.child(div().text_size(px(13.)).text_color(theme.text_muted).child(
                    format!(
                        "{} counted; {} folders pending",
                        crate::utils::format_size(total),
                        pending
                    ),
                ));
                if self.sizes_cancel.load(Ordering::Relaxed) {
                    body = body.child("Scan stopped. Counted sizes are kept.");
                }
                // shortcut: show the largest 100 entries; use a virtual list for a full large-folder breakdown.
                if entries.len() > 100 {
                    body = body.child("Showing the 100 largest entries");
                }
                for (index, entry) in entries.iter().take(100).enumerate() {
                    let value = size(entry);
                    let width = value.unwrap_or(0) as f64 / total.max(1) as f64 * 100.;
                    body = body.child(
                        div()
                            .id(("disk-row", index))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .py_1()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(entry.name.clone()),
                                    )
                                    .child(value.map(crate::utils::format_size).unwrap_or_else(
                                        || {
                                            if self.folder_sizes.contains_key(&entry.path) {
                                                "Unavailable".into()
                                            } else {
                                                "Not counted".into()
                                            }
                                        },
                                    )),
                            )
                            .child(
                                div().h(px(5.)).rounded_full().bg(theme.button_fill).child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(width as f32 / 100.))
                                        .rounded_full()
                                        .bg(theme.text_muted),
                                ),
                            ),
                    );
                }
                body = body
                    .child(
                        theme_button("scan-space", ButtonLook::Secondary, theme)
                            .child("Scan Again")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.folder_sizes.clear();
                                this.calculate_sizes(cx);
                            })),
                    )
                    .when(
                        pending > 0 && !self.sizes_cancel.load(Ordering::Relaxed),
                        |body| {
                            body.child(
                                theme_button("cancel-space", ButtonLook::Ghost, theme)
                                    .child("Stop Scan")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sizes_cancel.store(true, Ordering::Relaxed);
                                        cx.notify();
                                    })),
                            )
                        },
                    );
            }
        }
        if let Some(error) = &self.comfort.error {
            body = body.child(div().text_color(theme.text_primary).child(error.clone()));
        }
        let mut footer = div().flex().justify_end().gap_2();
        if let Panel::Apps(path) = panel {
            let path = path.clone();
            footer = footer
                .child(
                    theme_button("system-app-chooser", ButtonLook::Secondary, theme)
                        .child("Desktop Chooser…")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let path = path.clone();
                            this.comfort.panel = None;
                            let job = cx.background_executor().spawn(async move {
                                crate::filesystem::operations::open_file_with(&path).await
                            });
                            cx.spawn_in(window, async move |_, cx| {
                                if let Err(e) = job.await {
                                    let _ = cx
                                        .prompt(
                                            gpui::PromptLevel::Warning,
                                            "Could not open chooser",
                                            Some(&e),
                                            &["Close"],
                                        )
                                        .await;
                                }
                            })
                            .detach();
                            cx.notify();
                        })),
                )
                .child(
                    theme_button("open-chosen-app", ButtonLook::Primary, theme)
                        .child("Open")
                        .on_click(cx.listener(|this, _, _, cx| this.launch_app(cx))),
                );
        }
        footer = footer.child(
            theme_button("close-comfort", ButtonLook::Secondary, theme)
                .child("Close")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.comfort.panel = None;
                    this.comfort.capture = None;
                    cx.notify();
                })),
        );
        Some(
            div()
                .id("comfort-backdrop")
                .track_focus(self.comfort.panel_focus.as_ref().unwrap())
                .tab_group()
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x00000066))
                .p_4()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(640.))
                        .max_w_full()
                        .max_h_full()
                        .p_4()
                        .rounded(px(14.))
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .text_color(theme.text_primary)
                        .text_size(px(13.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().text_size(px(16.)).child(title))
                        .child(body)
                        .child(footer),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_conflicts_and_text_keys_are_rejected() {
        let initial = BTreeMap::new();
        assert!(bind(&initial, "Search", "ctrl-c").is_err());
        assert!(bind(&initial, "Search", "q").is_err());
        assert!(bind(&initial, "Search", "escape").is_err());
        assert_eq!(
            bind(&initial, "Search", "ctrl-shift-f").unwrap()["Search"],
            "ctrl-shift-f"
        );
    }
}

impl MainWindow {
    pub(super) fn load_folder_view(&mut self) {
        if let Some(view) = crate::config::Config::load()
            .folder_views
            .get(&self.current_path)
        {
            self.view_mode = if view.view == "list" {
                ViewMode::List
            } else {
                ViewMode::Grid
            };
            self.sort_by = match view.sort.as_str() {
                "size" => SortBy::Size,
                "modified" => SortBy::Modified,
                "type" => SortBy::Type,
                _ => SortBy::Name,
            };
            self.sort_reversed = view.reversed;
            self.sort_folders_first = view.folders_first;
            if view.zoom.is_finite() {
                self.zoom = view.zoom.clamp(60., 300.);
            }
        }
    }
}
