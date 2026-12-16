//! Additional browser tools using the same selection, transfer, and dialog controls.
use super::*;
use crate::{
    config::{SavedSearch, SessionTab},
    filesystem::tools,
};
use std::time::Duration;

pub(super) struct OtherPane {
    pub path: PathBuf,
    pub entries: Vec<FileEntry>,
    pub scroll: UniformListScrollHandle,
    pub error: Option<String>,
}

pub(super) enum ToolKind {
    Rename,
    Search,
    Duplicates,
}

pub(super) struct ToolDialog {
    pub kind: ToolKind,
    pub fields: Vec<String>,
    pub focused: usize,
    pub paths: Vec<PathBuf>,
    pub error: Option<String>,
}

pub(super) struct DuplicateState {
    pub groups: Vec<Vec<PathBuf>>,
    pub selected: BTreeSet<PathBuf>,
    pub cancel: Arc<AtomicBool>,
    pub running: bool,
    pub message: String,
}

impl Drop for DuplicateState {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone)]
struct PinDrag(PathBuf);

impl Render for PinDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(8.))
            .bg(gpui::rgb(0x292b37))
            .text_color(gpui::white())
            .child(
                self.0
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )
    }
}

impl MainWindow {
    pub(super) fn save_session(&self) {
        let mut config = crate::config::Config::load();
        self.write_session(&mut config);
        config.save();
    }

