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
    pub paused: Arc<AtomicBool>,
    pub busy: bool,
    pub message: Option<String>,
    pub show_details: bool,
}

pub(super) struct QuickLook {
    pub entry: FileEntry,
    pub result: Option<Result<desktop::Preview, String>>,
    pub metadata: Option<String>,
    pub page: usize,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
struct TabDrag(usize);

impl gpui::Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(gpui::rgba(0x282c34ee))
            .text_size(px(12.))
            .text_color(gpui::white())
            .child(format!("Tab {}", self.0 + 1))
    }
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
            .h(px(38.))
            .border_b_1()
            .border_color(theme.surface_border)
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
                let is_active = index == self.active_tab;
                let row = div()
                    .id(("tab", index))
                    .min_w(px(110.))
                    .max_w(px(220.))
                    .h(px(28.))
                    .pl_2p5()
                    .pr_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if is_active {
                        theme.button_border
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if is_active {
                        theme.button_fill
                    } else {
                        gpui::transparent_black()
                    })
                    .when(is_active, |d| d.shadow(theme::control_shadow(theme)))
                    .when(!is_active, |d| {
                        d.hover(|style| style.bg(theme.button_hover))
                    })
                    .on_drag(TabDrag(index), |value, _, _, cx| cx.new(|_| value.clone()))
                    .on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                        let from = drag.0;
                        if from == index || from >= this.tabs.len() {
                            return;
                        }
                        this.save_tab();
                        let active_path = this.tabs[this.active_tab].path.clone();
                        let moved = this.tabs.remove(from);
                        this.tabs.insert(index.min(this.tabs.len()), moved);
                        this.active_tab = this
                            .tabs
                            .iter()
                            .position(|t| t.path == active_path)
                            .unwrap_or(index.min(this.tabs.len() - 1));
                        this.schedule_session_save(cx);
                        cx.notify();
                    }))
                    .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        if ev.is_middle_click() {
                            this.close_tab(index, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_tab(index, cx)))
                    .child(icon("folder-01", 13.).text_color(theme.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(theme.text_primary)
                            .child(label),
                    )
                    .child(
                        div()
                            .id(("close-tab", index))
                            .role(Role::Button)
                            .aria_label("Close tab")
                            .flex_shrink_0()
                            .size(px(20.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.sidebar_selected))
                            .active(|s| s.bg(theme.selection))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_tab(index, cx);
                            }))
                            .child(icon("cancel-01", 11.).text_color(theme.text_muted)),
                    );
                Self::folder_drop_target(row, target, *theme, cx).on_drag_move(cx.listener(
                    move |this, event: &gpui::DragMoveEvent<DraggedFile>, window, cx| {
                        if !event.bounds.contains(&event.event.position) || this.active_tab == index
                        {
                            if this
                                .comfort
                                .tab_hover
                                .as_ref()
                                .is_some_and(|(tab, _)| *tab == index)
                            {
                                this.comfort.tab_hover = None;
                            }
                            return;
                        }
                        if this
                            .comfort
                            .tab_hover
                            .as_ref()
                            .is_some_and(|(tab, _)| *tab == index)
                        {
                            return;
                        }
                        let bounds = event.bounds;
                        let task = cx.spawn_in(window, async move |view, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(500))
                                .await;
                            let _ = cx.update(|window, cx| {
                                if cx.has_active_drag() && bounds.contains(&window.mouse_position())
                                {
                                    let _ = view.update(cx, |this, cx| {
                                        this.comfort.tab_hover = None;
                                        this.switch_tab(index, cx);
                                    });
                                }
                            });
                        });
                        this.comfort.tab_hover = Some((index, task));
                    },
                ))
            }))
            .child(
                div()
                    .id("new-tab")
                    .role(Role::Button)
                    .aria_label("New tab")
                    .flex_shrink_0()
                    .size(px(26.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.button_hover))
                    .active(|s| s.bg(theme.sidebar_selected))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.new_tab(this.current_path.clone(), cx)),
                    )
                    .child(icon("add-01", 14.).text_color(theme.text_muted)),
            )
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
            let request = TransferRequest {
                paths,
                destination,
                moving,
            };
            self.comfort.queue.push_back(request.clone());
            let mut pending = crate::filesystem::journal::load();
            pending.push(crate::filesystem::journal::JournalEntry {
                paths: request.paths,
                destination: request.destination,
                moving: request.moving,
            });
            crate::filesystem::journal::save(&pending);
            cx.notify();
            return;
        }
        self.comfort.retry = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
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
            cancel: cancel.clone(),
            paused: paused.clone(),
            busy: true,
            message: None,
            show_details: false,
        });
        let active_journal = crate::filesystem::journal::JournalEntry {
            paths: paths.clone(),
            destination: destination.clone(),
            moving,
        };
        let mut journal_entries = vec![active_journal.clone()];
        for req in &self.comfort.queue {
            journal_entries.push(crate::filesystem::journal::JournalEntry {
                paths: req.paths.clone(),
                destination: req.destination.clone(),
                moving: req.moving,
            });
        }
        crate::filesystem::journal::save(&journal_entries);
        let executor = cx.background_executor().clone();
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            use std::os::unix::fs::MetadataExt;
            let dst_dev = destination.metadata().ok().map(|m| m.dev());
            let mut plans = Vec::new();
            let mut apply_all: Option<jobs::Collision> = None;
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
                    let cross_fs = source
                        .symlink_metadata()
                        .ok()
                        .zip(dst_dev)
                        .is_some_and(|(m, d)| m.dev() != d);
                    let choice = if let Some(preset) = apply_all {
                        preset
                    } else {
                        let extra = if cross_fs {
                            " This crosses filesystems."
                        } else {
                            ""
                        };
                        let text = format!(
                            "{} already exists in {}. Replacing items larger than 256 MiB cannot be undone.{extra}",
                            name.to_string_lossy(),
                            destination.display()
                        );
                        let answer = cx
                            .prompt(
                                gpui::PromptLevel::Info,
                                "A file with this name exists",
                                Some(&text),
                                &[
                                    "Keep Both",
                                    "Replace",
                                    "Skip",
                                    "Keep All",
                                    "Replace All",
                                    "Skip All",
                                    "Cancel",
                                ],
                            )
                            .await;
                        match answer {
                            Ok(0) => jobs::Collision::KeepBoth,
                            Ok(1) => jobs::Collision::Replace,
                            Ok(2) => jobs::Collision::Skip,
                            Ok(3) => {
                                apply_all = Some(jobs::Collision::KeepBoth);
                                jobs::Collision::KeepBoth
                            }
                            Ok(4) => {
                                apply_all = Some(jobs::Collision::Replace);
                                jobs::Collision::Replace
                            }
                            Ok(5) => {
                                apply_all = Some(jobs::Collision::Skip);
                                jobs::Collision::Skip
                            }
                            _ => {
                                let _ = view.update(cx, |this, _| {
                                    let mut pending = vec![active_journal.clone()];
                                    pending.extend(this.comfort.queue.iter().map(|req| {
                                        crate::filesystem::journal::JournalEntry {
                                            paths: req.paths.clone(),
                                            destination: req.destination.clone(),
                                            moving: req.moving,
                                        }
                                    }));
                                    crate::filesystem::journal::save(&pending);
                                });
                                let _ = view.update(cx, |this, cx| {
                                    if let Some(op) = &mut this.operation {
                                        op.busy = false;
                                        op.message = Some("Cancelled".into());
                                    }
                                    this.comfort.halted = true;
                                    cx.notify();
                                });
                                return;
                            }
                        }
                    };
                    collision = choice;
                    if choice == jobs::Collision::KeepBoth {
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
                }
                plans.push(jobs::Transfer {
                    source,
                    target,
                    collision,
                });
            }
            // Reset start clock right before bytes move so conflict prompts don't skew ETA.
            let _ = view.update(cx, |this, _| {
                if let Some(op) = &mut this.operation {
                    op.started = Instant::now();
                }
            });
            let (send, receive) = async_channel::unbounded();
            executor
                .spawn(async move {
                    jobs::run_pausable(plans, moving, &cancel, &paused, |event| {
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
                                this.redo_stack.clear();
                                this.activity.push(format!("{}: {}",if moving {"Move"}else{"Copy"},if cancelled {"cancelled"}else if errors.is_empty(){"complete"}else{"completed with errors"}));if this.activity.len()>200{this.activity.remove(0);}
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
                                    this.redo_stack.clear();
                                    this.push_undo(undo);
                                }
                                if errors.is_empty() && !cancelled && moving {
                                    this.file_clipboard = None;
                                }
                                let mut pending: Vec<_> = this
                                    .comfort
                                    .retry
                                    .as_ref()
                                    .map(|req| crate::filesystem::journal::JournalEntry {
                                        paths: req.paths.clone(),
                                        destination: req.destination.clone(),
                                        moving: req.moving,
                                    })
                                    .into_iter()
                                    .collect();
                                pending.extend(this.comfort.queue.iter().map(|req| {
                                    crate::filesystem::journal::JournalEntry {
                                        paths: req.paths.clone(),
                                        destination: req.destination.clone(),
                                        moving: req.moving,
                                    }
                                }));
                                if pending.is_empty() {
                                    crate::filesystem::journal::clear();
                                } else {
                                    crate::filesystem::journal::save(&pending);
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

    pub(super) fn push_undo(&mut self, batch: Vec<jobs::Undo>) {
        if batch.is_empty() {
            return;
        }
        self.undo_stack.push(batch);
        let mut total_backup: u64 = self
            .undo_stack
            .iter()
            .flatten()
            .map(jobs::Undo::backup_bytes)
            .sum();
        while self.undo_stack.len() > jobs::MAX_UNDO_STEPS
            || (self.undo_stack.len() > 1 && total_backup > jobs::MAX_UNDO_BACKUP_BYTES)
        {
            let removed = self.undo_stack.remove(0);
            let freed: u64 = removed.iter().map(jobs::Undo::backup_bytes).sum();
            total_backup = total_backup.saturating_sub(freed);
        }
    }

    pub(super) fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reverse_history(false, window, cx);
    }
    pub(super) fn redo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reverse_history(true, window, cx);
    }
    fn reverse_history(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation.as_ref().is_some_and(|o| o.busy) {
            return;
        }
        let Some(mut actions) = (if redo {
            &mut self.redo_stack
        } else {
            &mut self.undo_stack
        })
        .pop() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.operation = Some(TaskState {
            label: if redo {
                "Redoing operation"
            } else {
                "Undoing operation"
            }
            .into(),
            bytes: 0,
            total: 0,
            items: 0,
            count: actions.len(),
            name: String::new(),
            started: Instant::now(),
            cancel: cancel.clone(),
            paused: Arc::new(AtomicBool::new(false)),
            busy: true,
            message: None,
            show_details: false,
        });
        let job = cx.background_executor().spawn(async move {
            let (mut inverse, mut error, mut reversible) = (Vec::new(), None, true);
            while let Some(action) = actions.last() {
                match jobs::undo_reversible(action, &cancel) {
                    Ok(Some(action)) => inverse.push(action),
                    Ok(None) => reversible = false,
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
                actions.pop();
            }
            if !reversible {
                inverse.clear();
            }
            (actions, inverse, error, reversible)
        });
        cx.spawn_in(window,async move|view,cx|{let(remaining,inverse,error,reversible)=job.await;let _=view.update(cx,|this,cx|{
            if !remaining.is_empty(){(if redo{&mut this.redo_stack}else{&mut this.undo_stack}).push(remaining);}
            if !inverse.is_empty(){(if redo{&mut this.undo_stack}else{&mut this.redo_stack}).push(inverse);}
            let message=error.unwrap_or_else(||if !reversible{"Undo complete. Redo is unavailable for Trash restores or overwritten targets.".into()}else if redo{"Redo complete".into()}else{"Undo complete".into()});
            this.activity.push(message.clone());if this.activity.len()>200{this.activity.remove(0);}
            if let Some(op)=&mut this.operation{op.busy=false;op.message=Some(message);}this.power_rows_refresh();this.refresh(cx);cx.notify();
        });}).detach();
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
            paused: Arc::new(AtomicBool::new(false)),
            busy: true,
            message: None,
            show_details: false,
        });
        let job = cx.background_executor().spawn(async move { work(&cancel) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                let message = match result {
                    Ok(undo) => {
                        if !undo.is_empty() {
                            this.redo_stack.clear();
                            this.push_undo(undo);
                        }
                        "Complete".to_string()
                    }
                    Err(error) => error,
                };
                this.activity.push(message.clone());
                if this.activity.len() > 200 {
                    this.activity.remove(0);
                }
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

    pub(super) fn delete_selected_permanently(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_delete_permanent(self.selected_paths(), window, cx);
    }

    pub(super) fn confirm_delete_permanent(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let detail = format!(
            "{} selected item(s) will be deleted permanently. This cannot be undone.",
            paths.len()
        );
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Delete selected items permanently?",
            Some(&detail),
            &[
                gpui::PromptButton::ok("Delete Permanently"),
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
                    let trash_files = jobs::trash_root().join("files");
                    let touches_trash = paths.iter().any(|path| path.starts_with(&trash_files));
                    this.redo_stack.clear();
                    if touches_trash {
                        this.undo_stack.clear();
                    }
                    let trash_info = jobs::trash_root().join("info");
                    this.run_desktop_job("Deleting permanently", window, cx, move |cancel| {
                        for path in &paths {
                            if cancel.load(Ordering::Relaxed) {
                                return Err("Cancelled".into());
                            }
                            crate::filesystem::operations::delete_paths_permanent(
                                std::slice::from_ref(path),
                            )?;
                            if path.starts_with(&trash_files)
                                && let Some(name) = path.file_name()
                            {
                                let info = trash_info
                                    .join(format!("{}.trashinfo", name.to_string_lossy()));
                                if info.exists() {
                                    std::fs::remove_file(info).map_err(|e| e.to_string())?;
                                }
                            }
                        }
                        Ok(Vec::new())
                    });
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
                    this.redo_stack.clear();
                    this.run_desktop_job("Emptying Trash", window, cx, |cancel| {
                        let root = jobs::trash_root();
                        let files_dir = root.join("files");
                        if files_dir.exists() {
                            for entry in std::fs::read_dir(&files_dir).map_err(|e| e.to_string())? {
                                if cancel.load(Ordering::Relaxed) {
                                    return Err("Cancelled".into());
                                }
                                let entry = entry.map_err(|e| e.to_string())?;
                                crate::filesystem::operations::delete_paths_permanent(&[
                                    entry.path()
                                ])?;
                                let info = root.join("info").join(format!(
                                    "{}.trashinfo",
                                    entry.file_name().to_string_lossy()
                                ));
                                if info.exists() {
                                    std::fs::remove_file(info).map_err(|e| e.to_string())?;
                                }
                            }
                        }
                        let info_dir = root.join("info");
                        if info_dir.exists() {
                            for entry in std::fs::read_dir(&info_dir).map_err(|e| e.to_string())? {
                                if cancel.load(Ordering::Relaxed) {
                                    return Err("Cancelled".into());
                                }
                                let entry = entry.map_err(|e| e.to_string())?;
                                let path = entry.path();
                                if path.extension().and_then(|ext| ext.to_str())
                                    == Some("trashinfo")
                                    && path.is_file()
                                {
                                    std::fs::remove_file(path).map_err(|e| e.to_string())?;
                                }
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
        self.open_quick_look_page(1, cx);
    }

    pub(super) fn step_quick_look(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.filtered_indices.len();
        if len == 0 {
            return;
        }
        let current = self.selected_index.unwrap_or(0) as isize;
        let mut idx = (current + delta).rem_euclid(len as isize) as usize;
        for _ in 0..len {
            if self.entry_at(idx).is_some_and(|e| !e.is_directory) {
                self.selected_index = Some(idx);
                if let Some(p) = self.entry_at(idx).map(|e| e.path.clone()) {
                    self.selection.clear();
                    self.selection.insert(p);
                }
                self.open_quick_look_page(1, cx);
                return;
            }
            idx = (idx as isize + delta).rem_euclid(len as isize) as usize;
        }
    }

    pub(super) fn quick_look_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(page) = self.quick_look.as_ref().map(|q| q.page) else {
            return;
        };
        let next = (page as isize + delta).max(1) as usize;
        if next != page {
            self.open_quick_look_page(next, cx);
        }
    }

    fn open_quick_look_page(&mut self, page: usize, cx: &mut Context<Self>) {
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
            metadata: None,
            page,
            cancel: cancel.clone(),
        });
        let check_path = path.clone();
        let work_cancel = cancel.clone();
        let meta_path = path.clone();
        let meta_cancel = cancel.clone();
        let task = cx.background_executor().spawn(async move {
            let preview = desktop::preview_page(&path, kind, page, &work_cancel);
            let metadata = desktop::preview_metadata(&meta_path, kind, &meta_cancel);
            (preview, metadata)
        });
        cx.spawn(async move |view, cx| {
            let (result, metadata) = task.await;
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                if let Some(preview) = &mut this.quick_look
                    && preview.entry.path == check_path
                    && preview.page == page
                {
                    preview.result = Some(result);
                    preview.metadata = metadata;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn load_trash_origins(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async {
            let mut origins = Vec::new();
            let mut roots = vec![jobs::trash_root()];
            if let Ok(mounts) = std::fs::read_to_string("/proc/self/mountinfo") {
                let uid = unsafe { libc::geteuid() };
                for line in mounts.lines() {
                    if let Some(mount) = line.split_whitespace().nth(4) {
                        let base = PathBuf::from(mount.replace("\\040", " "));
                        for candidate in [
                            base.join(format!(".Trash-{uid}")),
                            base.join(".Trash").join(uid.to_string()),
                        ] {
                            if candidate.join("files").is_dir() && !roots.contains(&candidate) {
                                roots.push(candidate);
                            }
                        }
                    }
                }
            }
            for root in roots {
                for entry in std::fs::read_dir(root.join("files"))
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                {
                    let path = entry.path();
                    if let Ok(original) = jobs::original_path(&path) {
                        let date = jobs::deletion_date(&path).unwrap_or_else(|_| "Unknown".into());
                        origins.push((path, original, date));
                    }
                }
            }
            origins
        });
        cx.spawn(async move |view, cx| {
            let origins = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.in_trash() {
                    let origins: Vec<(PathBuf, PathBuf, String)> = origins;
                    this.comfort.trash_dates = origins
                        .iter()
                        .map(|(path, _, date)| (path.clone(), date.clone()))
                        .collect();
                    this.trash_origins = origins
                        .into_iter()
                        .map(|(path, original, _)| (path, original))
                        .collect();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn load_drives(&mut self, cx: &mut Context<Self>) {
        if self.drives_loading {
            return;
        }
        self.drives_loading = true;
        let job = cx.background_executor().spawn(async { desktop::drives() });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                this.drives_loading = false;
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
        let mut system_items = vec![("loc-root", "File System", "hard-drive", PathBuf::from("/"))];
        if let Some(data_dir) = dirs::data_local_dir() {
            system_items.push((
                "place-trash",
                "Trash",
                "trash",
                data_dir.join("Trash/files"),
            ));
        }
        let hidden_count = self
            .drives
            .iter()
            .filter(|drive| drive.is_system_partition())
            .count();
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .pb_1()
                    .child(
                        div()
                            .text_size(px(theme::TEXT_CAPTION))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(theme.text_muted)
                            .child("Locations"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(hidden_count > 0, |row| {
                                row.child(
                                    div()
                                        .id("toggle-system-drives")
                                        .role(Role::Button)
                                        .h(px(18.))
                                        .px_1p5()
                                        .rounded_full()
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .text_size(px(10.))
                                        .text_color(if self.show_system_drives {
                                            theme.accent
                                        } else {
                                            theme.text_muted
                                        })
                                        .when(self.show_system_drives, |d| {
                                            d.bg(theme.sidebar_selected)
                                        })
                                        .hover(|s| {
                                            s.bg(theme.sidebar_hover).text_color(theme.text_primary)
                                        })
                                        .aria_label("Toggle hidden system volumes")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_system_drives = !this.show_system_drives;
                                            cx.notify();
                                        }))
                                        .child(if self.show_system_drives {
                                            "Hide".to_string()
                                        } else {
                                            format!("+{hidden_count}")
                                        }),
                                )
                            })
                            .child(
                                icon_button("refresh-devices", "rotate-cw", false, true, theme)
                                    .size(px(20.))
                                    .aria_label("Refresh drives")
                                    .on_click(cx.listener(|this, _, _, cx| this.load_drives(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .when_some(
                        self.sidebar_hover
                            .and_then(|(section, y)| (section == "loc").then_some(y)),
                        |list, hover_y| {
                            list.child(crate::ui::spring::sidebar_hover_pill(
                                "loc-hover-pill",
                                hover_y,
                                theme,
                            ))
                        },
                    )
                    .children(
                        system_items
                            .into_iter()
                            .map(|(id, label, icon_name, path)| {
                                let is_active = self.current_path == path;
                                let target = path.clone();
                                let theme_selected = theme.sidebar_selected;
                                let row = div().id(ElementId::from(id));
                                let row = if id == "place-trash" {
                                    row.drag_over::<DraggedFile>(move |style, _, _, _| {
                                        style.bg(theme_selected).rounded(px(6.))
                                    })
                                    .drag_over::<gpui::ExternalPaths>(move |style, _, _, _| {
                                        style.bg(theme_selected).rounded(px(6.))
                                    })
                                    .on_drop(cx.listener(
                                        |this, files: &gpui::ExternalPaths, window, cx| {
                                            this.confirm_trash_paths(
                                                files.paths().to_vec(),
                                                window,
                                                cx,
                                            );
                                        },
                                    ))
                                    .on_drop(cx.listener(
                                        |this, file: &DraggedFile, window, cx| {
                                            this.confirm_trash_paths(
                                                file.paths
                                                    .borrow()
                                                    .iter()
                                                    .map(|(path, _)| path.clone())
                                                    .collect(),
                                                window,
                                                cx,
                                            );
                                        },
                                    ))
                                } else {
                                    let element =
                                        Self::folder_drop_target(row, path.clone(), *theme, cx);
                                    Self::spring_open_folder(element, path, cx)
                                };
                                let loc_hover_y = (id == "place-trash") as usize as f32
                                    * (theme::SIDEBAR_ROW_HEIGHT + 2.);
                                row.h(px(theme::SIDEBAR_ROW_HEIGHT))
                                    .px_2()
                                    .rounded(px(6.))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .when(is_active, |d| d.bg(theme.sidebar_selected))
                                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                        if *hovered {
                                            this.sidebar_hover = Some(("loc", loc_hover_y));
                                            cx.notify();
                                        } else if this.sidebar_hover == Some(("loc", loc_hover_y)) {
                                            this.sidebar_hover = None;
                                            cx.notify();
                                        }
                                    }))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.navigate_to(target.clone(), cx);
                                    }))
                                    .child(icon(icon_name, 14.).text_color(if is_active {
                                        theme.accent
                                    } else {
                                        theme.text_muted
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(theme::TEXT_BODY))
                                            .text_color(if is_active {
                                                theme.accent
                                            } else {
                                                theme.text_primary
                                            })
                                            .font_weight(if is_active {
                                                gpui::FontWeight::MEDIUM
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .child(label),
                                    )
                            }),
                    ),
            )
            .children(
                self.drives
                    .iter()
                    .enumerate()
                    .filter(|(_, drive)| self.show_system_drives || !drive.is_system_partition())
                    .map(|(index, drive)| {
                        let device = drive.name.clone();
                        let mount = drive.mount();
                        let target = mount.clone();
                        let can_unmount = drive.can_unmount();
                        let detail = if let Some((used, total)) = drive.usage {
                            let free = total.saturating_sub(used);
                            let pct = ((used as f64 / total.max(1) as f64) * 100.0).round() as u32;
                            format!("{} free · {}%", crate::utils::format_size(free), pct)
                        } else {
                            format!(
                                "{} · {}",
                                crate::utils::format_size(drive.size),
                                if mount.is_some() {
                                    "Mounted"
                                } else {
                                    "Not mounted"
                                }
                            )
                        };
                        let eject_device = device.clone();
                        let label = drive.title();
                        let row = div()
                            .id(("drive", index))
                            .px_2()
                            .py_1p5()
                            .min_h(px(56.))
                            .rounded(px(7.))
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
                                    .text_size(px(theme::TEXT_BODY))
                                    .text_color(theme.text_primary)
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(label)
                                    .child(
                                        div()
                                            .text_size(px(theme::TEXT_CAPTION))
                                            .text_color(theme.text_muted)
                                            .child(detail),
                                    )
                                    .when_some(drive.usage, |col, (used, total)| {
                                        let ratio =
                                            (used as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                                        col.child(
                                            div()
                                                .w_full()
                                                .h(px(3.))
                                                .rounded_full()
                                                .bg(theme.text_faint.opacity(0.25))
                                                .overflow_hidden()
                                                .child(div().h_full().w(gpui::relative(ratio)).bg(
                                                    if ratio > 0.9 {
                                                        gpui::rgb(0xff453a).into()
                                                    } else {
                                                        theme.accent
                                                    },
                                                )),
                                        )
                                    }),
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
                                    icon_button(("unmount", index), "eject", false, true, theme).on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            let eject_device = eject_device.clone();
                                            this.run_desktop_job(
                                                "Ejecting volume",
                                                window,
                                                cx,
                                                move |cancel| {
                                                    desktop::mount_drive(
                                                        &eject_device,
                                                        true,
                                                        cancel,
                                                    )?;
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
                    }),
            )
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
                        .child(icon("nav-globe", 14.).text_color(theme.text_muted))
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
                div()
                    .id("connect-server")
                    .role(Role::Button)
                    .h(px(theme::SIDEBAR_ROW_HEIGHT))
                    .px_2()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.sidebar_hover))
                    .text_size(px(theme::TEXT_BODY))
                    .text_color(theme.text_primary)
                    .child(icon("server", 14.).text_color(theme.text_muted))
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
        let progress = if !op.busy && op.message.is_some() {
            1.0_f32
        } else if op.total > 0 {
            (op.bytes as f32 / op.total as f32).clamp(0.0, 1.0)
        } else if op.count > 0 {
            (op.items as f32 / op.count as f32).clamp(0.0, 1.0)
        } else {
            0.35
        };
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
        } else if op.busy && !op.name.is_empty() {
            op.name.clone()
        } else {
            format!("Elapsed {:.1}s", seconds)
        };
        let detail_row = |label: &'static str, value: String| {
            div()
                .flex()
                .justify_between()
                .items_center()
                .gap_2()
                .text_size(px(11.))
                .child(div().text_color(theme.text_faint).child(label))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.text_primary)
                        .child(value),
                )
        };
        Some(
            div()
                .absolute()
                .right(px(18.))
                .bottom(px(34.))
                .w(px(360.))
                .max_w_full()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .rounded(px(12.))
                .border_1()
                .border_color(theme.surface_border)
                .bg(Hsla {
                    a: 1.,
                    ..theme.card
                })
                .shadow(theme::popover_shadows(theme))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(op.label.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    theme_button("toggle-op-details", ButtonLook::Ghost, theme)
                                        .child(if op.show_details { "Hide" } else { "Details" })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(op) = &mut this.operation {
                                                op.show_details = !op.show_details;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .when(op.busy, |row| {
                                    let is_paused = op.paused.load(Ordering::Relaxed);
                                    row.child(
                                        theme_button("pause-operation", ButtonLook::Ghost, theme)
                                            .child(if is_paused { "Resume" } else { "Pause" })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(op) = &mut this.operation {
                                                    let next = !op.paused.load(Ordering::Relaxed);
                                                    op.paused.store(next, Ordering::Relaxed);
                                                    if !next {
                                                        op.started = Instant::now();
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                    )
                                })
                                .child(
                                    theme_button("cancel-operation", ButtonLook::Ghost, theme)
                                        .child(if op.busy { "Cancel" } else { "Dismiss" })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(op) = &this.operation {
                                                if op.busy {
                                                    op.cancel.store(true, Ordering::Relaxed);
                                                } else {
                                                    this.operation = None;
                                                    this.comfort.retry = None;
                                                    this.comfort.halted = false;
                                                }
                                            }
                                            cx.notify();
                                        })),
                                ),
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
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(theme.text_faint.opacity(0.22))
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(progress))
                                .rounded_full()
                                .bg(theme.accent),
                        ),
                )
                .child(
                    div()
                        .id("operation-detail")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(detail),
                )
                .when(op.show_details, |card| {
                    card.child(
                        div()
                            .pt_1p5()
                            .border_t_1()
                            .border_color(theme.surface_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(!op.name.is_empty(), |col| {
                                col.child(detail_row("Current", op.name.clone()))
                            })
                            .child(detail_row(
                                "Speed",
                                if op.bytes > 0 {
                                    format!("{}/s", crate::utils::format_size(speed as u64))
                                } else {
                                    "—".into()
                                },
                            ))
                            .when(op.total > 0, |col| {
                                col.child(detail_row(
                                    "Transferred",
                                    format!(
                                        "{} / {}",
                                        crate::utils::format_size(op.bytes),
                                        crate::utils::format_size(op.total)
                                    ),
                                ))
                            })
                            .when(op.count > 0, |col| {
                                col.child(detail_row("Items", format!("{} / {}", op.items, op.count)))
                            })
                            .child(detail_row("Elapsed", format!("{:.1}s", seconds))),
                    )
                })
                .when(op.busy && op.count > 0 && !op.show_details, |row| {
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
                                    icon_button("close-quick-look", "cancel-01", false, true, theme)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.quick_look = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(content)
                        .when_some(preview.metadata.clone(), |card, meta| {
                            card.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child(meta),
                            )
                        })
                        .children(if preview.entry.content_type.starts_with("video/") {
                            Some(
                                div().text_size(px(12.)).text_color(theme.text_muted).child(
                                    "Video frame preview · ←/→ switch file · Open File to play",
                                ),
                            )
                        } else if preview.entry.content_type == "application/pdf" {
                            Some(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        theme_button("pdf-prev", ButtonLook::Ghost, theme)
                                            .child("Prev Page")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.quick_look_page(-1, cx)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme.text_muted)
                                            .child(format!(
                                                "PDF · Page {} · ←/→ switch file",
                                                preview.page
                                            )),
                                    )
                                    .child(
                                        theme_button("pdf-next", ButtonLook::Ghost, theme)
                                            .child("Next Page")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.quick_look_page(1, cx)
                                            })),
                                    ),
                            )
                        } else {
                            Some(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child("Use ←/→ to step between files"),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    theme_button("ql-prev-file", ButtonLook::Ghost, theme)
                                        .child("← Previous")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.step_quick_look(-1, cx)
                                        })),
                                )
                                .child(
                                    theme_button("ql-next-file", ButtonLook::Ghost, theme)
                                        .child("Next →")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.step_quick_look(1, cx)
                                        })),
                                )
                                .child(div().flex_1())
                                .child(
                                    theme_button("open-preview-file", ButtonLook::Secondary, theme)
                                        .child("Open File")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_path_with_status(&path, cx);
                                        })),
                                ),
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
            paused: Arc::new(AtomicBool::new(false)),
            busy: true,
            message: None,
            show_details: false,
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
