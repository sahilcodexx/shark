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
        let (cfg, warning) = crate::config::Config::load_with_warning();
        cx.defer(move |app| {
            crate::app::SharkApp::open_browser_window(app, path, None, Vec::new(), cfg, warning);
        });
    }

    pub(super) fn report_external_action(
        &mut self,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.status_message = result.err();
        cx.notify();
    }

    pub(super) fn open_path_with_status(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.report_external_action(operations::open_path(path), cx);
    }

    pub(super) fn open_terminal_with_status(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.report_external_action(operations::open_in_terminal(path), cx);
    }

    pub(super) fn duplicate_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.selected_paths();
        if paths.is_empty() || self.in_trash() {
            return;
        }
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
                    job_cancel,
                    &AtomicBool::new(false),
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

    pub(super) fn render_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (path, position) = self.context_menu.as_ref()?;
        let entry = self.entries.get(
            *self
                .filtered_indices
                .iter()
                .find(|&&i| self.entries[i].path == *path)?,
        )?;
        let theme = self.active_theme;
        let width = px(264.);
        let viewport = window.viewport_size();
        let item = |id, label, symbol| {
            let command = match label {
                "Copy" => Some("Copy"),
                "Cut" => Some("Cut"),
                "Paste" => Some("Paste"),
                "Rename" => Some("Rename"),
                "Properties" => Some("Properties"),
                "Move to Trash" => Some("Trash"),
                "Delete Permanently…" => Some("Delete permanently"),
                "Open in New Tab" => Some("New tab"),
                _ => None,
            };
            let key = command.and_then(|name| {
                comfort::SHORTCUTS
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, default)| {
                        self.comfort
                            .shortcuts
                            .get(name)
                            .map(String::as_str)
                            .unwrap_or(default)
                            .to_owned()
                    })
            });
            theme::menu_item(id, label, symbol, key, true, &theme)
        };
        let open_path = path.clone();
        let info_path = path.clone();
        let copy_path = path.clone();
        let copy_name = entry.name.clone();
        let rename_path = path.clone();
        let terminal_path = path.clone();
        let chooser_path = path.clone();
        let can_open_with = !entry.is_directory;
        let trash_path = path.clone();
        let perm_path = path.clone();
        let in_trash =
            dirs::data_local_dir().is_some_and(|data| path.starts_with(data.join("Trash/files")));
        let browse_path = path.clone();
        let can_extract =
            self.selection.len() == 1 && desktop::is_archive_path(&entry.path, entry.content_type);
        let can_rename = self.selection.len() == 1
            && !in_trash
            && path.file_name().is_some_and(|name| name.to_str().is_some());
        let has_clip = self.file_clipboard.is_some() && !in_trash;
        let can_style_folder = entry.is_directory && !in_trash;
        let rows = 15
            + usize::from(!in_trash) * 2
            + usize::from(can_extract)
            + usize::from(can_open_with)
            + usize::from(can_rename)
            + usize::from(has_clip)
            + usize::from(can_style_folder)
            - usize::from(in_trash);
        let sep = || div().h(px(1.)).my_1().mx_1().bg(theme.surface_border);
        let menu_left = if position.x + width + px(8.) > viewport.width {
            (position.x - width).max(px(8.))
        } else {
            position.x.max(px(8.))
        };
        let height = px(rows as f32 * 32. + 36.);

        Some(
            div()
                .id("file-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .child(
                    div()
                        .id("file-context-menu")
                        .absolute()
                        .occlude()
                        .left(menu_left)
                        .w(width)
                        .max_h((viewport.height - px(16.)).max(px(30.)))
                        .overflow_y_scroll()
                        .p(px(6.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .shadow(theme::popover_shadows(&theme))
                        .text_size(px(13.))
                        .text_color(theme.text_primary)
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.context_menu = None;
                            cx.notify();
                        }))
                        .child(item("file-menu-copy", "Copy", "copy").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.context_menu = None;
                                this.copy_selection(false, cx);
                            },
                        )))
                        .when(!in_trash, |menu| {
                            menu.child(item("file-menu-cut", "Cut", "copy").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.copy_selection(true, cx);
                                },
                            )))
                        })
                        .when(!in_trash, |menu| {
                            menu.child(item("file-menu-paste", "Paste", "folder").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.context_menu = None;
                                    this.paste_selection(window, cx);
                                }),
                            ))
                        })
                        .when(!in_trash, |menu| {
                            menu.child(item("file-menu-duplicate", "Duplicate", "copy").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.context_menu = None;
                                    this.duplicate_selected(window, cx);
                                }),
                            ))
                        })
                        .when(has_clip, |menu| {
                            menu.child(
                                item("file-menu-paste-link", "Paste as Link", "link").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.context_menu = None;
                                        this.paste_as_link(window, cx);
                                    }),
                                ),
                            )
                        })
                        .child(sep())
                        .when(can_style_folder, |menu| {
                            let color_path = path.clone();
                            let active_color = self
                                .productivity
                                .folders
                                .get(path)
                                .map(|s| s.color.as_str())
                                .unwrap_or("blue");
                            menu.child(
                                div()
                                    .id("file-menu-folder-colors")
                                    .h(px(34.))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                theme::icon("palette", 14.)
                                                    .text_color(theme.text_muted),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(theme::TEXT_BODY))
                                                    .text_color(theme.text_primary)
                                                    .child("Folder Color"),
                                            ),
                                    )
                                    .child(
                                        div().flex().items_center().gap_1p5().children(
                                            Self::FOLDER_COLORS.into_iter().map(
                                                |(name, hex, _)| {
                                                    let is_active =
                                                        active_color.eq_ignore_ascii_case(name);
                                                    let p = color_path.clone();
                                                    div()
                                                        .id(("fcolor", hex))
                                                        .role(Role::Button)
                                                        .aria_label(format!(
                                                            "Set folder color to {name}"
                                                        ))
                                                        .size(px(16.))
                                                        .rounded_full()
                                                        .cursor_pointer()
                                                        .bg(gpui::rgb(hex))
                                                        .border_2()
                                                        .border_color(if is_active {
                                                            theme.text_primary
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .hover(|s| s.opacity(0.82))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.context_menu = None;
                                                                this.set_folder_color(
                                                                    p.clone(),
                                                                    name,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                },
                                            ),
                                        ),
                                    ),
                            )
                        })
                        .child(item("file-menu-tab", "Open in New Tab", "folder").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.context_menu = None;
                                if let Some(entry) =
                                    this.selected_index.and_then(|i| this.entry_at(i))
                                {
                                    let path = if entry.is_directory {
                                        entry.path.clone()
                                    } else {
                                        this.current_path.clone()
                                    };
                                    this.new_tab(path, cx);
                                }
                            }),
                        ))
                        .child(item("file-menu-preview", "Quick Look", "eye").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.context_menu = None;
                                this.open_quick_look(cx);
                            }),
                        ))
                        .when(!in_trash, |menu| {
                            menu.child(
                                item("file-menu-zip", "Compress to ZIP", "archive").on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.context_menu = None;
                                        this.archive_selected(false, window, cx);
                                    }),
                                ),
                            )
                            .when(can_extract, |menu| {
                                menu.child(
                                    item("file-menu-extract", "Extract Archive", "archive")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.context_menu = None;
                                            this.archive_selected(true, window, cx);
                                        })),
                                )
                            })
                        })
                        .when(in_trash, |menu| {
                            menu.child(item("file-menu-restore", "Restore", "rotate-ccw").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.context_menu = None;
                                    this.restore_selected(window, cx);
                                }),
                            ))
                        })
                        .child(sep())
                        .child(item("file-menu-open", "Open", "external-link").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                this.selected_index = this
                                    .filtered_indices
                                    .iter()
                                    .position(|&i| this.entries[i].path == open_path);
                                this.open_selected(cx);
                                cx.notify();
                            }),
                        ))
                        .when(can_extract, |menu| {
                            menu.child(
                                item("file-menu-browse-archive", "Browse Archive…", "archive")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_inspection(
                                            InspectKind::Archive,
                                            Some(browse_path.clone()),
                                            cx,
                                        )
                                    })),
                            )
                        })
                        .when(can_open_with, |menu| {
                            menu.child(
                                item("file-menu-open-with", "Open With…", "app-window").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.context_menu = None;
                                        this.open_apps(chooser_path.clone(), cx);
                                        cx.notify();
                                    }),
                                ),
                            )
                        })
                        .when(can_rename, |menu| {
                            menu.child(item("file-menu-rename", "Rename…", "pencil").on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.context_menu = None;
                                    this.begin_rename(rename_path.clone(), window, cx);
                                }),
                            ))
                        })
                        .child(sep())
                        .child(item("file-menu-copy-name", "Copy Name", "copy").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    copy_name.clone(),
                                ));
                                cx.notify();
                            }),
                        ))
                        .child(item("file-menu-copy-path", "Copy Path", "copy").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    copy_path.to_string_lossy().into_owned(),
                                ));
                                cx.notify();
                            }),
                        ))
                        .child(
                            item("file-menu-terminal", "Open in Terminal", "nav-terminal")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.open_terminal_with_status(&terminal_path, cx);
                                })),
                        )
                        .child(sep())
                        .when(!in_trash, |menu| {
                            menu.child(item("file-menu-trash", "Move to Trash", "trash").on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.context_menu = None;
                                    this.confirm_trash(trash_path.clone(), window, cx);
                                }),
                            ))
                        })
                        .child(
                            item("file-menu-delete-permanent", "Delete Permanently…", "trash")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.context_menu = None;
                                    if !this.selection.contains(&perm_path) {
                                        this.selection.clear();
                                        this.selection.insert(perm_path.clone());
                                    }
                                    this.delete_selected_permanently(window, cx);
                                })),
                        )
                        .child(
                            item("file-menu-properties", "Properties", "sliders").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.selected_index = this
                                        .filtered_indices
                                        .iter()
                                        .position(|&i| this.entries[i].path == info_path);
                                    this.toggle_inspector(cx);
                                }),
                            ),
                        )
                        .with_animation(
                            ("file-menu-enter", self.popover_epoch),
                            crate::ui::spring::SPRING_SILKY.into_animation(200),
                            {
                                let top_y = f32::from(
                                    position
                                        .y
                                        .min((viewport.height - height - px(8.)).max(px(0.))),
                                );
                                move |menu, progress| {
                                    menu.top(px(top_y - 6. * (1. - progress)))
                                        .opacity(progress.clamp(0., 1.))
                                }
                            },
                        ),
                )
                .into_any_element(),
        )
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
        let sort_glyph = |sort| {
            if self.sort_by != sort {
                ""
            } else if self.sort_reversed {
                "nav-arrow-down"
            } else {
                "nav-arrow-up"
            }
        };
        let top_y = f32::from(
            position
                .y
                .min((viewport.height - height - px(8.)).max(px(0.))),
        );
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
                        .left(
                            position
                                .x
                                .min((viewport.width - width - px(8.)).max(px(0.))),
                        )
                        .w(width)
                        .p(px(6.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(theme.surface_border)
                        .bg(Hsla {
                            a: 1.,
                            ..theme.card
                        })
                        .shadow(theme::popover_shadows(&theme))
                        .text_size(px(13.))
                        .text_color(theme.text_primary)
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.folder_menu = None;
                            cx.notify();
                        }))
                        .when(!in_trash, |m| {
                            m.child(
                                item("fmenu-new-folder", "New Folder", "folder-01").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.folder_menu = None;
                                        this.create_new_folder(cx);
                                    }),
                                ),
                            )
                            .child(
                                item("fmenu-new-file", "New File…", "nav-documents").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.folder_menu = None;
                                        this.open_power(PowerKind::NewFile, cx);
                                    }),
                                ),
                            )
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
                                this.selected_index =
                                    (!this.filtered_indices.is_empty()).then_some(0);
                                cx.notify();
                            }),
                        ))
                        .child(
                            item("fmenu-sort-name", "Sort by Name", sort_glyph(SortBy::Name))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.toggle_sort(SortBy::Name, cx);
                                })),
                        )
                        .child(
                            item("fmenu-sort-size", "Sort by Size", sort_glyph(SortBy::Size))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.toggle_sort(SortBy::Size, cx);
                                })),
                        )
                        .child(
                            item(
                                "fmenu-sort-mod",
                                "Sort by Modified",
                                sort_glyph(SortBy::Modified),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.folder_menu = None;
                                this.toggle_sort(SortBy::Modified, cx);
                            })),
                        )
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
                        .child(
                            item("fmenu-terminal", "Open in Terminal", "nav-terminal").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.open_terminal_with_status(&current, cx);
                                }),
                            ),
                        )
                        .child(
                            item("fmenu-window", "Open in New Window", "external-link").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.open_new_window(win_path.clone(), cx);
                                }),
                            ),
                        )
                        .child(
                            item("fmenu-refresh", "Refresh", "rotate-cw").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.refresh(cx);
                                },
                            )),
                        )
                        .child(
                            item("fmenu-props", "Folder Properties", "sliders").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.folder_menu = None;
                                    this.selected_index = None;
                                    this.selection.clear();
                                    this.toggle_inspector(cx);
                                }),
                            ),
                        )
                        .with_animation(
                            ("folder-menu-enter", epoch),
                            crate::ui::spring::SPRING_SILKY.into_animation(200),
                            move |menu, progress| {
                                menu.top(px(top_y - 6. * (1. - progress)))
                                    .opacity(progress.clamp(0., 1.))
                            },
                        ),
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
