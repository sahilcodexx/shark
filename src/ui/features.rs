//! File selection, tabs, operations, and desktop features.
use super::*;
use crate::filesystem::{desktop, jobs};
use std::collections::BTreeSet;
use std::time::Instant;

pub(super) struct Tab {
    pub path: PathBuf,
    pub history: NavigationHistory,
    pub selection: BTreeSet<PathBuf>,
    pub scroll: UniformListScrollHandle,
}

pub(super) struct TaskState {
    pub label: String,
    pub bytes: u64,
    pub total: u64,
    pub items: usize,
    pub count: usize,
    pub name: String,
    pub started: Instant,
    pub cancel: Arc<AtomicBool>,
    pub busy: bool,
    pub message: Option<String>,
}

pub(super) struct QuickLook {
    pub entry: FileEntry,
    pub result: Option<Result<desktop::Preview, String>>,
    pub cancel: Arc<AtomicBool>,
}

impl Drop for QuickLook {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl MainWindow {
    pub(super) fn selected_paths(&self) -> Vec<PathBuf> {
        self.filtered_indices
            .iter()
            .map(|&i| &self.entries[i].path)
            .filter(|path| self.selection.contains(*path))
            .cloned()
            .collect()
    }

    pub(super) fn choose(
        &mut self,
        index: usize,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.entry_at(index).map(|entry| entry.path.clone()) else {
            return;
        };
        if modifiers.shift {
            let anchor = self.selection_anchor.unwrap_or(index);
            if !modifiers.control {
                self.selection.clear();
            }
            for i in anchor.min(index)..=anchor.max(index) {
                if let Some(entry) = self.entry_at(i) {
                    self.selection.insert(entry.path.clone());
                }
            }
        } else if modifiers.control {
            if !self.selection.remove(&path) {
                self.selection.insert(path);
            }
            self.selection_anchor = Some(index);
        } else {
            self.selection.clear();
            self.selection.insert(path);
            self.selection_anchor = Some(index);
        }
        self.selected_index = Some(index);
        cx.notify();
    }

