//! Explicit, on-demand productivity controls.
use super::*;
use crate::filesystem::productivity as backend;
#[derive(Clone, Copy, PartialEq)]
pub(super) enum PowerKind {
    NewFile,
    Content,
    Git,
    Workspaces,
    Actions,
    Folder,
    History,
}
#[derive(Clone)]
struct Row {
    label: String,
    detail: String,
    path: PathBuf,
}
pub(super) struct PowerPanel {
    kind: PowerKind,
    fields: Vec<String>,
    field: usize,
    all: bool,
    rows: Vec<Row>,
    message: String,
    busy: bool,
    cancel: Arc<AtomicBool>,
    scroll: UniformListScrollHandle,
}
impl Drop for PowerPanel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl PowerKind {
    fn labels(self) -> &'static [&'static str] {
        match self {
            Self::NewFile => &["File name", "Template file (optional)"],
            Self::Content => &["Find text (case sensitive)", "Search folder"],
            Self::Git => &["Repository folder"],
            Self::Workspaces => &["Workspace name"],
            Self::Actions => &["Action name", "Executable", "Arguments as a JSON array"],
            Self::Folder => &[
                "Folder",
                "Color: six hexadecimal digits; blank resets",
                "Icon: folder-01, code, book, image, archive or audio",
            ],
            Self::History => &[],
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::NewFile => "New File",
            Self::Content => "Search File Contents",
            Self::Git => "Git Status",
            Self::Workspaces => "Workspaces",
            Self::Actions => "Custom Actions",
            Self::Folder => "Folder Appearance",
            Self::History => "Operation History",
        }
    }
    fn action(self) -> &'static str {
        match self {
            Self::NewFile => "Create File",
            Self::Content => "Search",
            Self::Git => "Refresh Status",
            Self::Workspaces => "Save Workspace",
            Self::Actions => "Save Action",
            Self::Folder => "Apply",
            Self::History => "Refresh",
        }
    }
}
impl MainWindow {
    pub(super) fn save_productivity(&self) {
        let prefs = self.productivity.clone();
        crate::config::Config::update(|cfg| {
            cfg.productivity = prefs;
        });
    }
    pub(super) fn open_power(&mut self, kind: PowerKind, cx: &mut Context<Self>) {
        self.show_browser_tools = false;
        self.show_more_menu = false;
        self.context_menu = None;
        self.show_settings_modal = false;
        self.inspection = None;
        self.comfort.panel = None;
        let fields = match kind {
            PowerKind::NewFile => vec!["Untitled.txt".into(), String::new()],
            PowerKind::Content => vec![
                String::new(),
                self.current_path.to_string_lossy().into_owned(),
            ],
            PowerKind::Git => vec![self.current_path.to_string_lossy().into_owned()],
            PowerKind::Workspaces => vec![String::new()],
            PowerKind::Actions => vec![String::new(), String::new(), "[\"{files}\"]".into()],
            PowerKind::Folder => vec![
                self.selected_paths()
                    .into_iter()
                    .find(|p| p.is_dir())
                    .unwrap_or_else(|| self.current_path.clone())
                    .to_string_lossy()
                    .into_owned(),
                String::new(),
                "folder-01".into(),
            ],
            PowerKind::History => vec![],
        };
        self.power = Some(PowerPanel {
            kind,
            fields,
            field: 0,
            all: true,
            rows: vec![],
            message: String::new(),
            busy: false,
            cancel: Arc::new(AtomicBool::new(false)),
            scroll: UniformListScrollHandle::new(),
        });
        self.power_rows_refresh();
        cx.notify();
    }
    pub(super) fn power_rows_refresh(&mut self) {
        let Some(p) = &mut self.power else {
            return;
        };
        p.rows = match p.kind {
            PowerKind::NewFile => backend::templates()
                .into_iter()
                .map(|path| Row {
                    label: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    detail: "Use template".into(),
                    path,
                })
                .collect(),
            PowerKind::Workspaces => self
                .productivity
                .workspaces
                .iter()
                .map(|(name, w)| Row {
                    label: name.clone(),
                    detail: format!("{} tabs — click to restore", w.tabs.len()),
                    path: PathBuf::new(),
                })
                .collect(),
            PowerKind::Actions => self
                .productivity
                .actions
                .iter()
                .map(|(name, a)| Row {
                    label: name.clone(),
                    detail: format!("{} — click to edit", a.program),
                    path: PathBuf::new(),
                })
                .collect(),
            PowerKind::History => self
                .activity
                .iter()
                .rev()
                .map(|text| Row {
                    label: text.clone(),
                    detail: String::new(),
                    path: PathBuf::new(),
                })
                .collect(),
            _ => return,
        };
    }
    fn power_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.power {
            p.message = error.into();
        }
        cx.notify();
    }
    pub(super) fn run_power(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.power else {
            return;
        };
        if panel.busy {
            panel.cancel.store(true, Ordering::Relaxed);
            panel.message = "Cancelling…".into();
            cx.notify();
            return;
        }
        let kind = panel.kind;
        let f = panel.fields.clone();
        let root = self.current_path.clone();
        if kind == PowerKind::Workspaces {
            let name = f[0].trim();
            if name.is_empty() || name.len() > 64 {
                self.power_error("Use a workspace name of 1–64 characters", cx);
                return;
            }
            if self.productivity.workspaces.contains_key(name) {
                self.power_error(
                    "That workspace exists. Remove it before saving a replacement.",
                    cx,
                );
                return;
            }
            if self.productivity.workspaces.len() >= 64 {
                self.power_error("Limit: 64 saved workspaces", cx);
                return;
            }
            self.save_config();
            let mut cfg = crate::config::Config::load();
            self.write_session(&mut cfg);
            if cfg.session_tabs.len() > 64 {
                self.power_error("Limit: 64 tabs per workspace", cx);
                return;
            }
            let paths = cfg
                .session_tabs
                .iter()
                .map(|t| t.path.clone())
                .chain(cfg.split_path.iter().cloned())
                .collect::<std::collections::BTreeSet<_>>();
            cfg.folder_views.retain(|path, _| paths.contains(path));
            self.productivity.workspaces.insert(
                name.into(),
                backend::Workspace {
                    tabs: cfg.session_tabs,
                    active: cfg.active_tab,
                    split: cfg.split_path,
                    right: cfg.active_on_right,
                    views: cfg.folder_views,
                },
            );
            self.save_productivity();
            self.power_rows_refresh();
            self.power_error("Workspace saved", cx);
            return;
        }
        if kind == PowerKind::Actions {
            let args = match serde_json::from_str::<Vec<String>>(&f[2]) {
                Ok(v) if v.len() <= 128 => v,
                _ => {
                    self.power_error("Arguments must be a JSON array of at most 128 strings", cx);
                    return;
                }
            };
            if f[0].trim().is_empty() || f[0].len() > 64 || f[1].trim().is_empty() {
                self.power_error("Enter an action name and executable", cx);
                return;
            }
            if self.productivity.actions.len() >= 64
                && !self.productivity.actions.contains_key(f[0].trim())
            {
                self.power_error("Limit: 64 saved actions", cx);
                return;
            }
            self.productivity.actions.insert(
                f[0].trim().into(),
                backend::Action {
                    program: f[1].clone(),
                    args,
                },
            );
            self.save_productivity();
            self.power_rows_refresh();
            self.power_error(
                "Action saved. Run Saved Action executes it for the current selection.",
                cx,
            );
            return;
        }
        if kind == PowerKind::Folder {
            let path = PathBuf::from(&f[0]);
            if !path.is_dir() {
                self.power_error("Choose an existing folder", cx);
                return;
            }
            if f[1].trim().is_empty() {
                self.productivity.folders.remove(&path);
            } else {
                if f[1].len() != 6
                    || !f[1].bytes().all(|b| b.is_ascii_hexdigit())
                    || !["folder-01", "code", "book", "image", "archive", "audio"]
                        .contains(&f[2].as_str())
                {
                    self.power_error(
                        "Choose a six-digit hex color and one of the listed icons",
                        cx,
                    );
                    return;
                }
                self.productivity.folders.insert(
                    path,
                    backend::FolderStyle {
                        color: f[1].clone(),
                        icon: f[2].clone(),
                    },
                );
            }
            self.save_productivity();
            self.power_error("Folder appearance saved", cx);
            return;
        }
        if kind == PowerKind::History {
            self.power_rows_refresh();
            cx.notify();
            return;
        }
        let p = self.power.as_mut().unwrap();
        p.cancel = Arc::new(AtomicBool::new(false));
        p.busy = true;
        p.message = "Working…".into();
        p.rows.clear();
        let cancel = p.cancel.clone();
        let token = cancel.clone();
        let job = cx.background_executor().spawn(async move {
            match kind {
                PowerKind::NewFile => backend::create(
                    &root,
                    &f[0],
                    if f[1].trim().is_empty() {
                        None
                    } else {
                        Some(Path::new(&f[1]))
                    },
                )
                .map(|path| {
                    (
                        vec![Row {
                            label: format!("Created {}", path.display()),
                            detail: String::new(),
                            path,
                        }],
                        None,
                        0,
                    )
                }),
                PowerKind::Content => {
                    backend::search(Path::new(&f[1]), &f[0], &cancel).map(|(hits, skipped)| {
                        (
                            hits.into_iter()
                                .map(|h| Row {
                                    label: format!("{}:{}", h.path.display(), h.line),
                                    detail: h.text,
                                    path: h.path,
                                })
                                .collect(),
                            None,
                            skipped,
                        )
                    })
                }
                PowerKind::Git => backend::git_status(Path::new(&f[0]), &cancel).map(|map| {
                    let rows = map
                        .iter()
                        .map(|(path, status)| Row {
                            label: path.to_string_lossy().into_owned(),
                            detail: status.clone(),
                            path: path.clone(),
                        })
                        .collect();
                    (rows, Some(map), 0)
                }),
                _ => unreachable!(),
            }
        });
        cx.spawn(async move|view,cx|{let result=job.await;let _=view.update(cx,|this,cx|{
   let Some(p)=this.power.as_mut().filter(|p|Arc::ptr_eq(&p.cancel,&token))else{return;};p.busy=false;
   match result{Ok((rows,badges,skipped))=>{p.message=if kind==PowerKind::Content{format!("{} results; {skipped} skipped or unreadable. Limit: 1,000 matches.",rows.len())}else{if kind==PowerKind::NewFile{"File created".into()}else{format!("{} results",rows.len())}};p.rows=rows;if let Some(badges)=badges{this.git_badges=badges;}if kind==PowerKind::NewFile{this.redo_stack.clear();this.activity.push("Created file".into());this.refresh(cx);}},Err(e)=>p.message=e}cx.notify();
  });}).detach();
        cx.notify();
    }
    fn choose_power_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(p) = &self.power else {
            return;
        };
        let Some(row) = p.rows.get(index).cloned() else {
            return;
        };
        let kind = p.kind;
        match kind {
            PowerKind::NewFile => {
                if row.detail != "Use template" {
                    self.power = None;
                    self.navigate_to(row.path.parent().unwrap_or(&row.path).to_owned(), cx);
                    return;
                }
                let p = self.power.as_mut().unwrap();
                p.fields[1] = row.path.to_string_lossy().into_owned();
                p.fields[0] = row
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
            }
            PowerKind::Workspaces => {
                let Some(w) = self.productivity.workspaces.get(&row.label).cloned() else {
                    return;
                };
                if w.tabs.is_empty()
                    || w.tabs.iter().any(|t| !t.path.is_dir())
                    || w.split.as_ref().is_some_and(|p| !p.is_dir())
                {
                    self.power_error(
                        "A saved folder is unavailable; workspace was not changed",
                        cx,
                    );
                    return;
                }
                if self.operation.as_ref().is_some_and(|o| o.busy) {
                    self.power_error("Wait for the current operation to finish", cx);
                    return;
                }
                self.save_config();
                let mut cfg = crate::config::Config::load();
                cfg.session_tabs = w.tabs;
                cfg.active_tab = w.active;
                cfg.split_path = w.split;
                cfg.active_on_right = w.right;
                cfg.folder_views.extend(w.views);
                cfg.save();
                if let Some(tab) = cfg.session_tabs.get(cfg.active_tab) {
                    self.current_path = tab.path.clone();
                }
                if let Some(p) = &mut self.power {
                    p.fields[0] = row.label.clone();
                }
                self.other_pane = None;
                self.restore_session(&cfg, cx);
                self.save_session();
                self.power_error("Workspace restored", cx);
            }
            PowerKind::Actions => {
                if let Some(a) = self.productivity.actions.get(&row.label) {
                    let p = self.power.as_mut().unwrap();
                    p.fields = vec![
                        row.label,
                        a.program.clone(),
                        serde_json::to_string(&a.args).unwrap(),
                    ];
                    p.all = true;
                }
            }
            PowerKind::Content | PowerKind::Git => {
                self.power = None;
                self.navigate_to(row.path.parent().unwrap_or(&row.path).to_owned(), cx);
            }
            _ => {}
        }
        cx.notify();
    }
    pub(super) fn power_keys(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.power else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.power = None;
            cx.notify();
            return true;
        }
        if p.busy {
            return true;
        }
        if key == "enter" {
            self.run_power(cx);
            return true;
        }
        if key == "tab" {
            if !p.fields.is_empty() {
                p.field = (p.field + 1) % p.fields.len();
                p.all = true;
            }
            cx.notify();
            return true;
        }
        if event.keystroke.modifiers.control && key == "a" {
            p.all = true;
            return true;
        }
        let text = if event.keystroke.modifiers.control && key == "v" {
            cx.read_from_clipboard().and_then(|c| c.text())
        } else if !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt {
            event.keystroke.key_char.clone()
        } else {
            None
        };
        if let Some(field) = p.fields.get_mut(p.field) {
            if key == "backspace" {
                if std::mem::take(&mut p.all) {
                    field.clear();
                } else {
                    field.pop();
                }
            } else if let Some(text) = text {
                if std::mem::take(&mut p.all) {
                    field.clear();
                }
                field.push_str(&text);
            }
        }
        cx.notify();
        true
    }
    fn power_result_rows(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(p) = &self.power else {
            return vec![];
        };
        let theme = self.active_theme;
        let history = p.kind == PowerKind::History;
        range
            .filter_map(|i| p.rows.get(i).cloned().map(|r| (i, r)))
            .map(|(i, row)| {
                if history {
                    return div()
                        .h(px(48.))
                        .px_2()
                        .flex()
                        .items_center()
                        .text_size(px(13.))
                        .text_color(theme.text_primary)
                        .child(row.label)
                        .into_any_element();
                }
                theme_button(("power-result", i), ButtonLook::Ghost, &theme)
                    .w_full()
                    .h(px(48.))
                    .rounded(px(6.))
                    .justify_start()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(theme.text_primary)
                                    .child(row.label),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child(row.detail),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_power_row(i, cx)))
                    .into_any_element()
            })
            .collect()
    }
    pub(super) fn render_power(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let p = self.power.as_ref()?;
        let mut content = div()
            .id("power-form")
            .max_h(px((self.window_size.1 as f32 - 190.).max(100.)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3();
        for (index, label) in p.kind.labels().iter().enumerate() {
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .child(*label),
                    )
                    .child(
                        div()
                            .id(("power-field", index))
                            .focusable()
                            .tab_stop(true)
                            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                                if event.keystroke.key != "tab" {
                                    if let Some(p) = &mut this.power {
                                        if p.field != index {
                                            p.field = index;
                                            p.all = false;
                                        }
                                    }
                                    this.power_keys(event, cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .role(Role::TextInput)
                            .aria_label(*label)
                            .cursor_text()
                            .p_2()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if p.field == index {
                                theme.accent
                            } else {
                                theme.search_border
                            })
                            .bg(theme.search_fill)
                            .child(div().truncate().child(if p.fields[index].is_empty() {
                                " ".into()
                            } else {
                                p.fields[index].clone()
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(p) = &mut this.power {
                                    p.field = index;
                                    p.all = true;
                                }
                                this.comfort.panel_focus.as_ref().unwrap().focus(window, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        if p.kind == PowerKind::NewFile {
            content = content.child(
                div().flex().gap_2().children(
                    [
                        ("Plain Text", "Untitled.txt"),
                        ("Markdown", "Untitled.md"),
                        ("Shell Script", "script.sh"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (label, name))| {
                        theme_button(("new-file-preset", i), ButtonLook::Ghost, theme)
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(p) = &mut this.power {
                                    p.fields[0] = name.into();
                                    p.fields[1].clear();
                                }
                                cx.notify();
                            }))
                    }),
                ),
            );
        }
        if p.kind == PowerKind::Folder {
            content = content.child(
                div().flex().gap_2().children(
                    ["0a84ff", "30d158", "ff9f0a", "ff453a", "bf5af2"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, color)| {
                            theme_button(("folder-color", i), ButtonLook::Ghost, theme)
                                .aria_label(format!("Use color {color}"))
                                .child(
                                    div()
                                        .size(px(18.))
                                        .rounded_full()
                                        .bg(gpui::rgb(u32::from_str_radix(color, 16).unwrap())),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(p) = &mut this.power {
                                        p.fields[1] = color.into();
                                    }
                                    cx.notify();
                                }))
                        }),
                ),
            );
        }
        let hint = match p.kind {
            PowerKind::Content => {
                "Text files up to 4 MiB; 50,000 entries; 1,000 matches. Links and .git folders are skipped."
            }
            PowerKind::Actions => {
                "Run Saved Action uses the saved executable. {files} inserts selected paths; {folder} inserts the current folder. Arguments are passed without a shell."
            }
            PowerKind::History => {
                "Session history only. Redo supports ordinary moves and renames; Trash restores and overwritten targets cannot be replayed."
            }
            PowerKind::Workspaces => {
                "Select a saved workspace to restore its tabs, split view and folder preferences."
            }
            PowerKind::Git => {
                "Status is a snapshot. Refresh to rescan; Clear Badges hides it. Git must be installed."
            }
            PowerKind::NewFile => {
                "Create an empty file or choose a regular template up to 16 MiB. Existing files are never overwritten."
            }
            _ => "",
        };
        if !hint.is_empty() {
            content = content.child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.text_muted)
                    .child(hint),
            );
        }
        if !p.message.is_empty() {
            content = content.child(div().child(p.message.clone()));
        }
        if !p.rows.is_empty() {
            content = content.child(
                uniform_list(
                    "power-results",
                    p.rows.len(),
                    cx.processor(Self::power_result_rows),
                )
                .track_scroll(&p.scroll)
                .h(px((p.rows.len() as f32 * 48.).min(240.)))
                .w_full(),
            );
        }
        let mut footer = div().flex().flex_wrap().justify_end().gap_2();
        if p.kind == PowerKind::Git {
            footer = footer.child(
                theme_button("clear-git-badges", ButtonLook::Ghost, theme)
                    .child("Clear Badges")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.git_badges.clear();
                        this.power_error("Git badges cleared", cx);
                    })),
            );
        }

        if matches!(p.kind, PowerKind::Workspaces | PowerKind::Actions) {
            footer = footer.child(
                theme_button("power-remove", ButtonLook::Ghost, theme)
                    .child(if p.kind == PowerKind::Actions {
                        "Remove Action"
                    } else {
                        "Remove Workspace"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(p) = &this.power {
                            let name = p.fields[0].trim().to_owned();
                            if p.kind == PowerKind::Actions {
                                this.productivity.actions.remove(&name);
                            } else {
                                this.productivity.workspaces.remove(&name);
                            }
                        }
                        this.save_productivity();
                        this.power_rows_refresh();
                        cx.notify();
                    })),
            );
        }
        if p.kind == PowerKind::History {
            footer = footer
                .child(
                    theme_button("history-undo", ButtonLook::Secondary, theme)
                        .child("Undo")
                        .on_click(cx.listener(|this, _, window, cx| this.undo_last(window, cx))),
                )
                .child(
                    theme_button("history-redo", ButtonLook::Secondary, theme)
                        .child("Redo")
                        .on_click(cx.listener(|this, _, window, cx| this.redo_last(window, cx))),
                );
        }
        if p.kind == PowerKind::Actions {
            footer = footer.child(
                theme_button("power-run-action", ButtonLook::Secondary, theme)
                    .child("Run Saved Action")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let Some(p) = &mut this.power else {
                            return;
                        };
                        if p.busy {
                            return;
                        }
                        let Some(action) =
                            this.productivity.actions.get(p.fields[0].trim()).cloned()
                        else {
                            this.power_error("Save or choose an action first", cx);
                            return;
                        };
                        let files = this.selected_paths();
                        let root = this.current_path.clone();
                        this.power.as_mut().unwrap().cancel = Arc::new(AtomicBool::new(false));
                        let cancel = this.power.as_ref().unwrap().cancel.clone();
                        let token = cancel.clone();
                        this.power.as_mut().unwrap().busy = true;
                        let job = cx.background_executor().spawn(async move {
                            backend::run_action(&action, &files, &root, &cancel)
                        });
                        cx.spawn(async move |view, cx| {
                            let result = job.await;
                            let _ = view.update(cx, |this, cx| {
                                if let Some(p) = this
                                    .power
                                    .as_mut()
                                    .filter(|p| Arc::ptr_eq(&p.cancel, &token))
                                {
                                    p.busy = false;
                                    p.message = result
                                        .map(|_| "Action complete".into())
                                        .unwrap_or_else(|e| e);
                                }
                                this.refresh(cx);
                                cx.notify();
                            });
                        })
                        .detach();
                        cx.notify();
                    })),
            );
        }
        footer = footer
            .child(
                theme_button("power-submit", ButtonLook::Primary, theme)
                    .child(if p.busy { "Cancel" } else { p.kind.action() })
                    .on_click(cx.listener(|this, _, _, cx| this.run_power(cx))),
            )
            .child(
                theme_button("power-close", ButtonLook::Secondary, theme)
                    .child("Close")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.power = None;
                        cx.notify();
                    })),
            );
        Some(
            div()
                .id("power-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .track_focus(self.comfort.panel_focus.as_ref().unwrap())
                .bg(gpui::rgba(0x00000066))
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    div()
                        .w(px(720.))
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
                        .child(div().text_size(px(16.)).child(p.kind.title()))
                        .child(content)
                        .child(footer),
                ),
        )
    }
    pub(super) const FOLDER_COLORS: [(&'static str, u32, &'static str); 6] = [
        ("blue", 0x0a84ff, "folder-blue.png"),
        ("red", 0xff453a, "folder-red.png"),
        ("orange", 0xff9f0a, "folder-orange.png"),
        ("yellow", 0xffd60a, "folder-yellow.png"),
        ("lime", 0x84cc16, "folder-lime.png"),
        ("green", 0x30d158, "folder-green.png"),
    ];

    pub(super) fn folder_icon_asset(&self, path: &Path) -> &'static str {
        if let Some(style) = self.productivity.folders.get(path)
            && let Some((_, _, asset)) = Self::FOLDER_COLORS
                .iter()
                .find(|(name, _, _)| name.eq_ignore_ascii_case(&style.color))
        {
            return asset;
        }
        "folder-blue.png"
    }

    pub(super) fn set_folder_color(
        &mut self,
        path: PathBuf,
        color: &'static str,
        cx: &mut Context<Self>,
    ) {
        if color == "blue" {
            self.productivity.folders.remove(&path);
        } else {
            self.productivity.folders.insert(
                path,
                backend::FolderStyle {
                    color: color.to_string(),
                    icon: "folder-01".to_string(),
                },
            );
        }
        self.save_productivity();
        cx.notify();
    }

    pub(super) fn folder_visual(&self, entry: &FileEntry, size: f32) -> Option<AnyElement> {
        if !entry.is_directory {
            return None;
        }
        if let Some(style) = self.productivity.folders.get(&entry.path) {
            if let Some((_, _, asset)) = Self::FOLDER_COLORS
                .iter()
                .find(|(name, _, _)| name.eq_ignore_ascii_case(&style.color))
            {
                return Some(img(*asset).size(px(size)).into_any_element());
            }
            if let Ok(color) = u32::from_str_radix(&style.color, 16) {
                let glyph = match style.icon.as_str() {
                    "code" => "code",
                    "book" => "book",
                    "image" => "image",
                    "archive" => "archive",
                    "audio" => "audio",
                    _ => "folder-01",
                };
                return Some(
                    icon(glyph, size)
                        .text_color(gpui::rgb(color))
                        .into_any_element(),
                );
            }
        }
        Some(img("folder-blue.png").size(px(size)).into_any_element())
    }
    pub(super) fn git_badge(&self, path: &Path) -> Option<AnyElement> {
        let status = self.git_badges.get(path)?;
        Some(
            div()
                .px_1()
                .text_size(px(11.))
                .text_color(self.active_theme.accent)
                .child(status.clone())
                .into_any_element(),
        )
    }
}