    pub(super) fn write_session(&self, config: &mut crate::config::Config) {
        config.session_tabs = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let (path, scroll) = if index == self.active_tab {
                    (&self.current_path, &self.scroll_handle)
                } else {
                    (&tab.path, &tab.scroll)
                };
                SessionTab {
                    path: path.clone(),
                    scroll_y: f32::from(scroll.0.borrow().base_handle.offset().y),
                }
            })
            .collect();
        config.active_tab = self.active_tab;
        config.last_directory = Some(self.current_path.clone());
        config.split_path = self.other_pane.as_ref().map(|pane| pane.path.clone());
        config.active_on_right = self.active_on_right;
        config.bookmarks = self.pinned.clone();
        config.saved_searches = self.saved_searches.clone();
    }

    pub(super) fn restore_session(&mut self, cfg: &crate::config::Config, cx: &mut Context<Self>) {
        let valid: Vec<_> = cfg
            .session_tabs
            .iter()
            .filter(|tab| tab.path.is_dir())
            .collect();
        if !valid.is_empty() {
            self.tabs = valid
                .iter()
                .map(|tab| {
                    let scroll = UniformListScrollHandle::new();
                    scroll.0.borrow().base_handle.set_offset(gpui::point(
                        px(0.),
                        px(if tab.scroll_y.is_finite() {
                            tab.scroll_y.min(0.)
                        } else {
                            0.
                        }),
                    ));
                    Tab {
                        path: tab.path.clone(),
                        history: NavigationHistory::new(tab.path.clone()),
                        selection: BTreeSet::new(),
                        scroll,
                    }
                })
                .collect();
            self.active_tab = cfg
                .session_tabs
                .get(cfg.active_tab)
                .and_then(|active| valid.iter().position(|tab| tab.path == active.path))
                .unwrap_or_else(|| cfg.active_tab.min(self.tabs.len() - 1));
            let path = self.tabs[self.active_tab].path.clone();
            self.navigate_to(path, cx);
            let scroll = self.tabs[self.active_tab].scroll.clone();
            self.pending_scroll = Some(f32::from(scroll.0.borrow().base_handle.offset().y));
            self.scroll_handle = scroll;
        }
        if let Some(path) = cfg.split_path.as_ref().filter(|path| path.is_dir()) {
            self.other_pane = Some(OtherPane {
                path: path.clone(),
                entries: Vec::new(),
                scroll: UniformListScrollHandle::new(),
                error: None,
            });
            self.active_on_right = cfg.active_on_right;
            self.refresh_other(cx);
        }
    }

    pub(super) fn schedule_session_save(&mut self, cx: &mut Context<Self>) {
        self.session_save = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = view.update(cx, |this, _| this.save_session());
        }));
    }

    pub(super) fn toggle_split(&mut self, cx: &mut Context<Self>) {
        self.show_browser_tools = false;
        if self.other_pane.is_some() {
            self.other_pane = None;
            self.active_on_right = false;
        } else {
            self.other_pane = Some(OtherPane {
                path: self.current_path.clone(),
                entries: self
                    .filtered_indices
                    .iter()
                    .map(|&i| self.entries[i].clone())
                    .collect(),
                scroll: UniformListScrollHandle::new(),
                error: None,
            });
            self.refresh_other(cx);
        }
        self.save_session();
        cx.notify();
    }

    pub(super) fn refresh_other(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = &self.other_pane else { return };
        let path = pane.path.clone();
        let check = path.clone();
        let show_hidden = self.show_hidden;
        let job = cx.background_executor().spawn(async move {
            let entries = std::fs::read_dir(&path)
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .filter_map(|e| FileEntry::from_dir_entry(&e).ok())
                .filter(|entry| show_hidden || !entry.is_hidden)
                .collect::<Vec<_>>();
            Ok::<_, String>(entries)
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(pane) = &mut this.other_pane {
                    if pane.path == check {
                        match result {
                            Ok(mut entries) => {
                                entries.sort_by(|a, b| {
                                    Self::compare_browser_entries(
                                        a,
                                        b,
                                        this.sort_by,
                                        this.sort_reversed,
                                        this.sort_folders_first,
                                        &this.folder_sizes,
                                    )
                                });
                                pane.entries = entries;
                                pane.error = None;
                            }
                            Err(e) => pane.error = Some(e),
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn activate_other(&mut self, cx: &mut Context<Self>) {
        let Some(other) = self.other_pane.take() else {
            return;
        };
        let previous = OtherPane {
            path: self.current_path.clone(),
            entries: self
                .filtered_indices
                .iter()
                .map(|&i| self.entries[i].clone())
                .collect(),
            scroll: self.scroll_handle.clone(),
            error: self.scan_error.clone(),
        };
        self.navigate_to(other.path.clone(), cx);
        if self.entries.is_empty() {
            self.entries = other.entries;
            self.sort_and_filter();
        }
        self.scroll_handle = other.scroll;
        self.other_pane = Some(previous);
        self.active_on_right = !self.active_on_right;
        self.save_session();
        cx.notify();
    }

    pub(super) fn render_other(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pane = self.other_pane.as_ref()?;
        let path = pane.path.clone();
        let target = path.clone();
        let measure = cx.weak_entity();
        let list = uniform_list(
            "split-files",
            if self.view_mode == ViewMode::Grid {
                pane.entries.len().div_ceil(self.grid_cols.max(1))
            } else {
                pane.entries.len()
            },
            cx.processor(Self::render_other_rows),
        )
        .track_scroll(&pane.scroll)
        .when(self.view_mode == ViewMode::Grid, |list| list.p_3())
        .size_full();
        Some(
            Self::folder_drop_target(div().id("split-target"), target, *theme, cx)
                .relative()
                .child(
                    gpui::canvas(
                        move |bounds, _, cx| {
                            if let Some(view) = measure.upgrade() {
                                view.update(cx, |this, _| this.other_bounds = Some(bounds));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .border_1()
                .border_color(theme.surface_border)
                .rounded(px(8.))
                .child(
                    div()
                        .px_2()
                        .h(px(34.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon_button("split-up", "arrow-up", false, true).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(pane) = &mut this.other_pane {
                                    if let Some(parent) = pane.path.parent() {
                                        pane.path = parent.into();
                                        pane.scroll = UniformListScrollHandle::new();
                                        this.refresh_other(cx);
                                        this.save_session();
                                    }
                                }
                            }),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(path.to_string_lossy().into_owned()),
                        ),
                )
                .children(pane.error.as_ref().map(|error| {
                    div()
                        .p_3()
                        .text_color(theme.text_muted)
                        .child(error.clone())
                }))
                .child(list)
                .into_any_element(),
        )
    }

    fn render_other_rows(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = self.active_theme;
        let Some(pane) = &self.other_pane else {
            return Vec::new();
        };
        let row_start = range.start;
        let grid = self.view_mode == ViewMode::Grid;
        let columns = if grid { self.grid_cols.max(1) } else { 1 };
        let first = (range.start * columns).min(pane.entries.len());
        let end = (range.end * columns).min(pane.entries.len());
        let entries = pane.entries[first..end].to_vec();
        let grid = self.view_mode == ViewMode::Grid;
        let cols = if grid { self.grid_cols.max(1) } else { 1 };
        let width = self.zoom;
        let thumb_height = (width * 0.72).clamp(40., 220.);
        let text_height = if width < 95. {
            (self.font_size * 2.).max(28.)
        } else {
            (self.font_size * 2.8).max(40.)
        };
        let height = thumb_height + text_height + 14.;
        range
            .map(|row| {
                let start = (row - row_start) * cols;
                div()
                    .h(px(if grid { height + 8. } else { theme::ROW_HEIGHT }))
                    .w_full()
                    .when(grid, |element| element.px_3().py_1())
                    .flex()
                    .gap_3()
                    .children((start..(start + cols).min(entries.len())).map(|index| {
                        let entry = &entries[index];
                        let path = entry.path.clone();
                        let folder = entry.is_directory;
                        let thumb = self.thumbnails.get_thumbnail_path(
                            &entry.path,
                            entry.content_type,
                            entry.size,
                        );
                        let preview = if let Some(path) = &thumb {
                            img(path.clone())
                                .max_w(px(if grid { width - 12. } else { 20. }))
                                .max_h(px(if grid { thumb_height } else { 20. }))
                                .object_fit(gpui::ObjectFit::Contain)
                                .into_any_element()
                        } else {
                            img(SharedString::from(format!("{}.svg", entry.icon_name)))
                                .size(px(if grid { thumb_height * 0.85 } else { 20. }))
                                .into_any_element()
                        };
                        Self::draggable_row(div().id(("split-row", index)), entry, thumb, theme, cx)
                            .rounded(px(8.))
                            .hover(|style| style.bg(theme.card_hover))
                            .cursor_pointer()
                            .when(grid, |element| {
                                element
                                    .w(px(width))
                                    .h(px(height))
                                    .p_1p5()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_between()
                            })
                            .when(!grid, |element| {
                                element.flex_1().px_3().flex().items_center().gap_2()
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .w(px(if grid { width - 12. } else { 20. }))
                                    .h(px(if grid { thumb_height } else { 20. }))
                                    .child(preview),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .max_w_full()
                                    .truncate()
                                    .text_size(px(if grid { 13. } else { theme::TEXT_BODY }))
                                    .text_color(theme.text_primary)
                                    .child(entry.name.clone()),
                            )
                            .when(grid, |element| {
                                element.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.text_muted)
                                        .child(entry.formatted_size()),
                                )
                            })
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.activate_other(cx);
                                if let Some(index) = this
                                    .filtered_indices
                                    .iter()
                                    .position(|&i| this.entries[i].path == path)
                                {
                                    this.choose(index, event.modifiers(), cx);
                                }
                                if event.click_count() >= 2 {
                                    if folder {
                                        this.navigate_to(path.clone(), cx);
                                    } else {
                                        open_path(&path);
                                    }
                                }
                            }))
                    }))
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn render_pins(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let selection = theme.selection;
        let fixed = crate::config::Config::standard_folders();
        let rows = fixed.iter().map(|path| (true, 0, path)).chain(
            self.pinned
                .iter()
                .enumerate()
                .filter(|(_, path)| !fixed.contains(path))
                .map(|(index, path)| (false, index, path)),
        );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .child("Pinned"),
                    )
                    .child(icon_button("pin-current", "add-01", false, true).on_click(
                        cx.listener(|this, _, _, cx| {
                            let path = this.current_path.clone();
                            this.pin(path, cx);
                        }),
                    )),
            )
            .children(
                rows.enumerate()
                    .map(|(row_index, (permanent, index, path))| {
                        let target = path.clone();
                        let pin = path.clone();
                        let row = div()
                            .id(("pinned", row_index))
                            .h(px(30.))
                            .px_2()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.sidebar_hover))
                            .when(!permanent, |row| {
                                row.on_drag(PinDrag(path.clone()), |value, _, _, cx| {
                                    cx.new(|_| value.clone())
                                })
                            })
                            .drag_over::<PinDrag>(move |style, _, _, _| style.bg(selection))
                            .on_drop(cx.listener(move |this, value: &PinDrag, _, cx| {
                                if permanent {
                                    return;
                                }
                                if let Some(from) = this.pinned.iter().position(|p| p == &value.0) {
                                    let path = this.pinned.remove(from);
                                    this.pinned.insert(index.min(this.pinned.len()), path);
                                    this.save_session();
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.navigate_to(target.clone(), cx)
                            }))
                            .child(icon("folder-01", 14.).text_color(theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(theme.text_primary)
                                    .child(
                                        path.file_name()
                                            .unwrap_or_else(|| std::ffi::OsStr::new("/"))
                                            .to_string_lossy()
                                            .into_owned(),
                                    ),
                            )
                            .when(!permanent, |row| {
                                row.child(
                                    icon_button(("unpin", index), "cancel-01", false, true)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.pinned.retain(|p| p != &pin);
                                            this.save_session();
                                            cx.notify();
                                        })),
                                )
                            });
                        Self::folder_drop_target(row, path.clone(), *theme, cx)
                    }),
            )
            .child(
                div()
                    .id("pin-drop-zone")
                    .p_2()
                    .rounded(px(6.))
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child("Drop a folder to pin")
                    .drag_over::<DraggedFile>(move |style, _, _, _| style.bg(selection))
                    .on_drop(cx.listener(|this, file: &DraggedFile, _, cx| {
                        for (path, directory) in file.paths.borrow().iter() {
                            if *directory {
                                this.pin(path.clone(), cx);
                            }
                        }
                    }))
                    .on_drop(cx.listener(|this, files: &gpui::ExternalPaths, _, cx| {
                        for path in files.paths() {
                            if path.is_dir() {
                                this.pin(path.clone(), cx);
                            }
                        }
                    })),
            )
    }

    fn pin(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if path.is_dir() && !self.pinned.contains(&path) {
            self.pinned.push(path);
            self.save_session();
            cx.notify();
        }
    }

    pub(super) fn open_tool(&mut self, kind: ToolKind, cx: &mut Context<Self>) {
        self.show_browser_tools = false;
        let paths = self.selected_paths();
        if matches!(kind, ToolKind::Rename) && paths.is_empty() {
            return;
        }
        let fields = if matches!(kind, ToolKind::Rename) {
            vec![String::new(); 4]
        } else {
            vec![String::new()]
        };
        self.tool_dialog = Some(ToolDialog {
            kind,
            fields,
            focused: 0,
            paths,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn apply_tool(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.tool_dialog else {
            return;
        };
        match dialog.kind {
            ToolKind::Rename => {
                let result = tools::rename_plan(
                    &dialog.paths,
                    &dialog.fields[0],
                    &dialog.fields[1],
                    &dialog.fields[2],
                    &dialog.fields[3],
                );
                match result {
                    Ok(plan) => {
                        self.tool_dialog = None;
                        self.run_desktop_job("Renaming files", window, cx, move |cancel| {
                            tools::rename_batch(plan, cancel)
                        });
                    }
                    Err(error) => {
                        dialog.error = Some(error);
                        cx.notify();
                    }
                }
            }
            ToolKind::Search => {
                let query = dialog.fields[0].clone();
                match tools::Search::parse(&query) {
                    Ok(search) => {
                        self.tool_dialog = None;
                        if save
                            && !self.saved_searches.iter().any(|saved| {
                                saved.query == query && saved.root == self.current_path
                            })
                        {
                            self.saved_searches.push(SavedSearch {
                                root: self.current_path.clone(),
                                query: query.clone(),
                            });
                            self.save_session();
                        }
                        self.start_filtered_search(query, search, cx);
                    }
                    Err(error) => {
                        dialog.error = Some(error);
                        cx.notify();
                    }
                }
            }
            ToolKind::Duplicates => {
                self.tool_dialog = None;
                self.find_duplicates(cx);
            }
        }
    }

    pub(super) fn start_filtered_search(
        &mut self,
        query: String,
        search: tools::Search,
        cx: &mut Context<Self>,
    ) {
        self.scan_cancellable.store(true, Ordering::Relaxed);
        self.scan_cancellable = Arc::new(AtomicBool::new(false));
        self.extended_search = Some((query, search));
        self.search_query.clear();
        self.entries.clear();
        self.selection.clear();
        self.filtered_indices.clear();
        let (send, receive) = channel();
        self.scan_receiver = Some(receive);
        crate::filesystem::scanner::recursive_search_async(
            self.current_path.clone(),
            String::new(),
            self.scan_cancellable.clone(),
            send,
        );
        self.poll_scanner(cx);
        cx.notify();
    }

    pub(super) fn find_duplicates(&mut self, cx: &mut Context<Self>) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.duplicates = Some(DuplicateState {
            groups: Vec::new(),
            selected: BTreeSet::new(),
            cancel: cancel.clone(),
            running: true,
            message: "Comparing file contents…".into(),
        });
        let root = self.current_path.clone();
        let work = cancel.clone();
        let job = cx
            .background_executor()
            .spawn(async move { tools::duplicates(&root, &work) });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                if let Some(scan) = &mut this.duplicates {
                    scan.running = false;
                    match result {
                        Ok(result) => {
                            scan.groups = result.groups;
                            scan.message = format!(
                                "{} duplicate groups · {} unreadable items skipped",
                                scan.groups.len(),
                                result.unreadable
                            );
                        }
                        Err(error) => scan.message = error,
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn calculate_sizes(&mut self, cx: &mut Context<Self>) {
        self.show_browser_tools = false;
        self.sizes_cancel.store(true, Ordering::Relaxed);
        self.sizes_cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.sizes_cancel.clone();
        let result_cancel=cancel.clone();
        let paths = self
            .entries
            .iter()
            .filter(|entry| entry.is_directory && !entry.is_symlink)
            .map(|e| e.path.clone())
            .collect::<Vec<_>>();
        let (send, receive) = async_channel::unbounded();
        cx.background_executor()
            .spawn(async move {
                for path in paths {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let size = crate::filesystem::operations::folder_size(&path, &cancel);
                    if send.send_blocking((path, size)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        cx.spawn(async move |view, cx| {
            while let Ok((path, size)) = receive.recv().await {
                if result_cancel.load(Ordering::Relaxed) {break;}
                if view
                    .update(cx, |this, cx| {
                        this.folder_sizes.insert(path, size.ok());
                        this.sort_and_filter();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn display_size(&self, entry: &FileEntry) -> String {
        if !entry.is_directory {
            entry.formatted_size()
        } else {
            match self.folder_sizes.get(&entry.path) {
                Some(Some(size)) => crate::utils::format_size(*size),
                Some(None) => "Unavailable".into(),
                None => "Folder".into(),
            }
        }
    }

    pub(super) fn render_tool_menu(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        if !self.show_browser_tools {
            return None;
        }
        let width = 268.;
        let left = self.tools_bounds.map(|bounds| f32::from(bounds.right()) - width)
            .unwrap_or(250.).clamp(12., (self.window_size.0 as f32 - width - 12.).max(12.));
        let top = self.tools_bounds.map(|bounds| f32::from(bounds.bottom()) + 6.).unwrap_or(60.);
        Some(
            div()
                .id("browser-tool-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_browser_tools = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("browser-tool-menu")
                        .absolute()
                        .top(px(top))
                        .left(px(left))
                        .w(px(width))
                        .max_h(px((self.window_size.1 as f32 - top - 16.).max(80.)))
                        .overflow_y_scroll()
                        .p(px(6.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .shadow(theme::floating_panel_shadows(theme))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(self.render_tools(theme, cx)),
                ),
        )
    }

    pub(super) fn render_tools(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
        let item = |id: &'static str, label: &'static str, glyph: &'static str| {
            let command=match id {"tool-new-tab"=>Some("New tab"),"toggle-split"=>Some("Split view"),"advanced-search"=>Some("Search filters"),"tool-undo"=>Some("Undo"),_=>None};
            let key=command.and_then(|name| comfort::SHORTCUTS.iter().find(|(key,_)|*key==name).map(|(_,default)|self.comfort.shortcuts.get(name).map(String::as_str).unwrap_or(default).to_owned()));
            let enabled = id != "bulk-rename" || !self.selection.is_empty();
            theme::menu_item(id,label,glyph,key,enabled,theme)
                .when(!enabled, |row| row.child(div().text_size(px(11.)).text_color(theme.text_muted).child("Select files")))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .text_size(px(13.))
            .child(item("tool-new-tab", "New Tab", "add-01").on_click(cx.listener(|this, _, _, cx| {
                this.show_browser_tools = false;
                this.new_tab(this.current_path.clone(), cx);
            })))
            .child(div().h(px(1.)).mx_2().my_1().bg(theme.surface_border))
            .children([(0,"Browse Archive…","archive",InspectKind::Archive),(1,"Compare Folders…","table",InspectKind::Compare),(2,"SHA-256 Checksum…","check-hi",InspectKind::Checksum)].into_iter().map(|(index,label,glyph,kind)|
                theme::menu_item(("inspect-tool",index as usize),label,glyph,None,true,theme).on_click(cx.listener(move|this,_,_,cx|this.open_inspection(kind,None,cx)))))
            .child(
                item("disk-usage", "Storage…", "hard-drive")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_storage(this.current_path.clone(), cx);
                    })),
            )
            .child(div().h(px(1.)).mx_2().my_1().bg(theme.surface_border))
            .child(
                item("toggle-split", if self.other_pane.is_some() { "Close Split View" } else { "Split View" }, "sidebar-left")
                    .on_click(cx.listener(|this, _, _, cx| {this.show_browser_tools=false;this.toggle_split(cx);})),
            )
            .child(
                item("bulk-rename", "Bulk Rename…", "pencil")
                    .on_click(cx.listener(|this, _, _, cx| {if !this.selection.is_empty(){this.open_tool(ToolKind::Rename, cx);}})),
            )
            .child(
                item("advanced-search", "Search Filters…", "filter")
                    .on_click(cx.listener(|this, _, _, cx| this.open_tool(ToolKind::Search, cx))),
            )
            .child(
                item("folder-sizes", "Calculate Folder Sizes", "folder-01")
                    .on_click(cx.listener(|this, _, _, cx| this.calculate_sizes(cx))),
            )
            .child(
                item("duplicates", "Find Duplicates…", "copy")
                    .on_click(
                        cx.listener(|this, _, _, cx| this.open_tool(ToolKind::Duplicates, cx)),
                    ),
            )
            .when(!self.undo_stack.is_empty(), |menu| menu.child(item("tool-undo", "Undo File Operation", "rotate-ccw").on_click(cx.listener(|this, _, window, cx| {this.show_browser_tools=false;this.undo_last(window,cx);}))))
            .children(
                self.saved_searches
                    .iter()
                    .enumerate()
                    .map(|(index, saved)| {
                        let saved = saved.clone();
                        div()
                            .flex()
                            .items_center()
                            .child(
                                theme_button(("saved-search", index), ButtonLook::Ghost, theme)
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(saved.query.clone()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.show_browser_tools = false;
                                        this.navigate_to(saved.root.clone(), cx);
                                        if let Ok(search) = tools::Search::parse(&saved.query) {
                                            this.start_filtered_search(
                                                saved.query.clone(),
                                                search,
                                                cx,
                                            );
                                        }
                                    })),
                            )
                            .child(
                                icon_button(("remove-search", index), "cancel-01", false, true)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.saved_searches.remove(index);
                                        this.save_session();
                                        cx.notify();
                                    })),
                            )
                    }),
            )
    }

    pub(super) fn render_tool_dialog(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let dialog = self.tool_dialog.as_ref()?;
        let (title, labels) = match dialog.kind {
            ToolKind::Rename => (
                "Bulk Rename",
                vec![
                    "Find",
                    "Replace with",
                    "Prefix",
                    "Start numbering (optional)",
                ],
            ),
            ToolKind::Search => ("Search Filters", vec!["Search expression"]),
            ToolKind::Duplicates => ("Find Duplicates", Vec::new()),
        };
        let preview = if matches!(dialog.kind, ToolKind::Rename) {
            tools::rename_plan(
                &dialog.paths,
                &dialog.fields[0],
                &dialog.fields[1],
                &dialog.fields[2],
                &dialog.fields[3],
            )
            .map(|plan| {
                plan.iter()
                    .take(12)
                    .map(|(from, to)| {
                        format!(
                            "{} → {}",
                            from.file_name().unwrap().to_string_lossy(),
                            to.file_name().unwrap().to_string_lossy()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_else(|error| error)
        } else if matches!(dialog.kind, ToolKind::Search) {
            "Name words, ext:png,jpg min:500KB max:10MB after:2026-01-01 before:2027-01-01\nSearches this folder and its subfolders.".into()
        } else {
            "Compare file contents in this folder and subfolders. Review matches before moving any files to Trash.".into()
        };
        Some(
            div()
                .id("tool-dialog")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .bg(gpui::rgba(0x00000066))
                .child(
                    div()
                        .w(px(600.))
                        .max_w_full()
                        .max_h_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .rounded(px(14.))
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .child(
                            div()
                                .text_size(px(16.))
                                .text_color(theme.text_primary)
                                .child(title),
                        )
                        .children(labels.into_iter().enumerate().map(|(index, label)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme.text_muted)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .id(("tool-field", index))
                                        .min_h(px(32.))
                                        .px_2()
                                        .py_1()
                                        .rounded(px(6.))
                                        .bg(theme.search_fill)
                                        .border_1()
                                        .border_color(if dialog.focused == index {
                                            theme.accent
                                        } else {
                                            theme.search_border
                                        })
                                        .text_size(px(13.))
                                        .text_color(theme.text_primary)
                                        .child(format!(
                                            "{}{}",
                                            dialog.fields[index],
                                            if dialog.focused == index { "|" } else { "" }
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(dialog) = &mut this.tool_dialog {
                                                dialog.focused = index;
                                            }
                                            cx.notify();
                                        })),
                                )
                        }))
                        .child(
                            div()
                                .id("tool-preview")
                                .max_h(px(180.))
                                .overflow_y_scroll()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(preview),
                        )
                        .children(
                            dialog.error.as_ref().map(|error| {
                                div().text_color(theme.text_primary).child(error.clone())
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    theme_button("cancel-tool", ButtonLook::Secondary, theme)
                                        .child("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.tool_dialog = None;
                                            cx.notify();
                                        })),
                                )
                                .when(matches!(dialog.kind, ToolKind::Search), |row| {
                                    row.child(
                                        theme_button("save-search", ButtonLook::Secondary, theme)
                                            .child("Save & Search")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_tool(true, window, cx)
                                            })),
                                    )
                                })
                                .child(
                                    theme_button("apply-tool", ButtonLook::Primary, theme)
                                        .child(match dialog.kind {
                                            ToolKind::Rename => "Rename",
                                            ToolKind::Search => "Search",
                                            ToolKind::Duplicates => "Compare Files",
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_tool(false, window, cx)
                                        })),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn render_duplicates(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let scan = self.duplicates.as_ref()?;
        Some(
            div()
                .id("duplicate-dialog")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .bg(gpui::rgba(0x00000066))
                .child(
                    div()
                        .w(px(720.))
                        .max_w_full()
                        .max_h_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .rounded(px(14.))
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .child(
                            div()
                                .text_size(px(16.))
                                .text_color(theme.text_primary)
                                .child("Duplicate Files"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(scan.message.clone()),
                        )
                        .child(
                            div()
                                .id("duplicate-list")
                                .max_h(px(420.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .children(scan.groups.iter().enumerate().map(|(group, paths)| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(theme.text_muted)
                                                .child(format!("{} identical files", paths.len())),
                                        )
                                        .children(paths.iter().enumerate().map(|(index, path)| {
                                            let target = path.clone();
                                            let selected = scan.selected.contains(path);
                                            div()
                                                .id(("duplicate-path", group * 100000 + index))
                                                .px_2()
                                                .py_1()
                                                .rounded(px(5.))
                                                .cursor_pointer()
                                                .bg(if selected {
                                                    theme.selection
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_size(px(12.))
                                                .text_color(theme.text_primary)
                                                .child(format!(
                                                    "{} {}",
                                                    if selected { "☑" } else { "☐" },
                                                    path.display()
                                                ))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(scan) = &mut this.duplicates {
                                                        if !scan.selected.remove(&target) {
                                                            scan.selected.insert(target.clone());
                                                        }
                                                    }
                                                    cx.notify();
                                                }))
                                        }))
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    theme_button("close-duplicates", ButtonLook::Secondary, theme)
                                        .child(if scan.running { "Cancel" } else { "Close" })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.duplicates = None;
                                            cx.notify();
                                        })),
                                )
                                .when(!scan.selected.is_empty(), |row| {
                                    row.child(
                                        theme_button(
                                            "trash-duplicates",
                                            ButtonLook::Secondary,
                                            theme,
                                        )
                                        .child("Move Selected to Trash…")
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                if let Some(scan) = this.duplicates.take() {
                                                    this.confirm_trash_paths(
                                                        scan.selected.iter().cloned().collect(),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }),
                                        ),
                                    )
                                }),
                        ),
                ),
        )
    }

    pub(super) fn render_permissions(
        &self,
        path: &Path,
        mode: u32,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = path.to_owned();
        let draft = self.permission_draft.unwrap_or(mode);
        div()
            .mt_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme.text_primary)
                    .child("Access permissions"),
            )
            .children([("Owner", 6), ("Group", 3), ("Others", 0)].into_iter().map(
                |(label, shift)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(75.))
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child(label),
                        )
                        .children(
                            [("Read", 4), ("Write", 2), ("Execute", 1)]
                                .into_iter()
                                .enumerate()
                                .map(|(index, (label, bit))| {
                                    let mask = bit << shift;
                                    theme_button(
                                        ("permission", shift as usize * 3 + index),
                                        ButtonLook::Ghost,
                                        theme,
                                    )
                                    .child(format!(
                                        "{} {label}",
                                        if draft & mask != 0 { "☑" } else { "☐" }
                                    ))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.permission_draft =
                                                Some(this.permission_draft.unwrap_or(mode) ^ mask);
                                            cx.notify();
                                        },
                                    ))
                                }),
                        )
                },
            ))
            .child(
                theme_button("apply-permissions", ButtonLook::Secondary, theme)
                    .child("Apply Permissions")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let path = target.clone();
                        let permissions = this.permission_draft.unwrap_or(mode);
                        let result = tools::chmod(&path, permissions);
                        match result {
                            Ok(()) => {
                                this.properties_entry = FileEntry::from_path(&path).ok();
                                this.permission_draft = None;
                                this.dir_cache.invalidate(&this.current_path);
                                cx.notify();
                            }
                            Err(error) => {
                                drop(window.prompt(
                                    gpui::PromptLevel::Warning,
                                    "Could not change permissions",
                                    Some(&error.to_string()),
                                    &["Close"],
                                    cx,
                                ));
                            }
                        }
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_sort_uses_calculated_folder_sizes_and_keeps_folders_first() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("z-folder");
        let file = temp.path().join("a-file");
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(&file, b"data").unwrap();
        let folder = FileEntry::from_path(&directory).unwrap();
        let file = FileEntry::from_path(&file).unwrap();
        let sizes = [(directory, Some(20))].into_iter().collect();
        assert!(
            MainWindow::compare_browser_entries(&folder, &file, SortBy::Name, false, true, &sizes)
                .is_lt()
        );
        assert!(
            MainWindow::compare_browser_entries(&folder, &file, SortBy::Size, false, false, &sizes)
                .is_gt()
        );
        assert!(
            MainWindow::compare_browser_entries(&folder, &file, SortBy::Size, true, false, &sizes)
                .is_lt()
        );
    }
}