    pub(super) fn copy_selection(&mut self, cut: bool, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::from(
            gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                paths.iter().cloned().collect(),
            )),
        ));
        self.file_clipboard = Some((paths, cut));
        cx.notify();
    }

    pub(super) fn paste_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let system = cx.read_from_clipboard().and_then(|clipboard| {
            clipboard.entries().iter().find_map(|entry| {
                if let gpui::ClipboardEntry::ExternalPaths(paths) = entry {
                    Some(paths.paths().to_vec())
                } else {
                    None
                }
            })
        });
        let Some(paths) =
            system.or_else(|| self.file_clipboard.as_ref().map(|(paths, _)| paths.clone()))
        else {
            return;
        };
        let cut = self
            .file_clipboard
            .as_ref()
            .is_some_and(|(items, cut)| *cut && items == &paths);
        self.transfer_files(paths, self.current_path.clone(), cut, window, cx);
    }

    pub(super) fn new_tab(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.save_tab();
        self.tabs.push(Tab {
            history: NavigationHistory::new(path.clone()),
            path,
            selection: BTreeSet::new(),
            scroll: UniformListScrollHandle::new(),
        });
        self.switch_tab(self.tabs.len() - 1, cx);
    }

    fn save_tab(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.path = self.current_path.clone();
            tab.history = self.history.clone();
            tab.selection = self.selection.clone();
            tab.scroll = self.scroll_handle.clone();
        }
    }

    pub(super) fn switch_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.save_tab();
        self.active_tab = index;
        let tab = &self.tabs[index];
        let path = tab.path.clone();
        let history = tab.history.clone();
        let selection = tab.selection.clone();
        let scroll = tab.scroll.clone();
        self.navigate_to(path, cx);
        self.history = history;
        self.selection = selection;
        self.pending_scroll = Some(f32::from(scroll.0.borrow().base_handle.offset().y));
        self.scroll_handle = scroll;
        self.schedule_session_save(cx);
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            return;
        }
        self.save_tab();
        self.tabs.remove(index);
        let next = if index < self.active_tab {
            self.active_tab - 1
        } else {
            self.active_tab.min(self.tabs.len() - 1)
        };
        self.active_tab = next;
        // Avoid writing the closed tab's state over the replacement.
        let path = self.tabs[next].path.clone();
        let history = self.tabs[next].history.clone();
        let selection = self.tabs[next].selection.clone();
        let scroll = self.tabs[next].scroll.clone();
        self.navigate_to(path, cx);
        self.history = history;
        self.selection = selection;
        self.pending_scroll = Some(f32::from(scroll.0.borrow().base_handle.offset().y));
        self.scroll_handle = scroll;
        self.schedule_session_save(cx);
    }

    pub(super) fn render_tabs(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        div()
            .id("browser-tabs")
            .w_full()
            .min_w_0()
            .overflow_x_scroll()
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .children(self.tabs.iter().enumerate().map(|(index, tab)| {
                let path = if index == self.active_tab {
                    &self.current_path
                } else {
                    &tab.path
                };
                let target = path.clone();
                let label = path
                    .file_name()
                    .unwrap_or_else(|| std::ffi::OsStr::new("/"))
                    .to_string_lossy()
                    .into_owned();
                let row = div()
                    .id(("tab", index))
                    .min_w(px(76.))
                    .max_w(px(180.))
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .bg(if index == self.active_tab {
                        theme.button_fill
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|style| style.bg(theme.button_hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_tab(index, cx)))
                    .child(icon("folder-01", 13.).text_color(theme.text_muted))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme.text_primary)
                            .child(label),
                    )
                    .child(
                        icon_button(("close-tab", index), "cancel-01", false, true).on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_tab(index, cx);
                            }),
                        ),
                    );
                Self::folder_drop_target(row, target, *theme, cx).on_drag_move(cx.listener(
                    move |this, event: &gpui::DragMoveEvent<DraggedFile>, window, cx| {
                        if !event.bounds.contains(&event.event.position) || this.active_tab==index {
                            if this.comfort.tab_hover.as_ref().is_some_and(|(tab,_)|*tab==index){this.comfort.tab_hover=None;}
                            return;
                        }
                        if this.comfort.tab_hover.as_ref().is_some_and(|(tab,_)|*tab==index){return;}
                        let bounds=event.bounds;
                        let task=cx.spawn_in(window,async move|view,cx|{
                            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                            let _=cx.update(|window,cx|{
                                if cx.has_active_drag()&&bounds.contains(&window.mouse_position()) {
                                    let _=view.update(cx,|this,cx|{this.comfort.tab_hover=None;this.switch_tab(index,cx);});
                                }
                            });
                        });
                        this.comfort.tab_hover=Some((index,task));
                    },
                ))
            }))
            .child(icon_button("new-tab", "add-01", false, true).on_click(
                cx.listener(|this, _, _, cx| this.new_tab(this.current_path.clone(), cx)),
            ))
            .child(
                theme_button("browser-tools", ButtonLook::Ghost, theme)
                    .child("Tools")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_browser_tools = !this.show_browser_tools;
                        cx.notify();
                    })),
            )
            .when(!self.undo_stack.is_empty(), |row| {
                row.child(
                    theme_button("undo-file-operation", ButtonLook::Ghost, theme)
                        .child("Undo")
                        .on_click(cx.listener(|this, _, window, cx| this.undo_last(window, cx))),
                )
            })
    }

    pub(super) fn start_transfer(
        &mut self,
        paths: Vec<PathBuf>,
        destination: PathBuf,
        moving: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.operation.as_ref().is_some_and(|op| op.busy) {
            self.comfort.queue.push_back(TransferRequest {
                paths,
                destination,
                moving,
            });
            cx.notify();
            return;
        }
        self.comfort.retry = None;
        self.operation = Some(TaskState {
            label: if moving {
                "Moving files"
            } else {
                "Copying files"
            }
            .into(),
            bytes: 0,
            total: 0,
            items: 0,
            count: paths.len(),
            name: "Preparing…".into(),
            started: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            busy: true,
            message: None,
        });
        let cancel = self.operation.as_ref().unwrap().cancel.clone();
        let executor = cx.background_executor().clone();
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let mut plans = Vec::new();
            for source in paths {
                let Some(name) = source.file_name() else {
                    continue;
                };
                if moving && source.parent() == Some(&destination) {
                    continue;
                }
                let mut target = destination.join(name);
                let mut collision = jobs::Collision::KeepBoth;
                if target.symlink_metadata().is_ok()
                    || plans
                        .iter()
                        .any(|plan: &jobs::Transfer| plan.target == target)
                {
                    let text = format!(
                        "{} already exists in {}.",
                        name.to_string_lossy(),
                        destination.display()
                    );
                    let answer = cx
                        .prompt(
                            gpui::PromptLevel::Info,
                            "A file with this name exists",
                            Some(&text),
                            &["Keep Both", "Replace", "Skip", "Cancel"],
                        )
                        .await;
                    match answer {
                        Ok(0) => {
                            target = crate::filesystem::operations::get_unique_path(
                                &destination,
                                &name.to_string_lossy(),
                            );
                            // Include destinations reserved by earlier items in the same batch.
                            while plans
                                .iter()
                                .any(|plan: &jobs::Transfer| plan.target == target)
                            {
                                target = destination.join(format!(
                                    "Copy of {}",
                                    target.file_name().unwrap().to_string_lossy()
                                ));
                            }
                        }
                        Ok(1) => collision = jobs::Collision::Replace,
                        Ok(2) => collision = jobs::Collision::Skip,
                        _ => {
                            let _ = view.update(cx, |this, cx| {
                                if let Some(op) = &mut this.operation {
                                    op.busy = false;
                                    op.message = Some("Cancelled".into());
                                }
                                this.comfort.halted=true;
                                cx.notify();
                            });
                            return;
                        }
                    }
                }
                plans.push(jobs::Transfer {
                    source,
                    target,
                    collision,
                });
            }
            let (send, receive) = async_channel::unbounded();
            executor
                .spawn(async move {
                    jobs::run(plans, moving, cancel, |event| {
                        let _ = send.send_blocking(event);
                    });
                })
                .detach();
            while let Ok(event) = receive.recv().await {
                let done = matches!(event, jobs::Event::Done { .. });
                if view
                    .update(cx, |this, cx| {
                        match event {
                            jobs::Event::Progress {
                                bytes,
                                total,
                                items,
                                count,
                                name,
                            } => {
                                if let Some(op) = &mut this.operation {
                                    op.bytes = bytes;
                                    op.total = total;
                                    op.items = items;
                                    op.count = count;
                                    op.name = name;
                                }
                            }
                            jobs::Event::Done {
                                undo,
                                errors,
                                cancelled, failed,
                            } => {
                                this.comfort.halted = cancelled || !errors.is_empty();
                                this.comfort.retry = if failed.is_empty() {
                                    None
                                } else {
                                    Some(TransferRequest {
                                        paths: failed,
                                        destination: destination.clone(),
                                        moving,
                                    })
                                };
                                if !undo.is_empty() {
                                    this.undo_stack.push(undo);
                                }
                                if errors.is_empty() && !cancelled && moving {
                                    this.file_clipboard = None;
                                }
                                if let Some(op) = &mut this.operation {
                                    op.busy = false;
                                    op.message = Some(if !errors.is_empty() {
                                        errors.join("\n")
                                    } else if cancelled {
                                        "Cancelled. Completed items are kept.".into()
                                    } else {
                                        "Transfer complete".into()
                                    });
                                }
                                this.dir_cache.invalidate(&destination);
                                this.refresh(cx);
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.as_ref().is_some_and(|op| op.busy) {
            return;
        }
        let Some(mut actions) = self.undo_stack.pop() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.operation = Some(TaskState {
            label: "Undoing operation".into(),
            bytes: 0,
            total: 0,
            items: 0,
            count: actions.len(),
            name: String::new(),
            started: Instant::now(),
            cancel: cancel.clone(),
            busy: true,
            message: None,
        });
        let job = cx.background_executor().spawn(async move {
            let mut error = None;
            while let Some(action) = actions.last() {
                if let Err(message) = jobs::undo(action, &cancel) {
                    error = Some(message);
                    break;
                }
                actions.pop();
            }
            (actions, error)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (remaining, error) = job.await;
            let _ = view.update(cx, |this, cx| {
                if !remaining.is_empty() {
                    this.undo_stack.push(remaining);
                }
                if let Some(op) = &mut this.operation {
                    op.busy = false;
                    op.message = Some(error.unwrap_or_else(|| "Undo complete".into()));
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn run_desktop_job(
        &mut self,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&AtomicBool) -> Result<Vec<jobs::Undo>, String> + Send + 'static,
    ) {
        if self.operation.as_ref().is_some_and(|op| op.busy) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.operation = Some(TaskState {
            label: label.into(),
            bytes: 0,
            total: 0,
            items: 0,
            count: 0,
            name: String::new(),
            started: Instant::now(),
            cancel: cancel.clone(),
            busy: true,
            message: None,
        });
        let job = cx.background_executor().spawn(async move { work(&cancel) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                let message = match result {
                    Ok(undo) => {
                        if !undo.is_empty() {
                            this.undo_stack.push(undo);
                        }
                        "Complete".to_string()
                    }
                    Err(error) => error,
                };
                if let Some(op) = &mut this.operation {
                    op.busy = false;
                    op.message = Some(message);
                }
                this.refresh(cx);
                this.load_drives(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn trash_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_trash() {
            return;
        }
        self.confirm_trash_paths(self.selected_paths(), window, cx);
    }

    pub(super) fn confirm_trash_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty()
            || paths
                .iter()
                .any(|path| path.starts_with(jobs::trash_root()))
        {
            return;
        }
        let detail = format!("{} selected item(s) will be moved to Trash.", paths.len());
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Move selected items to Trash?",
            Some(&detail),
            &[
                gpui::PromptButton::ok("Move to Trash"),
                gpui::PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.run_desktop_job("Moving to Trash", window, cx, move |cancel| {
                        jobs::trash(&paths, cancel)
                    })
                });
            });
        })
        .detach();
    }

    pub(super) fn in_trash(&self) -> bool {
        self.current_path
            .starts_with(jobs::trash_root().join("files"))
    }

    pub(super) fn restore_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        self.run_desktop_job("Restoring files", window, cx, move |cancel| {
            for path in paths {
                jobs::restore(&path, cancel)?;
            }
            Ok(Vec::new())
        });
    }

    pub(super) fn empty_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Empty Trash permanently?",
            Some("These files will be deleted permanently and undo history will be cleared."),
            &[
                gpui::PromptButton::ok("Empty Trash"),
                gpui::PromptButton::cancel("Cancel"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |this, cx| {
                    if this.operation.as_ref().is_some_and(|op| op.busy) {
                        return;
                    }
                    this.undo_stack.clear();
                    this.run_desktop_job("Emptying Trash", window, cx, |cancel| {
                        for entry in std::fs::read_dir(jobs::trash_root().join("files"))
                            .map_err(|e| e.to_string())?
                        {
                            if cancel.load(Ordering::Relaxed) {
                                return Err("Cancelled".into());
                            }
                            let entry = entry.map_err(|e| e.to_string())?;
                            crate::filesystem::operations::delete_paths_permanent(&[entry.path()])?;
                            let info = jobs::trash_root()
                                .join("info")
                                .join(format!("{}.trashinfo", entry.file_name().to_string_lossy()));
                            if info.exists() {
                                std::fs::remove_file(info).map_err(|e| e.to_string())?;
                            }
                        }
                        Ok(Vec::new())
                    })
                });
            });
        })
        .detach();
    }

    pub(super) fn archive_selected(
        &mut self,
        extract: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = self.selected_paths();
        let folder = self.current_path.clone();
        self.run_desktop_job(
            if extract {
                "Extracting archive"
            } else {
                "Creating ZIP archive"
            },
            window,
            cx,
            move |cancel| {
                desktop::archive(&paths, &folder, extract, cancel)?;
                Ok(Vec::new())
            },
        );
    }

    pub(super) fn open_quick_look(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.selected_index.and_then(|i| self.entry_at(i)).cloned() else {
            return;
        };
        if entry.is_directory {
            return;
        }
        let path = entry.path.clone();
        let kind = entry.content_type;
        let cancel = Arc::new(AtomicBool::new(false));
        self.quick_look = Some(QuickLook {
            entry,
            result: None,
            cancel: cancel.clone(),
        });
        let check_path = path.clone();
        let work_cancel = cancel.clone();
        let task = cx
            .background_executor()
            .spawn(async move { desktop::preview(&path, kind, &work_cancel) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                if let Some(preview) = &mut this.quick_look {
                    if preview.entry.path == check_path {
                        preview.result = Some(result);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn load_trash_origins(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async {
            std::fs::read_dir(jobs::trash_root().join("files"))
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let path = entry.path();
                    jobs::original_path(&path)
                        .ok()
                        .map(|original| {let date=jobs::deletion_date(&path).unwrap_or_else(|_| "Unknown".into()); (path, original, date)})
                })
                .collect()
        });
        cx.spawn(async move |view, cx| {
            let origins = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.in_trash() {
                    let origins: Vec<(PathBuf,PathBuf,String)>=origins;
                    this.comfort.trash_dates=origins.iter().map(|(path,_,date)|(path.clone(),date.clone())).collect();
                    this.trash_origins=origins.into_iter().map(|(path,original,_)|(path,original)).collect();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn load_drives(&mut self, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async { desktop::drives() });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                match result {
                    Ok(drives) => {
                        this.drives = drives;
                        this.drive_error = None;
                    }
                    Err(error) => this.drive_error = Some(error),
                }
                this.network_mounts = dirs::runtime_dir()
                    .and_then(|dir| std::fs::read_dir(dir.join("gvfs")).ok())
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .collect();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_devices(&self, theme: &theme::ThemeColors, cx: &mut Context<Self>) -> Div {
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
                            .child("Devices & Network"),
                    )
                    .child(
                        icon_button("refresh-devices", "rotate-cw", false, true)
                            .on_click(cx.listener(|this, _, _, cx| this.load_drives(cx))),
                    ),
            )
            .children(self.drives.iter().enumerate().map(|(index, drive)| {
                let device = drive.name.clone();
                let mount = drive.mount();
                let target = mount.clone();
                let can_unmount = drive.can_unmount();
                let detail = format!(
                    "{} · {}",
                    crate::utils::format_size(drive.size),
                    if mount.is_some() {
                        "Mounted"
                    } else {
                        "Not mounted"
                    }
                );
                let eject_device = device.clone();
                let label = drive.title();
                let row = div()
                    .id(("drive", index))
                    .px_2()
                    .h(px(46.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.sidebar_hover))
                    .child(icon("hard-drive", 14.).text_color(theme.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme.text_primary)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label)
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme.text_muted)
                                    .child(detail),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(path) = &mount {
                            this.navigate_to(path.clone(), cx);
                        } else {
                            this.open_volume(device.clone(), window, cx);
                        }
                    }))
                    .when(can_unmount, |row| {
                        row.child(
                            icon_button(("unmount", index), "eject", false, true).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let eject_device = eject_device.clone();
                                    this.run_desktop_job(
                                        "Ejecting volume",
                                        window,
                                        cx,
                                        move |cancel| {
                                            desktop::mount_drive(&eject_device, true, cancel)?;
                                            Ok(Vec::new())
                                        },
                                    );
                                }),
                            ),
                        )
                    });
                if let Some(target) = target {
                    Self::folder_drop_target(row, target, *theme, cx)
                } else {
                    row
                }
            }))
            .children(self.network_mounts.iter().enumerate().map(|(index, path)| {
                let target = path.clone();
                Self::folder_drop_target(
                    div()
                        .id(("network", index))
                        .px_2()
                        .h(px(30.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .child(icon("globe", 14.).text_color(theme.text_muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(theme.text_primary)
                                .child(
                                    path.file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned(),
                                ),
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.navigate_to(target.clone(), cx)),
                        ),
                    path.clone(),
                    *theme,
                    cx,
                )
            }))
            .child(
                theme_button("connect-server", ButtonLook::Ghost, theme)
                    .child("Connect to Server…")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.server_input = Some("sftp://".into());
                        this.server_password.clear();
                        this.server_password_focus = false;
                        cx.notify();
                    })),
            )
            .children(self.drive_error.as_ref().map(|error| {
                div()
                    .px_2()
                    .text_size(px(11.))
                    .text_color(theme.text_muted)
                    .child(error.clone())
            }))
    }

    pub(super) fn render_operation(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let op = self.operation.as_ref()?;
        let seconds = op.started.elapsed().as_secs_f64().max(0.1);
        let speed = op.bytes as f64 / seconds;
        let detail = if let Some(message) = &op.message {
            message.clone()
        } else if op.total > 0 {
            format!(
                "{} / {} · {}/s · {}s remaining",
                crate::utils::format_size(op.bytes),
                crate::utils::format_size(op.total),
                crate::utils::format_size(speed as u64),
                ((op.total.saturating_sub(op.bytes)) as f64 / speed.max(1.)) as u64
            )
        } else {
            op.name.clone()
        };
        Some(
            div()
                .absolute()
                .left(px(18.))
                .bottom(px(16.))
                .w(px(360.))
                .max_w_full()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .rounded(px(10.))
                .border_1()
                .border_color(theme.surface_border)
                .bg(Hsla {
                    a: 1.,
                    ..theme.card
                })
                .shadow(theme::floating_panel_shadows(theme))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(theme.text_primary)
                                .child(op.label.clone()),
                        )
                        .child(
                            theme_button("cancel-operation", ButtonLook::Ghost, theme)
                                .child(if op.busy { "Cancel" } else { "Dismiss" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(op) = &this.operation {
                                        if op.busy {
                                            op.cancel.store(true, Ordering::Relaxed);
                                        } else {
                                            this.operation = None;
                                            this.comfort.retry=None;
                                            this.comfort.halted=false;
                                        }
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .when(!self.comfort.queue.is_empty(), |card| {
                    card.child(
                        div()
                            .text_size(px(12.))
                            .child(format!("{} transfers queued", self.comfort.queue.len())),
                    )
                })
                .when(!op.busy, |card| {
                    card.child(
                        div()
                            .flex()
                            .gap_2()
                            .when(self.comfort.retry.is_some(), |row| {
                                row.child(
                                    theme_button("retry-transfer", ButtonLook::Secondary, theme)
                                        .child("Retry Failed")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(request) = this.comfort.retry.take() {
                                                this.comfort.halted = false;
                                                this.start_transfer(
                                                    request.paths,
                                                    request.destination,
                                                    request.moving,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        })),
                                )
                            })
                            .when(!self.comfort.queue.is_empty(), |row| {
                                row.child(
                                    theme_button("next-transfer", ButtonLook::Secondary, theme)
                                        .child("Start Next")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.next_transfer(window, cx)
                                        })),
                                )
                            }),
                    )
                })
                .when(!self.comfort.queue.is_empty(), |card| {
                    card.child(
                        theme_button("clear-transfer-queue", ButtonLook::Ghost, theme)
                            .child("Clear Queue")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.comfort.queue.clear();
                                cx.notify();
                            })),
                    )
                })
                .child(
                    div()
                        .id("operation-detail")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(detail),
                )
                .when(op.busy && op.count > 0, |row| {
                    row.child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.text_muted)
                            .child(format!("{} / {} items", op.items, op.count)),
                    )
                }),
        )
    }

    pub(super) fn render_quick_look(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let preview = self.quick_look.as_ref()?;
        let content = match &preview.result {
            None => div()
                .text_color(theme.text_muted)
                .child("Loading preview…")
                .into_any_element(),
            Some(Err(error)) => div()
                .text_color(theme.text_muted)
                .child(error.clone())
                .into_any_element(),
            Some(Ok(desktop::Preview::Image(path, _temp))) => img(path.clone())
                .max_w_full()
                .max_h(px((self.window_size.1 as f32 - 180.).max(100.)))
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element(),
            Some(Ok(desktop::Preview::Text(text))) => div()
                .id("quick-look-text")
                .overflow_y_scroll()
                .max_h(px((self.window_size.1 as f32 - 180.).max(100.)))
                .text_size(px(13.))
                .text_color(theme.text_primary)
                .child(text.clone())
                .into_any_element(),
            Some(Ok(desktop::Preview::External)) => div()
                .text_color(theme.text_muted)
                .child("Open this file to preview its contents.")
                .into_any_element(),
        };
        let path = preview.entry.path.clone();
        Some(
            div()
                .id("quick-look-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .bg(gpui::rgba(0x00000066))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.quick_look = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("quick-look-card")
                        .w(px(800.))
                        .max_w_full()
                        .max_h_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .shadow(theme::floating_panel_shadows(theme))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(15.))
                                        .text_color(theme.text_primary)
                                        .child(preview.entry.name.clone()),
                                )
                                .child(
                                    icon_button("close-quick-look", "cancel-01", false, true)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.quick_look = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(content)
                        .children(if preview.entry.content_type.starts_with("video/") {
                            Some(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child("Video frame preview · Open File to play"),
                            )
                        } else if preview.entry.content_type == "application/pdf" {
                            Some(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child("PDF · Page 1"),
                            )
                        } else {
                            None
                        })
                        .child(
                            theme_button("open-preview-file", ButtonLook::Secondary, theme)
                                .child("Open File")
                                .on_click(move |_, _, _| open_path(&path)),
                        ),
                ),
        )
    }

    pub(super) fn render_server(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let input = self.server_input.as_ref()?;
        Some(
            div()
                .id("server-dialog")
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
                        .w(px(460.))
                        .max_w_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .child(
                            div()
                                .text_size(px(16.))
                                .text_color(theme.text_primary)
                                .child("Connect to Server"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text_muted)
                                .child("sftp://name@server or smb://name@server/share"),
                        )
                        .child(
                            div()
                                .id("server-address")
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if self.server_password_focus {
                                    theme.search_border
                                } else {
                                    theme.accent
                                })
                                .bg(theme.search_fill)
                                .text_size(px(14.))
                                .text_color(theme.text_primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_password_focus = false;
                                    cx.notify();
                                }))
                                .child(format!(
                                    "{input}{}",
                                    if self.server_password_focus { "" } else { "|" }
                                )),
                        )
                        .child(
                            div()
                                .id("server-password")
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if self.server_password_focus {
                                    theme.accent
                                } else {
                                    theme.search_border
                                })
                                .bg(theme.search_fill)
                                .text_size(px(14.))
                                .text_color(theme.text_primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.server_password_focus = true;
                                    cx.notify();
                                }))
                                .child(if self.server_password.is_empty() {
                                    "Password (optional)".into()
                                } else {
                                    "•".repeat(self.server_password.chars().count())
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    theme_button("cancel-server", ButtonLook::Secondary, theme)
                                        .child("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.server_input = None;
                                            this.server_password.clear();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    theme_button("connect-server-now", ButtonLook::Primary, theme)
                                        .child("Connect")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.connect_server(window, cx)
                                        })),
                                ),
                        ),
                ),
        )
    }

    pub(super) fn connect_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.as_ref().is_some_and(|op| op.busy) {
            return;
        }
        let Some(uri) = self.server_input.take() else {
            return;
        };
        let password = std::mem::take(&mut self.server_password);
        self.run_desktop_job("Connecting to server", window, cx, move |cancel| {
            desktop::connect(&uri, &password, cancel)?;
            Ok(Vec::new())
        });
    }
}

impl MainWindow {
    fn open_volume(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.as_ref().is_some_and(|op| op.busy) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.operation = Some(TaskState {
            label: "Opening volume".into(),
            bytes: 0,
            total: 0,
            items: 0,
            count: 0,
            name: "Checking mount and authentication…".into(),
            started: Instant::now(),
            cancel: cancel.clone(),
            busy: true,
            message: None,
        });
        let job = cx
            .background_executor()
            .spawn(async move { desktop::open_drive(&device, &cancel) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(op) = &mut this.operation {
                    op.busy = false;
                    op.message = Some(match &result {
                        Ok(_) => "Volume opened".into(),
                        Err(error) => error.clone(),
                    });
                }
                this.load_drives(cx);
                if let Ok(path) = result {
                    this.navigate_to(path, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