impl MainWindow {
    pub(super) fn request_completions(&mut self, cx: &mut Context<Self>) {
        if !self.path_editing || self.rename_target.is_some() {
            self.completions.clear();
            return;
        }
        self.completions.clear();
        let query = self.path_input_text.clone();
        let hidden = self.show_hidden;
        let input = query.clone();
        let job = cx
            .background_executor()
            .spawn(async move { backend::complete(&input, hidden) });
        cx.spawn(async move |view, cx| {
            let paths = job.await;
            let _ = view.update(cx, |this, cx| {
                if this.path_editing && this.path_input_text == query {
                    this.completions = paths;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn render_completions(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        if !self.path_editing || self.rename_target.is_some() || self.completions.is_empty() {
            return None;
        }
        let bounds = self.location_bounds?;
        Some(
            div()
                .id("path-completions")
                .absolute()
                .occlude()
                .left(px(f32::from(bounds.left())
                    .min((self.window_size.0 as f32 - 232.).max(8.))
                    .max(8.)))
                .top(bounds.bottom() + px(10.))
                .w(bounds
                    .size
                    .width
                    .max(px(220.))
                    .min(px((self.window_size.0 as f32 - 16.).max(100.))))
                .max_w_full()
                .max_h(px((self.window_size.1 as f32
                    - f32::from(bounds.bottom())
                    - 22.)
                    .max(32.)))
                .overflow_y_scroll()
                .p_1()
                .rounded(px(10.))
                .bg(Hsla {
                    a: 1.,
                    ..theme.card
                })
                .border_1()
                .border_color(theme.surface_border)
                .shadow(theme::popover_shadows(theme))
                .children(self.completions.iter().enumerate().map(|(i, path)| {
                    let target = path.clone();
                    theme_button(("complete-path", i), ButtonLook::Ghost, theme)
                        .w_full()
                        .h(px(32.))
                        .rounded(px(5.))
                        .justify_start()
                        .child(icon("folder-01", 14.).text_color(theme.text_muted))
                        .child(div().truncate().child(path.to_string_lossy().into_owned()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.path_input_text = format!("{}/", target.display());
                            this.path_select_all = false;
                            this.focus_handle.focus(window, cx);
                            this.request_completions(cx);
                            cx.notify();
                        }))
                })),
        )
    }
}
