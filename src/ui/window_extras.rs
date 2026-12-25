//! Everyday browser actions extracted to keep `window.rs` compact.
use super::*;
use crate::filesystem::{journal, operations, watcher::FolderWatcher};

impl MainWindow {
    pub fn apply_launch_args(
        &mut self,
        initial_select: Option<PathBuf>,
        extra_tabs: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = initial_select {
            self.selection.clear();
            self.selection.insert(target.clone());
            self.selected_index = self
                .filtered_indices
                .iter()
                .position(|&i| self.entries[i].path == target);
            self.pending_select = Some(target);
        }
        for tab_path in extra_tabs {
            self.tabs.push(Tab {
                history: NavigationHistory::new(tab_path.clone()),
                path: tab_path,
                selection: BTreeSet::new(),
                scroll: UniformListScrollHandle::new(),
            });
        }
        cx.notify();
    }

    pub(super) fn start_watcher(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.watcher = None;
        if path.starts_with(jobs::trash_root()) {
            return;
        }
        let (tx, rx) = async_channel::bounded(4);
        let watcher = FolderWatcher::watch(path, tx);
        let watched = path.to_path_buf();
        if watcher.is_some() {
            self.watcher = watcher;
            cx.spawn(async move |view, cx| {
                while rx.recv().await.is_ok() {
                    let keep = view.update(cx, |this, cx| {
                        if this.current_path == watched {
                            this.refresh(cx);
                            true
                        } else {
                            false
                        }
                    });
                    if !matches!(keep, Ok(true)) {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    pub(super) fn open_new_window(&self, path: PathBuf, cx: &mut Context<Self>) {
        let cfg = crate::config::Config::load();
        cx.defer(move |app| {
            crate::app::SharkApp::open_browser_window(app, path, None, Vec::new(), cfg, None);
        });
    }

    pub(super) fn duplicate_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() || self.in_trash() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let plans: Vec<jobs::Transfer> = paths
            .into_iter()
            .filter_map(|source| {
                let parent = source.parent()?;
                let name = source.file_name()?.to_string_lossy().into_owned();
                let target = operations::get_unique_path(parent, &name);
                Some(jobs::Transfer {
                    source,
                    target,
                    collision: jobs::Collision::KeepBoth,
                })
            })
            .collect();
        if plans.is_empty() {
            return;
        }
        self.run_desktop_job("Duplicating items", window, cx, move |job_cancel| {
            let mut errs = Vec::new();
            for plan in plans {
                if job_cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let err = std::cell::RefCell::new(None);
                jobs::run_pausable(
                    vec![plan],
                    false,
                    Arc::new(AtomicBool::new(false)),
                    cancel.clone(),
                    |event| {
                        if let jobs::Event::Done { errors, .. } = event
                            && !errors.is_empty()
                        {
                            *err.borrow_mut() = Some(errors.join("\n"));
                        }
                    },
                );
                if let Some(msg) = err.into_inner() {
                    errs.push(msg);
                }
            }
            if errs.is_empty() {
                Ok(Vec::new())
            } else {
                Err(errs.join("\n"))
            }
        });
    }

    pub(super) fn paste_as_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((sources, _)) = self.file_clipboard.clone() else {
            return;
        };
        if sources.is_empty() || self.in_trash() {
            return;
        }
        let destination = self.current_path.clone();
        self.run_desktop_job("Creating symbolic links", window, cx, move |cancel| {
            for source in sources {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let Some(name) = source.file_name() else {
                    continue;
                };
                let target = operations::get_unique_path(&destination, &name.to_string_lossy());
                std::os::unix::fs::symlink(&source, &target).map_err(|e| e.to_string())?;
            }
            Ok(Vec::new())
        });
    }

    pub(super) fn toggle_tree_dir(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.expanded_dirs.remove(&path) {
            self.tree_children.remove(&path);
            cx.notify();
            return;
        }
        self.expanded_dirs.insert(path.clone());
        let show_hidden = self.show_hidden;
        let check = path.clone();
        let job = cx.background_executor().spawn(async move {
            let entries = std::fs::read_dir(&path)
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .filter_map(|e| FileEntry::from_dir_entry(&e).ok())
                .filter(|e| show_hidden || !e.is_hidden)
                .collect::<Vec<_>>();
            Ok::<_, String>(entries)
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                if let Ok(mut children) = result
                    && this.expanded_dirs.contains(&check)
                {
                    children.sort_by(|a, b| {
                        Self::compare_browser_entries(
                            a,
                            b,
                            this.sort_by,
                            this.sort_reversed,
                            this.sort_folders_first,
                            &this.folder_sizes,
                        )
                    });
                    this.tree_children.insert(check, children);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn build_visible_list_rows(&self) -> Vec<(FileEntry, usize)> {
        let mut out = Vec::with_capacity(self.filtered_indices.len());
        fn push_tree(
            entry: &FileEntry,
            depth: usize,
            expanded: &BTreeSet<PathBuf>,
            children: &std::collections::BTreeMap<PathBuf, Vec<FileEntry>>,
            out: &mut Vec<(FileEntry, usize)>,
        ) {
            out.push((entry.clone(), depth));
            if entry.is_directory
                && depth < 4
                && expanded.contains(&entry.path)
                && let Some(sub) = children.get(&entry.path)
            {
                for child in sub {
                    push_tree(child, depth + 1, expanded, children, out);
                }
            }
        }
        for &idx in &self.filtered_indices {
            push_tree(
                &self.entries[idx],
                0,
                &self.expanded_dirs,
                &self.tree_children,
                &mut out,
            );
        }
        out
    }

    pub(super) fn render_folder_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let position = self.folder_menu?;
        let theme = self.active_theme;
        let width = px(244.);
        let viewport = window.viewport_size();
        let height = px(13. * 32. + 12.);
        let item = |id, label, symbol| theme::menu_item(id, label, symbol, None, true, &theme);
        let in_trash = self.in_trash();
        let has_clip = self.file_clipboard.is_some();
        let current = self.current_path.clone();
        let win_path = self.current_path.clone();
        let top_y = f32::from(position.y.min((viewport.height - height - px(8.)).max(px(0.))));
        let epoch = self.popover_epoch;
        Some(
            div()
                .id("folder-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .child(
                    div()
                        .id("folder-context-menu")
                        .absolute()
                        .occlude()
                        .left(position.x.min((viewport.width - width - px(8.)).max(px(0.))))
                        .w(width)
                        .p(px(6.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .shadow(theme::floating_panel_shadows(&theme))
                        .text_size(px(13.))
                        .text_color(theme.text_primary)
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.folder_menu = None;
                            cx.notify();
                        }))
                        .when(!in_trash, |m| {
                            m.child(item("fmenu-new-folder", "New Folder", "folder-01").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.create_new_folder(cx);
                                }),
                            ))
                            .child(item("fmenu-new-file", "New File…", "nav-documents").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.open_power(PowerKind::NewFile, cx);
                                }),
                            ))
                            .child(item("fmenu-paste", "Paste", "copy").on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.folder_menu = None;
                                    this.paste_selection(window, cx);
                                },
                            )))
                            .when(has_clip, |m| {
                                m.child(item("fmenu-paste-link", "Paste as Link", "link").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.folder_menu = None;
                                        this.paste_as_link(window, cx);
                                    }),
                                ))
                            })
                        })
                        .child(item("fmenu-select-all", "Select All", "check-hi").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.selection = this
                                    .filtered_indices
                                    .iter()
                                    .map(|&i| this.entries[i].path.clone())
                                    .collect();
                                this.selected_index = (!this.filtered_indices.is_empty()).then_some(0);
                                cx.notify();
                            }),
                        ))
                        .child(item("fmenu-sort-name", "Sort by Name", "chevron-down-hi").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.toggle_sort(SortBy::Name, cx);
                            }),
                        ))
                        .child(item("fmenu-sort-size", "Sort by Size", "chevron-down-hi").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.toggle_sort(SortBy::Size, cx);
                            }),
                        ))
                        .child(item("fmenu-sort-mod", "Sort by Modified", "chevron-down-hi").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.toggle_sort(SortBy::Modified, cx);
                            }),
                        ))
                        .child(
                            item(
                                "fmenu-view",
                                if self.view_mode == ViewMode::Grid {
                                    "Switch to List View"
                                } else {
                                    "Switch to Grid View"
                                },
                                "app-window",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                let next = if this.view_mode == ViewMode::Grid {
                                    ViewMode::List
                                } else {
                                    ViewMode::Grid
                                };
                                this.set_view_mode(next, cx);
                            })),
                        )
                        .child(
                            item(
                                "fmenu-hidden",
                                if self.show_hidden {
                                    "Hide Hidden Files"
                                } else {
                                    "Show Hidden Files"
                                },
                                "eye",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.toggle_hidden(cx);
                            })),
                        )
                        .child(item("fmenu-terminal", "Open in Terminal", "nav-terminal").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.folder_menu = None;
                                open_in_terminal(&current);
                                cx.notify();
                            }),
                        ))
                        .child(item("fmenu-window", "Open in New Window", "external-link").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.folder_menu = None;
                                this.open_new_window(win_path.clone(), cx);
                            }),
                        ))
                        .child(item("fmenu-refresh", "Refresh", "rotate-cw").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.refresh(cx);
                            }),
                        ))
                        .child(item("fmenu-props", "Folder Properties", "sliders").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.selected_index = None;
                                this.selection.clear();
                                this.toggle_inspector(cx);
                            }),
                        ))
                        .with_animation(
                            ("folder-menu-enter", epoch),
                            crate::ui::spring::SPRING_SILKY.into_animation(200),
                            move |menu, progress| {
                                menu.top(px(top_y - 6. * (1. - progress)))
                                    .opacity(progress.clamp(0., 1.))
                            },
                        )
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_journal_banner(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.journal_pending.is_empty() {
            return None;
        }
        let count = self.journal_pending.len();
        Some(
            div()
                .flex_shrink_0()
                .px_3()
                .py_2()
                .bg(theme.card)
                .border_b_1()
                .border_color(theme.surface_border)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .text_size(px(12.))
                .text_color(theme.text_primary)
                .child(format!("{count} interrupted transfer batch(es) found."))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            theme_button("resume-journal", ButtonLook::Secondary, theme)
                                .child("Resume")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let pending = std::mem::take(&mut this.journal_pending);
                                    journal::clear();
                                    for entry in pending {
                                        this.start_transfer(
                                            entry.paths,
                                            entry.destination,
                                            entry.moving,
                                            window,
                                            cx,
                                        );
                                    }
                                })),
                        )
                        .child(
                            theme_button("discard-journal", ButtonLook::Ghost, theme)
                                .child("Discard")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.journal_pending.clear();
                                    journal::clear();
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    pub(super) fn apply_pending_select(&mut self) {
        if let Some(target) = self.pending_select.take()
            && let Some(pos) = self
                .filtered_indices
                .iter()
                .position(|&i| self.entries[i].path == target)
        {
            self.selected_index = Some(pos);
            self.selection.clear();
            self.selection.insert(target);
        }
    }
}
