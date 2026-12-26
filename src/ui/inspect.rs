//! Read-only archive, folder comparison and checksum panels.
use super::*;
use crate::filesystem::{desktop::ArchiveMember, inspect as backend};
use std::{collections::BTreeMap, time::Instant};

#[derive(Clone, Copy)]
pub(super) enum InspectKind {
    Archive,
    Compare,
    Checksum,
}
#[derive(Clone)]
struct InspectRow {
    name: String,
    detail: String,
    target: PathBuf,
    folder: bool,
}
pub(super) struct Inspection {
    kind: InspectKind,
    fields: Vec<String>,
    native: Vec<PathBuf>,
    focused: usize,
    select_all: bool,
    contents: bool,
    show_all: bool,
    query: String,
    prefix: PathBuf,
    selected_member: Option<PathBuf>,
    members: Vec<ArchiveMember>,
    differences: Vec<backend::Difference>,
    rows: Vec<InspectRow>,
    digest: Option<String>,
    verification: Option<bool>,
    busy: bool,
    loaded: bool,
    error: Option<String>,
    progress: String,
    cancel: Arc<AtomicBool>,
    scroll: UniformListScrollHandle,
}
impl Drop for Inspection {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Inspection {
    fn path(&self, index: usize) -> PathBuf {
        if self
            .native
            .get(index)
            .is_some_and(|p| p.to_string_lossy() == self.fields[index])
        {
            self.native[index].clone()
        } else {
            PathBuf::from(self.fields[index].trim())
        }
    }
    fn rebuild(&mut self) {
        let query = self.query.to_lowercase();
        self.rows = match self.kind {
            InspectKind::Archive => {
                let mut children = BTreeMap::<PathBuf, bool>::new();
                for member in &self.members {
                    let Ok(relative) = member.path.strip_prefix(&self.prefix) else {
                        continue;
                    };
                    let Some(first) = relative.components().next() else {
                        continue;
                    };
                    let child = self.prefix.join(first.as_os_str());
                    let directory = relative.components().count() > 1 || member.directory;
                    children
                        .entry(child)
                        .and_modify(|folder| *folder |= directory)
                        .or_insert(directory);
                }
                let mut rows = children
                    .into_iter()
                    .filter_map(|(path, folder)| {
                        let name = path.file_name()?.to_string_lossy().into_owned();
                        name.to_lowercase().contains(&query).then_some(InspectRow {
                            name,
                            detail: if folder { "Folder" } else { "File" }.into(),
                            target: path,
                            folder,
                        })
                    })
                    .collect::<Vec<_>>();
                rows.sort_by(|a, b| {
                    b.folder
                        .cmp(&a.folder)
                        .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
                rows
            }
            InspectKind::Compare => self
                .differences
                .iter()
                .filter(|d| {
                    (self.show_all || d.different || d.status.starts_with("Same size"))
                        && d.relative.to_string_lossy().to_lowercase().contains(&query)
                })
                .map(|d| InspectRow {
                    name: if d.relative.as_os_str().is_empty() {
                        "(folder root)".into()
                    } else {
                        d.relative.to_string_lossy().into_owned()
                    },
                    detail: d.status.clone(),
                    target: d.target.clone(),
                    folder: false,
                })
                .collect(),
            InspectKind::Checksum => Vec::new(),
        };
        self.scroll = UniformListScrollHandle::new();
    }
}
enum ResultData {
    Archive(Vec<ArchiveMember>),
    Compare(Vec<backend::Difference>),
    Checksum(String, Option<bool>),
}
enum Notice {
    Progress(String),
    Done(Result<ResultData, String>),
}

impl MainWindow {
    pub(super) fn open_inspection(
        &mut self,
        kind: InspectKind,
        explicit: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selected_paths();
        let native = match kind {
            InspectKind::Compare => {
                let folders = selected
                    .iter()
                    .filter(|p| p.is_dir())
                    .cloned()
                    .collect::<Vec<_>>();
                if folders.len() == 2 {
                    folders
                } else {
                    vec![
                        self.current_path.clone(),
                        self.other_pane
                            .as_ref()
                            .map(|p| p.path.clone())
                            .unwrap_or_default(),
                    ]
                }
            }
            _ => vec![
                explicit
                    .or_else(|| (selected.len() == 1).then(|| selected[0].clone()))
                    .unwrap_or_default(),
            ],
        };
        let mut fields = native
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        if matches!(kind, InspectKind::Checksum) {
            fields.push(String::new());
        }
        let auto = !fields[0].is_empty()
            && (!matches!(kind, InspectKind::Compare) || !fields[1].is_empty());
        self.close_properties();
        self.show_browser_tools = false;
        self.context_menu = None;
        self.comfort.panel = None;
        self.inspection = Some(Inspection {
            kind,
            fields,
            native,
            focused: 0,
            select_all: false,
            contents: false,
            show_all: false,
            query: String::new(),
            prefix: PathBuf::new(),
            selected_member: None,
            members: Vec::new(),
            differences: Vec::new(),
            rows: Vec::new(),
            digest: None,
            verification: None,
            busy: false,
            loaded: false,
            error: None,
            progress: "Ready".into(),
            cancel: Arc::new(AtomicBool::new(false)),
            scroll: UniformListScrollHandle::new(),
        });
        if auto {
            self.run_inspection(cx);
        }
        cx.notify();
    }
    fn run_inspection(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.inspection else {
            return;
        };
        if panel.busy {
            panel.cancel.store(true, Ordering::Relaxed);
            panel.progress = "Cancelling…".into();
            cx.notify();
            return;
        }
        if panel.fields[0].trim().is_empty() {
            panel.error = Some("Enter a file or folder path".into());
            cx.notify();
            return;
        }
        let expected =
            if matches!(panel.kind, InspectKind::Checksum) && !panel.fields[1].trim().is_empty() {
                match backend::expected_checksum(&panel.fields[1]) {
                    Ok(value) => Some(value),
                    Err(error) => {
                        panel.error = Some(error);
                        cx.notify();
                        return;
                    }
                }
            } else {
                None
            };
        if matches!(panel.kind, InspectKind::Compare) && panel.fields[1].trim().is_empty() {
            panel.error = Some("Enter the second folder path".into());
            cx.notify();
            return;
        }
        let kind = panel.kind;
        let path = panel.path(0);
        let right = if matches!(kind, InspectKind::Compare) {
            panel.path(1)
        } else {
            PathBuf::new()
        };
        let contents = panel.contents;
        panel.cancel.store(true, Ordering::Relaxed);
        panel.cancel = Arc::new(AtomicBool::new(false));
        let cancel = panel.cancel.clone();
        let check = cancel.clone();
        panel.busy = true;
        panel.loaded = false;
        panel.error = None;
        panel.digest = None;
        panel.verification = None;
        panel.rows.clear();
        panel.members.clear();
        panel.differences.clear();
        panel.prefix.clear();
        panel.progress = "Reading…".into();
        let (send, receive) = async_channel::bounded(4);
        cx.background_executor()
            .spawn(async move {
                let mut last = Instant::now();
                let result = match kind {
                    InspectKind::Archive => {
                        crate::filesystem::desktop::archive_members(&path, &cancel)
                            .map(ResultData::Archive)
                    }
                    InspectKind::Compare => {
                        backend::compare(&path, &right, contents, &cancel, |done, total| {
                            if last.elapsed().as_millis() >= 100 || done == total {
                                let _ = send.try_send(Notice::Progress(format!(
                                    "Comparing {done} of {total} entries"
                                )));
                                last = Instant::now();
                            }
                        })
                        .map(ResultData::Compare)
                    }
                    InspectKind::Checksum => backend::checksum(&path, &cancel, |done, total| {
                        let _ = send.try_send(Notice::Progress(format!(
                            "{} / {}",
                            crate::utils::format_size(done),
                            crate::utils::format_size(total)
                        )));
                    })
                    .map(|digest| {
                        let verified = expected.map(|expected| expected == digest);
                        ResultData::Checksum(digest, verified)
                    }),
                };
                let _ = send.send_blocking(Notice::Done(result));
            })
            .detach();
        cx.spawn(async move |view, cx| {
            while let Ok(notice) = receive.recv().await {
                let finished = matches!(&notice, Notice::Done(_));
                if view
                    .update(cx, |this, cx| {
                        let Some(panel) = this
                            .inspection
                            .as_mut()
                            .filter(|p| Arc::ptr_eq(&p.cancel, &check))
                        else {
                            return;
                        };
                        match notice {
                            Notice::Progress(progress) => panel.progress = progress,
                            Notice::Done(result) => {
                                panel.busy = false;
                                panel.loaded = result.is_ok();
                                match result {
                                    Ok(ResultData::Archive(members)) => {
                                        panel.progress =
                                            format!("{} archive entries", members.len());
                                        panel.members = members;
                                        panel.rebuild();
                                    }
                                    Ok(ResultData::Compare(rows)) => {
                                        panel.progress = format!("{} entries checked", rows.len());
                                        panel.differences = rows;
                                        panel.rebuild();
                                    }
                                    Ok(ResultData::Checksum(digest, verified)) => {
                                        panel.digest = Some(digest);
                                        panel.verification = verified;
                                        panel.progress = match verified {
                                            Some(true) => "SHA-256 matches",
                                            Some(false) => "SHA-256 does not match",
                                            None => "SHA-256 calculated",
                                        }
                                        .into();
                                    }
                                    Err(error) => panel.error = Some(error),
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                if finished {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn inspection_keys(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(panel) = &mut self.inspection else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "escape" {
            self.inspection = None;
            cx.notify();
            return true;
        }
        if panel.busy {
            return true;
        }
        if key == "enter" {
            self.run_inspection(cx);
            return true;
        }
        if modifiers.control && key == "a" {
            panel.select_all = true;
            cx.notify();
            return true;
        }
        let mut text = None;
        if modifiers.control && key == "v" {
            text = cx.read_from_clipboard().and_then(|item| item.text());
        } else if !modifiers.control && !modifiers.alt {
            text = event.keystroke.key_char.clone();
        }
        let fields = panel.fields.len();
        let target = if panel.focused < fields {
            &mut panel.fields[panel.focused]
        } else {
            &mut panel.query
        };
        let edited = key == "backspace" || text.is_some();
        if key == "backspace" {
            if std::mem::take(&mut panel.select_all) {
                target.clear();
            } else {
                target.pop();
            }
        } else if let Some(text) = text {
            if std::mem::take(&mut panel.select_all) {
                target.clear();
            }
            target.push_str(&text);
        }
        if edited {
            panel.error = None;
            if panel.focused == fields {
                panel.rebuild();
            } else if matches!(panel.kind, InspectKind::Checksum) && panel.focused == 1 {
                panel.verification = None;
                panel.progress = "Expected value changed; choose Verify".into();
            } else {
                panel.loaded = false;
                panel.rows.clear();
                panel.members.clear();
                panel.differences.clear();
                panel.digest = None;
                panel.verification = None;
                panel.progress = "Ready".into();
            }
        }
        cx.notify();
        true
    }
    fn inspection_rows(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = self.active_theme;
        let Some(panel) = &self.inspection else {
            return Vec::new();
        };
        let archive = matches!(panel.kind, InspectKind::Archive);
        range
            .filter_map(|index| panel.rows.get(index).cloned().map(|row| (index, row)))
            .map(|(index, row)| {
                let target = row.target.clone();
                div()
                    .id(("inspection-row", index))
                    .role(gpui::Role::Button)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|style| style.border_2().border_color(theme.accent))
                    .h(px(38.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.button_hover))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.text_primary)
                            .child(row.name),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .child(row.detail),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.comfort.panel_focus.as_ref().unwrap().focus(window, cx);
                        if archive {
                            if row.folder {
                                if let Some(panel) = &mut this.inspection {
                                    panel.prefix = target.clone();
                                    panel.query.clear();
                                    panel.rebuild();
                                    cx.notify();
                                }
                            } else if let Some(panel) = &mut this.inspection {
                                panel.selected_member = Some(target.clone());
                                panel.progress = format!("Member: {}", target.display());
                                cx.notify();
                            }
                        } else {
                            this.inspection = None;
                            this.navigate_to(target.parent().unwrap_or(&target).to_owned(), cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }
    pub(super) fn render_inspection(
        &self,
        theme: &theme::ThemeColors,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let panel = self.inspection.as_ref()?;
        let title = match panel.kind {
            InspectKind::Archive => "Archive Browser",
            InspectKind::Compare => "Compare Folders",
            InspectKind::Checksum => "SHA-256 Checksum",
        };
        let labels = match panel.kind {
            InspectKind::Archive => vec!["Archive file"],
            InspectKind::Compare => vec!["Left folder", "Right folder"],
            InspectKind::Checksum => vec!["File", "Expected SHA-256 (optional)"],
        };
        let mut content = div()
            .id("inspection-form")
            .max_h(px((self.window_size.1 as f32 - 180.).max(100.)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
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
                            .id(("inspection-field", index))
                            .focusable()
                            .tab_stop(true)
                            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                                if let Some(panel) = &mut this.inspection {
                                    if panel.focused != index {
                                        panel.focused = index;
                                        panel.select_all = false;
                                    }
                                }
                                if event.keystroke.key != "tab" {
                                    this.inspection_keys(event, cx);
                                    cx.stop_propagation();
                                }
                            }))
                            .role(gpui::Role::TextInput)
                            .aria_label(label)
                            .min_h(px(32.))
                            .p_2()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if panel.focused == index {
                                theme.accent
                            } else {
                                theme.search_border
                            })
                            .bg(theme.search_fill)
                            .child(div().truncate().child(format!(
                                "{}{}",
                                panel.fields[index],
                                if panel.focused == index { "|" } else { "" }
                            )))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(panel) = &mut this.inspection {
                                    panel.focused = index;
                                    panel.select_all = false;
                                }
                                cx.notify();
                            })),
                    )
            }));
        if matches!(panel.kind, InspectKind::Compare) {
            content=content.child(theme_button("compare-contents",ButtonLook::Secondary,theme).child(format!("{} Verify file contents",if panel.contents{"☑"}else{"☐"})).on_click(cx.listener(|this,_,_,cx|{
                if let Some(panel)=&mut this.inspection{if !panel.busy{panel.contents=!panel.contents;panel.loaded=false;panel.rows.clear();panel.differences.clear();}}cx.notify();
            }))).child(div().text_size(px(12.)).text_color(theme.text_muted).child(if panel.contents{"SHA-256 verification can take time. Nothing is copied automatically."}else{"Quick comparison: equal sizes do not prove equal contents. Nothing is copied automatically."}));
        }
        content = content.child(
            div()
                .text_size(px(12.))
                .text_color(theme.text_muted)
                .child(panel.progress.clone()),
        );
        if let Some(error) = &panel.error {
            content = content.child(div().text_color(theme.text_primary).child(error.clone()));
        }
        if let Some(digest) = &panel.digest {
            content = content.child(
                div()
                    .p_3()
                    .rounded(px(6.))
                    .bg(theme.search_fill)
                    .text_size(px(12.))
                    .child(digest.clone()),
            );
            if let Some(verified) = panel.verification {
                content = content.child(if verified {
                    "✓ Expected checksum matches"
                } else {
                    "✕ Expected checksum does not match"
                });
            }
        }
        if panel.loaded && !matches!(panel.kind, InspectKind::Checksum) {
            if matches!(panel.kind, InspectKind::Archive) {
                content=content.child(div().flex().items_center().gap_2().child(theme_button("archive-up",ButtonLook::Ghost,theme).child("Up").on_click(cx.listener(|this,_,_,cx|{if let Some(panel)=&mut this.inspection{panel.prefix.pop();panel.query.clear();panel.rebuild();}cx.notify();})))
                    .child(div().min_w_0().truncate().child(if panel.prefix.as_os_str().is_empty(){"Archive root".into()}else{panel.prefix.to_string_lossy().into_owned()})))
                    .child(div().text_size(px(12.)).text_color(theme.text_muted).child("Read-only preview. Open a folder to browse; extract to open files. Names use bsdtar display escaping."));
            } else {
                content = content
                    .child(
                        theme_button("comparison-show-all", ButtonLook::Ghost, theme)
                            .child(if panel.show_all {
                                "Show changes / unverified only"
                            } else {
                                "Show all entries"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(panel) = &mut this.inspection {
                                    panel.show_all = !panel.show_all;
                                    panel.rebuild();
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.text_muted)
                            .child("Select a result to open its containing folder."),
                    );
            }
            let index = panel.fields.len();
            content = content.child(
                div()
                    .id("inspection-filter")
                    .focusable()
                    .tab_stop(true)
                    .role(gpui::Role::TextInput)
                    .aria_label("Filter results")
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        if let Some(panel) = &mut this.inspection {
                            if panel.focused != index {
                                panel.focused = index;
                                panel.select_all = false;
                            }
                        }
                        if event.keystroke.key != "tab" {
                            this.inspection_keys(event, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .min_h(px(32.))
                    .p_2()
                    .rounded(px(6.))
                    .bg(theme.search_fill)
                    .border_1()
                    .border_color(if panel.focused == index {
                        theme.accent
                    } else {
                        theme.search_border
                    })
                    .child(if panel.query.is_empty() {
                        "Filter results…".into()
                    } else {
                        format!("{}|", panel.query)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.comfort.panel_focus.as_ref().unwrap().focus(window, cx);
                        if let Some(panel) = &mut this.inspection {
                            panel.focused = index;
                            panel.select_all = false;
                        }
                        cx.notify();
                    })),
            );
            if panel.rows.is_empty() {
                content =
                    content.child(if matches!(panel.kind, InspectKind::Archive) {"No entries in this folder match the filter."} else {"No differences or unverified files match. Show all entries to see verified matches."});
            } else {
                content = content.child(
                    uniform_list(
                        "inspection-results",
                        panel.rows.len(),
                        cx.processor(Self::inspection_rows),
                    )
                    .track_scroll(&panel.scroll)
                    .h(px(300.))
                    .w_full(),
                );
            }
        }
        let mut footer = div().flex().flex_wrap().justify_end().gap_2();
        if matches!(panel.kind, InspectKind::Archive) && panel.loaded {
            let archive = panel.path(0);
            if let Some(member) = panel.selected_member.clone() {
                let archive_m = archive.clone();
                footer = footer.child(
                    theme_button("inspection-extract-member", ButtonLook::Secondary, theme)
                        .child("Extract Selected")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.operation.as_ref().is_some_and(|o| o.busy) {
                                return;
                            }
                            let archive_m = archive_m.clone();
                            let member = member.clone();
                            let folder = archive_m
                                .parent()
                                .unwrap_or(&this.current_path)
                                .to_owned();
                            this.run_desktop_job("Extracting member", window, cx, move |cancel| {
                                crate::filesystem::desktop::extract_member(
                                    &archive_m, &member, &folder, cancel,
                                )?;
                                Ok(Vec::new())
                            });
                        })),
                );
            }
            footer = footer.child(
                theme_button("inspection-extract", ButtonLook::Secondary, theme)
                    .child("Extract All…")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.operation.as_ref().is_some_and(|o| o.busy) {
                            if let Some(panel) = &mut this.inspection {
                                panel.error =
                                    Some("Wait for the current file operation to finish".into());
                            }
                            cx.notify();
                            return;
                        }
                        let path = archive.clone();
                        let folder = path.parent().unwrap_or(&this.current_path).to_owned();
                        this.inspection = None;
                        this.run_desktop_job("Extracting archive", window, cx, move |cancel| {
                            crate::filesystem::desktop::archive(&[path], &folder, true, cancel)?;
                            Ok(Vec::new())
                        });
                    })),
            );
        }
        if matches!(panel.kind, InspectKind::Compare) && panel.loaded {
            let left_root = panel.path(0);
            let right_root = panel.path(1);
            let to_right: Vec<(PathBuf, PathBuf)> = panel
                .differences
                .iter()
                .filter(|d| {
                    d.different
                        && matches!(
                            d.status.as_str(),
                            "Left only" | "Different size" | "Different contents" | "Different type"
                        )
                })
                .filter_map(|d| {
                    let src = left_root.join(&d.relative);
                    src.exists().then(|| (src, right_root.join(&d.relative)))
                })
                .collect();
            let to_left: Vec<(PathBuf, PathBuf)> = panel
                .differences
                .iter()
                .filter(|d| d.different && d.status == "Right only")
                .filter_map(|d| {
                    let src = right_root.join(&d.relative);
                    src.exists().then(|| (src, left_root.join(&d.relative)))
                })
                .collect();
            if !to_right.is_empty() {
                footer = footer.child(
                    theme_button("compare-sync-right", ButtonLook::Secondary, theme)
                        .child(format!("Sync → ({})", to_right.len()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let pairs = to_right.clone();
                            this.inspection = None;
                            this.run_desktop_job("Syncing left to right", window, cx, move |cancel| {
                                let plans = pairs
                                    .into_iter()
                                    .map(|(source, target)| jobs::Transfer {
                                        source,
                                        target,
                                        collision: jobs::Collision::Replace,
                                    })
                                    .collect();
                                let err = std::cell::RefCell::new(None);
                                let undo = std::cell::RefCell::new(Vec::new());
                                jobs::run(plans, false, Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed))), |event| {
                                    if let jobs::Event::Done { undo: u, errors, .. } = event {
                                        *undo.borrow_mut() = u;
                                        if !errors.is_empty() {
                                            *err.borrow_mut() = Some(errors.join("\n"));
                                        }
                                    }
                                });
                                if let Some(msg) = err.into_inner() { Err(msg) } else { Ok(undo.into_inner()) }
                            });
                        })),
                );
            }
            if !to_left.is_empty() {
                footer = footer.child(
                    theme_button("compare-sync-left", ButtonLook::Secondary, theme)
                        .child(format!("← Sync ({})", to_left.len()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let pairs = to_left.clone();
                            this.inspection = None;
                            this.run_desktop_job("Syncing right to left", window, cx, move |cancel| {
                                let plans = pairs
                                    .into_iter()
                                    .map(|(source, target)| jobs::Transfer {
                                        source,
                                        target,
                                        collision: jobs::Collision::Replace,
                                    })
                                    .collect();
                                let err = std::cell::RefCell::new(None);
                                let undo = std::cell::RefCell::new(Vec::new());
                                jobs::run(plans, false, Arc::new(AtomicBool::new(cancel.load(Ordering::Relaxed))), |event| {
                                    if let jobs::Event::Done { undo: u, errors, .. } = event {
                                        *undo.borrow_mut() = u;
                                        if !errors.is_empty() {
                                            *err.borrow_mut() = Some(errors.join("\n"));
                                        }
                                    }
                                });
                                if let Some(msg) = err.into_inner() { Err(msg) } else { Ok(undo.into_inner()) }
                            });
                        })),
                );
            }
        }
        if let Some(digest) = &panel.digest {
            let digest = digest.clone();
            footer = footer.child(
                theme_button("inspection-copy-hash", ButtonLook::Secondary, theme)
                    .child("Copy SHA-256")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(digest.clone()))
                    }),
            );
        }
        footer = footer
            .child(
                theme_button("run-inspection", ButtonLook::Primary, theme)
                    .child(if panel.busy {
                        "Cancel"
                    } else {
                        match panel.kind {
                            InspectKind::Archive => "Read Archive",
                            InspectKind::Compare => "Compare",
                            InspectKind::Checksum => {
                                if panel.fields[1].trim().is_empty() {
                                    "Calculate"
                                } else {
                                    "Verify"
                                }
                            }
                        }
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.run_inspection(cx))),
            )
            .child(
                theme_button("close-inspection", ButtonLook::Secondary, theme)
                    .child("Close")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.inspection = None;
                        cx.notify();
                    })),
            );
        Some(
            div()
                .id("inspection-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .track_focus(self.comfort.panel_focus.as_ref().unwrap())
                .tab_group()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .bg(gpui::rgba(0x00000066))
                .child(
                    div()
                        .w(px(800.))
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
                        .child(content)
                        .child(footer),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel(kind: InspectKind) -> Inspection {
        Inspection {
            kind,
            fields: vec![String::new()],
            native: vec![],
            focused: 0,
            select_all: false,
            contents: false,
            show_all: false,
            query: String::new(),
            prefix: PathBuf::new(),
            selected_member: None,
            members: Vec::new(),
            differences: Vec::new(),
            rows: Vec::new(),
            digest: None,
            verification: None,
            busy: false,
            loaded: false,
            error: None,
            progress: "Ready".into(),
            cancel: Arc::new(AtomicBool::new(false)),
            scroll: UniformListScrollHandle::new(),
        }
    }
    #[test]
    fn archive_rows_infer_folders_and_filter_current_level() {
        let mut panel = panel(InspectKind::Archive);
        panel.members = vec![
            ArchiveMember {
                path: "nested/file.txt".into(),
                directory: false,
            },
            ArchiveMember {
                path: "empty".into(),
                directory: true,
            },
            ArchiveMember {
                path: "root.txt".into(),
                directory: false,
            },
        ];
        panel.rebuild();
        assert_eq!(panel.rows.len(), 3);
        assert!(panel.rows[0].folder && panel.rows[1].folder);
        panel.prefix = "nested".into();
        panel.rebuild();
        assert_eq!(panel.rows[0].name, "file.txt");
        panel.query = "absent".into();
        panel.rebuild();
        assert!(panel.rows.is_empty());
    }
    #[test]
    fn quick_comparison_keeps_unverified_rows_visible() {
        let mut panel = panel(InspectKind::Compare);
        panel.differences = vec![
            backend::Difference {
                relative: "same".into(),
                status: "Same size; contents not verified".into(),
                different: false,
                target: "/tmp/same".into(),
            },
            backend::Difference {
                relative: "verified".into(),
                status: "Identical contents".into(),
                different: false,
                target: "/tmp/verified".into(),
            },
        ];
        panel.rebuild();
        assert_eq!(panel.rows.len(), 1);
        panel.show_all = true;
        panel.rebuild();
        assert_eq!(panel.rows.len(), 2);
    }
}
